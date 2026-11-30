//! The console: code typed into the panel runs in Scriptographer's runtime, on a project over the
//! document (the bridge), and its output shows above it.

use std::time::Instant;

use illustrator_sdk as sdk;
use scriptographer_runtime::{
    Engine, Error, Modifiers, MouseEvent, PaletteEvent, Runtime, Scope, Setup, V8, Value,
    call_bundle, method, object, truthy,
};
use serde_json::Value as Json;

use egui::{CursorIcon, Sense, vec2};

use crate::bridge;
use crate::overlay::Overlay;
use crate::suites::Suites;
use crate::theme::Tokens;
use crate::widgets;

type Handle = <V8 as Engine>::Handle;

pub struct Console {
    suites: Suites,
    plugin: sdk::SPPluginRef,
    runtime: Runtime<V8>,
    scope: Scope<Handle>,
    /// The palettes the script opened or changed since the host last took them.
    palettes: Vec<Json>,
    /// What the items' draw handlers draw over the artwork, when Illustrator can show it.
    overlay: Option<Overlay>,
    input: String,
    /// The field's height in lines, which the divider under it sets.
    input_lines: usize,
    lines: Vec<Line>,
    /// When the console started, for the time of tool events.
    start: Instant,
}

/// What Scriptographer's tool sends the script that defines its handlers.
pub enum ToolEvent {
    Mouse(MouseEvent, (f64, f64), Modifiers),
    /// The tool was picked (`true`) or another one.
    Activate(bool),
    Key(crate::keys::Key),
}

enum Line {
    Output(String),
    Error(String),
}

impl Console {
    pub fn new(
        suites: Suites,
        plugin: sdk::SPPluginRef,
        overlay: Option<Overlay>,
    ) -> Result<Self, Error> {
        let mut runtime = Runtime::<V8>::new()?;
        let scope = runtime.create_scope(1000.0, 1000.0)?;
        bridge::install(&mut runtime, suites, plugin)?;
        Ok(Self {
            suites,
            plugin,
            runtime,
            scope,
            overlay,
            palettes: Vec::new(),
            input: String::new(),
            input_lines: 2,
            lines: Vec::new(),
            start: Instant::now(),
        })
    }

    /// Runs the script `file`, as `script.file`, its `localStorage` kept in Scriptographer's
    /// folder of them. Code typed in the console after it has no file again.
    pub fn run_file(&mut self, file: &std::path::Path) {
        let source = match std::fs::read_to_string(file) {
            Ok(source) => source,
            Err(error) => {
                self.lines
                    .push(Line::Error(format!("{}: {error}", file.display())));
                return;
            }
        };
        let storage = std::env::var_os("HOME").map(|home| {
            std::path::PathBuf::from(home)
                .join("Library/Application Support/Scriptographer/Storage")
        });
        let setup = Setup {
            file: Some(file.to_string_lossy().into_owned()),
            storage,
            ..Setup::default()
        };
        if let Err(error) = self.runtime.set_script(&setup) {
            self.lines.push(Line::Error(error.to_string()));
            return;
        }
        // Runs read and change the document, which needs Illustrator's context outside its messages:
        let _context = crate::suites::AppContext::push(&self.suites, self.plugin);
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.execute(&self.scope, &source));
        self.finish(result);
        if let Err(error) = self.runtime.set_script(&Setup::default()) {
            self.lines.push(Line::Error(error.to_string()));
        }
    }

    /// Runs `source` as the console runs its input: what it printed and how it failed, as shown.
    pub fn run_source(&mut self, source: &str) -> Vec<String> {
        let start = self.lines.len();
        // Runs read and change the document, which needs Illustrator's context outside its messages:
        let _context = crate::suites::AppContext::push(&self.suites, self.plugin);
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.execute(&self.scope, source));
        self.finish(result);
        self.lines[start..]
            .iter()
            .map(|line| match line {
                Line::Output(text) => text.clone(),
                Line::Error(text) => format!("Error: {text}"),
            })
            .collect()
    }

    /// Sends `event` to the script the console last ran, when it made a tool, and writes what it
    /// changed back.
    pub fn tool_event(&mut self, event: ToolEvent) {
        if !self.runtime.has_tool(&self.scope).unwrap_or(false) {
            return;
        }
        let result = match event {
            ToolEvent::Mouse(kind, point, modifiers) => {
                let time = self.start.elapsed().as_secs_f64();
                // The user may have changed the document since the last drag:
                let refreshed = if kind == MouseEvent::Down {
                    bridge::refresh(&mut self.runtime, &self.scope)
                } else {
                    Ok(())
                };
                refreshed.and_then(|()| {
                    self.runtime
                        .mouse_event(&self.scope, kind, point, modifiers, time)
                })
            }
            ToolEvent::Activate(active) => self.runtime.activate_tool(&self.scope, active),
            ToolEvent::Key(key) => self.runtime.key_event(
                &self.scope,
                key.down,
                &key.key,
                key.character.as_deref(),
                key.modifiers,
            ),
        };
        self.finish(result);
    }

    /// Whether the script's tool handles keys, which then are its own on the canvas.
    pub fn handles_keys(&mut self) -> bool {
        let scope = self.scope.handle().clone();
        self.runtime
            .engine()
            .with_call(|call| {
                let Value::Js(tool) = call.get(&scope, "tool")? else {
                    return Ok(false);
                };
                for kind in ["keydown", "keyup"] {
                    if truthy(&method(
                        call,
                        &tool,
                        "responds",
                        &[Value::String(kind.into())],
                    )?) {
                        return Ok(true);
                    }
                }
                Ok(false)
            })
            .unwrap_or(false)
    }

    /// The type and default parameters of the live effect `handle`, while a script defines it.
    pub fn effect(&self, handle: sdk::AILiveEffectHandle) -> Option<(String, Json)> {
        bridge::with(&self.runtime, |bridge| bridge.effects.effect(handle)).flatten()
    }

    /// What the effect `kind` draws of `art` with `parameters` (JSON): Paper.js JSON.
    pub fn apply_effect(
        &mut self,
        kind: &str,
        parameters: &str,
        art: &Json,
    ) -> Result<Json, Error> {
        bridge::refresh(&mut self.runtime, &self.scope)?;
        let global = self.runtime.engine().global()?;
        let scope = self.scope.handle().clone();
        let output = self.runtime.engine().with_call(|call| {
            let json = object(call, &global, "JSON")?;
            let parse = object(call, &json, "parse")?;
            let parameters = call.call(
                &parse,
                &Value::Js(json),
                &[Value::String(parameters.into())],
            )?;
            let args = [
                Value::Js(scope),
                Value::String(kind.into()),
                parameters,
                Value::String(art.to_string()),
                Value::Null,
            ];
            call_bundle(call, "applyEffect", &args)
        });
        self.lines
            .extend(self.runtime.take_output().into_iter().map(Line::Output));
        match output? {
            Value::String(output) => serde_json::from_str(&output)
                .map_err(|error| Error::Script(format!("the effect's art: {error}"))),
            _ => Err(Error::Script("the effect drew nothing".into())),
        }
    }

    /// Draws the items' draw handlers again for the current view.
    fn redraw_overlay(&mut self) {
        let Some(view) = self.overlay.as_ref().and_then(Overlay::view) else {
            return;
        };
        let scope = self.scope.handle().clone();
        let drawn = self
            .runtime
            .engine()
            .with_call(|call| object(call, &scope, "project"))
            .and_then(|project| self.runtime.draw_overlay(&project, view));
        match drawn {
            Ok(pixels) => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.set(view, pixels);
                }
            }
            Err(error) => self.lines.push(Line::Error(error.to_string())),
        }
    }

    /// Draws the overlay for Illustrator's annotation message, drawn again when the view changed.
    pub fn draw_annotation(&mut self, message: &sdk::AIAnnotatorMessage) {
        if let Some(view) = self.overlay.as_ref().and_then(Overlay::view)
            && !self
                .overlay
                .as_ref()
                .is_some_and(|overlay| overlay.is_drawn_for(&view))
        {
            self.redraw_overlay();
        }
        if let Some(overlay) = &self.overlay {
            overlay.draw(message);
        }
    }

    /// How many lines the console shows.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Shows `error`, which happened outside a run.
    pub fn report(&mut self, error: Error) {
        self.lines.push(Line::Error(error.to_string()));
    }

    /// Shows what the script printed and how it failed, after writing what it changed back,
    /// as far as it got.
    fn finish(&mut self, result: Result<(), Error>) {
        self.lines
            .extend(self.runtime.take_output().into_iter().map(Line::Output));
        let written = bridge::write_back(&mut self.runtime, &self.scope);
        for error in [result.err(), written.err()].into_iter().flatten() {
            self.lines.push(Line::Error(error.to_string()));
        }
        match self.runtime.take_palettes() {
            Ok(palettes) => self.palettes.extend(palettes),
            Err(error) => self.lines.push(Line::Error(error.to_string())),
        }
        self.redraw_overlay();
    }

    /// The script effects the last run gave art, for the host to give once the console is free, as
    /// Illustrator runs them right away.
    pub fn take_pending_effects(&mut self) -> Vec<(sdk::AIArtHandle, Json)> {
        bridge::with(&self.runtime, |bridge| {
            std::mem::take(&mut bridge.pending_effects)
        })
        .unwrap_or_default()
        .into_iter()
        .map(|(art, effects)| (art, Json::Array(effects)))
        .collect()
    }

    /// Whether the script opened or changed palettes the host hasn't shown yet.
    pub fn has_palettes_to_show(&self) -> bool {
        !self.palettes.is_empty()
    }

    /// The palettes the script opened or changed since the last call, each `{id, title, components}`.
    pub fn take_palettes(&mut self) -> Vec<Json> {
        std::mem::take(&mut self.palettes)
    }

    /// Sends what the user did in palette `id` to the script, and writes what it changed back.
    pub fn palette_event(&mut self, id: u64, event: PaletteEvent) {
        let _context = crate::suites::AppContext::push(&self.suites, self.plugin);
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.palette_event(id, event));
        self.finish(result);
    }

    /// The console's panel, as the original Scriptographer's console was: a multi-line field on
    /// top where Return runs the line it ends, and under it everything scripts printed, errors in
    /// the error colour. The divider between them sets the field's height.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let t = Tokens::get(ui.ctx());
        // Return goes to a new line as usual, and runs the line it ends. The text stays, to run
        // lines again.
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none());
        let line_height = ui.text_style_height(&egui::TextStyle::Monospace);
        // Longer text than the field shows scrolls in it:
        let field = egui::ScrollArea::vertical()
            .id_salt("input-scroll")
            .max_height(self.input_lines as f32 * line_height + 2.0 * ui.spacing().button_padding.y)
            .show(ui, |ui| {
                egui::TextEdit::multiline(&mut self.input)
                    .font(egui::TextStyle::Monospace)
                    .desired_rows(self.input_lines)
                    .desired_width(f32::INFINITY)
                    .show(ui)
            })
            .inner;
        if entered
            && field.response.has_focus()
            && let Some(cursor) = field.cursor_range.map(|c| c.primary.index.0)
        {
            let line = ended_line(&self.input, cursor);
            if !line.is_empty() {
                self.run_source(&line);
            }
        }
        // The log keeps at least a few lines:
        let most = ((ui.available_height() - 4.0 * line_height) / line_height).max(1.0) as usize;
        resize_handle(ui, &mut self.input_lines, line_height, most);
        // Laid out from the bottom: the bar stays at the bottom, the log takes the height above it.
        let mut clear = false;
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            widgets::bottom_bar(ui, |ui| {
                // Scriptographer's console cleared with its refresh arrows.
                clear =
                    widgets::icon_button(ui, "refresh-cw", "Clear Console", true, widgets::BUTTON)
                        .clicked();
            });
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("log")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        // One read-only text, so lines can be selected together and copied.
                        let mut text = String::new();
                        let mut errors = Vec::new();
                        for line in &self.lines {
                            let start = text.len();
                            let (Line::Output(output) | Line::Error(output)) = line;
                            text.push_str(output);
                            text.push('\n');
                            if let Line::Error(_) = line {
                                errors.push(start..text.len());
                            }
                        }
                        let font = egui::TextStyle::Monospace.resolve(ui.style());
                        let mut layouter = |ui: &egui::Ui,
                                            text: &dyn egui::TextBuffer,
                                            width: f32| {
                            let text = text.as_str();
                            let mut job = egui::text::LayoutJob::default();
                            job.wrap.max_width = width;
                            let mut at = 0;
                            for range in errors
                                .iter()
                                .cloned()
                                .chain(std::iter::once(text.len()..text.len()))
                            {
                                let format = |color| egui::TextFormat::simple(font.clone(), color);
                                job.append(
                                    text.get(at..range.start).unwrap_or_default(),
                                    0.0,
                                    format(t.text),
                                );
                                job.append(
                                    text.get(range.clone()).unwrap_or_default(),
                                    0.0,
                                    format(t.error),
                                );
                                at = range.end;
                            }
                            ui.fonts_mut(|f| f.layout_job(job))
                        };
                        ui.add(
                            egui::TextEdit::multiline(&mut text.as_str())
                                .desired_width(f32::INFINITY)
                                .frame(egui::Frame::NONE)
                                .layouter(&mut layouter),
                        );
                    });
            });
        });
        if clear {
            self.lines.clear();
        }
    }
}

/// The divider under the field, which sets its height in `lines`, from one to `most`: dragged, or
/// a line at a time with ↑ and ↓ once Tab gave it the keyboard focus, which draws it thicker.
fn resize_handle(ui: &mut egui::Ui, lines: &mut usize, line_height: f32, most: usize) {
    let t = Tokens::get(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::click_and_drag());
    let response = response.on_hover_cursor(CursorIcon::ResizeVertical);
    // The lines the field had as the drag started, and as many more as the pointer moved down:
    if response.drag_started()
        && let Some(pointer) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| d.insert_temp(response.id, (*lines, pointer.y)));
    }
    if response.dragged()
        && let (Some(pointer), Some((start, y))) = (
            response.interact_pointer_pos(),
            ui.data(|d| d.get_temp::<(usize, f32)>(response.id)),
        )
    {
        *lines = start.saturating_add_signed(((pointer.y - y) / line_height).round() as isize);
    }
    if response.has_focus() {
        ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowUp) {
                *lines = lines.saturating_sub(1);
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                *lines += 1;
            }
        });
    }
    *lines = (*lines).clamp(1, most.max(1));
    let active = response.hovered() || response.dragged() || response.has_focus();
    let line = rect.shrink2(vec2(0.0, if response.has_focus() { 5.5 } else { 6.0 }));
    ui.painter()
        .rect_filled(line, 0.0, if active { t.accent } else { t.divider });
    let value = *lines as f64;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Console Input Height")
    });
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_numeric_value(value));
}

/// The line that a newline before the cursor at `cursor` (a character index) ended, trimmed.
fn ended_line(text: &str, cursor: usize) -> String {
    let before: String = text.chars().take(cursor).collect();
    let before = before.strip_suffix('\n').unwrap_or(&before);
    before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}
