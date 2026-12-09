//! The console, which runs the scripts: the code typed into its panel in its own script, and each
//! script run from its file in a runtime of its own (`script.rs`), as in VectorCraft. A script
//! runs until it has nothing left to do, unless another one starts: then it stops, unless it set
//! `script.keepAlive` or is the tool script. The Scriptographer tool, the effects, palettes and the
//! overlay each go to the script they're of; what they all print shows in the console's log.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use illustrator_sdk as sdk;
use scriptographer_runtime::{Error, Modifiers, MouseEvent, PaletteEvent};
use serde_json::Value as Json;

use egui::{CursorIcon, Sense, vec2};

use crate::effects::Registry;
use crate::overlay::Overlay;
use crate::script::Script;
use crate::suites::{AppContext, Suites, call};
use crate::theme::Tokens;
use crate::widgets;

pub struct Console {
    suites: Suites,
    plugin: sdk::SPPluginRef,
    /// The effects the scripts define, shared by their runtimes.
    effects: Rc<RefCell<Registry>>,
    /// The console's own script, then those run from files, in the order they started.
    scripts: Vec<Script>,
    next_id: u64,
    /// The script the Scriptographer tool runs: the last one that made a tool.
    tool: Option<u64>,
    /// Whether the user picked the Scriptographer tool, which a new tool script then is told.
    is_tool_picked: bool,
    /// The scripts that ended since the host last asked, whose palettes close.
    ended: Vec<u64>,
    /// What the items' draw handlers draw over the artwork, when Illustrator can show it, shared
    /// with Illustrator's draw requests, which may come while the console runs.
    overlay: Option<Rc<RefCell<Overlay>>>,
    input: String,
    /// The field's height in lines, which the divider under it sets.
    input_lines: usize,
    lines: Vec<Line>,
    /// When the console started: the clock of the tool events' times.
    start: Instant,
}

/// What Scriptographer's tool sends the script that defines its handlers.
pub enum ToolEvent {
    Mouse(MouseEvent, (f64, f64), Modifiers),
    /// The tool was picked (`true`) or another one.
    Activate(bool),
    Key(crate::keys::Key),
}

/// A line of the log.
pub enum Line {
    Output(String),
    Error(String),
}

impl Console {
    pub fn new(
        suites: Suites,
        plugin: sdk::SPPluginRef,
        overlay: Option<Rc<RefCell<Overlay>>>,
    ) -> Result<Self, Error> {
        let effects = Rc::new(RefCell::new(Registry::default()));
        let console = Script::new(0, None, suites, plugin, effects.clone())?;
        Ok(Self {
            suites,
            plugin,
            effects,
            scripts: vec![console],
            next_id: 1,
            tool: None,
            is_tool_picked: false,
            ended: Vec::new(),
            overlay,
            input: String::new(),
            input_lines: 2,
            lines: Vec::new(),
            start: Instant::now(),
        })
    }

    /// Runs `source` in the console's script: what it printed and how it failed, as shown.
    pub fn run_source(&mut self, source: &str) -> Vec<String> {
        let start = self.lines.len();
        // Runs read and change the document, which needs Illustrator's context outside its messages:
        let _context = self.context();
        if let Some(console) = self.scripts.first_mut() {
            console.run(source, &mut self.lines);
        }
        self.after(0);
        self.output_since(start)
    }

    /// Illustrator's context, which work outside its messages needs while it runs.
    pub fn context(&self) -> AppContext {
        AppContext::push(&self.suites, self.plugin)
    }

    /// What the scripts printed and how they failed since the log had `start` lines, as shown.
    pub fn output_since(&self, start: usize) -> Vec<String> {
        self.lines[start.min(self.lines.len())..]
            .iter()
            .map(|line| match line {
                Line::Output(text) => text.clone(),
                Line::Error(text) => format!("Error: {text}"),
            })
            .collect()
    }

    /// Runs the script `path`, a file or a package, in a runtime of its own, `script.file` set
    /// and its `localStorage` kept in Scriptographer's folder of them. It replaces the one that
    /// runs the same script, and stops the others, unless they keep alive or are the tool script.
    pub fn run_file(&mut self, path: &Path) {
        let source = match std::fs::read_to_string(crate::script::file(path)) {
            Ok(source) => source,
            Err(error) => {
                self.lines
                    .push(Line::Error(format!("{}: {error}", path.display())));
                return;
            }
        };
        let tool = self.tool;
        let (kept, ended) = split(std::mem::take(&mut self.scripts), |script| {
            script.path.is_none()
                || (!script.runs(path) && (Some(script.id) == tool || script.keeps_alive()))
        });
        self.scripts = kept;
        self.end(ended);
        let id = self.next_id;
        self.next_id += 1;
        let _context = AppContext::push(&self.suites, self.plugin);
        match Script::new(
            id,
            Some(path.to_path_buf()),
            self.suites,
            self.plugin,
            self.effects.clone(),
        ) {
            Ok(mut script) => {
                script.run(&source, &mut self.lines);
                self.scripts.push(script);
            }
            Err(error) => self.lines.push(Line::Error(error.to_string())),
        }
        self.after(id);
    }

    /// Stops the scripts run from files.
    pub fn stop(&mut self) {
        let (kept, ended) = split(std::mem::take(&mut self.scripts), |script| {
            script.path.is_none()
        });
        self.scripts = kept;
        self.end(ended);
        self.redraw_overlay();
    }

    /// The files of the scripts that run.
    pub fn running(&self) -> Vec<PathBuf> {
        self.scripts
            .iter()
            .filter_map(|script| script.path.clone())
            .collect()
    }

    /// The file of the tool script.
    pub fn tool_path(&self) -> Option<PathBuf> {
        self.scripts
            .iter()
            .find(|script| Some(script.id) == self.tool)?
            .path
            .clone()
    }

    /// After script `id` ran: it's the tool script if it made a tool, and the scripts run from
    /// files that have nothing left to do end.
    fn after(&mut self, id: u64) {
        if let Some(script) = self.scripts.iter_mut().find(|script| script.id == id) {
            if script.has_tool() {
                let is_new = self.tool != Some(id);
                self.tool = Some(id);
                // Made while the tool is picked, it's active right away:
                if is_new && self.is_tool_picked {
                    self.tool_event(ToolEvent::Activate(true));
                }
            } else if self.tool == Some(id) {
                self.tool = None;
            }
        }
        let (kept, ended) = split(std::mem::take(&mut self.scripts), |script| {
            script.path.is_none() || script.is_running() || script.keeps_alive()
        });
        self.scripts = kept;
        self.end(ended);
        self.redraw_overlay();
    }

    /// Lets go of scripts that ended.
    fn end(&mut self, ended: Vec<Script>) {
        for script in ended {
            if self.tool == Some(script.id) {
                self.tool = None;
            }
            self.ended.push(script.id);
        }
    }

    /// Sends `event` to the tool script, and writes what it changed back. Returns whether the
    /// script prevented the default of a key, which then is its alone.
    pub fn tool_event(&mut self, event: ToolEvent) -> bool {
        if let ToolEvent::Activate(picked) = event {
            self.is_tool_picked = picked;
        }
        let Some(id) = self.tool else {
            return false;
        };
        let time = self.start.elapsed().as_secs_f64();
        let prevented = self
            .scripts
            .iter_mut()
            .find(|script| script.id == id)
            .is_some_and(|script| script.tool_event(event, time, &mut self.lines));
        self.after(id);
        prevented
    }

    /// Whether the tool script's tool handles keys, which then are its own on the canvas.
    pub fn handles_keys(&mut self) -> bool {
        let tool = self.tool;
        self.scripts
            .iter_mut()
            .find(|script| Some(script.id) == tool)
            .is_some_and(Script::handles_keys)
    }

    /// Sends what the user did in palette `id` of script `script`, and writes what it changed back.
    pub fn palette_event(&mut self, (script, id): (u64, u64), event: PaletteEvent) {
        let _context = AppContext::push(&self.suites, self.plugin);
        if let Some(found) = self.scripts.iter_mut().find(|found| found.id == script) {
            found.palette_event(id, event, &mut self.lines);
        }
        self.after(script);
    }

    /// Runs the scripts' timers and frame callbacks that are due.
    pub fn run_timers(&mut self) {
        let due: Vec<u64> = self
            .scripts
            .iter()
            .filter(|script| script.is_due())
            .map(|script| script.id)
            .collect();
        if due.is_empty() {
            return;
        }
        let _context = AppContext::push(&self.suites, self.plugin);
        for id in due {
            if let Some(script) = self.scripts.iter_mut().find(|script| script.id == id) {
                script.run_timers(&mut self.lines);
            }
            self.after(id);
        }
    }

    /// The type and default parameters of the live effect `handle`, and the script that defines it.
    /// The script that defines effect `kind`.
    pub fn effect_owner(&self, kind: &str) -> Option<u64> {
        self.effects.borrow().owner(kind)
    }

    pub fn effect(&self, handle: sdk::AILiveEffectHandle) -> Option<(String, Json, u64)> {
        self.effects.borrow().effect(handle)
    }

    /// What script `owner`'s effect `kind` draws of `art` with `parameters` (JSON): Paper.js JSON.
    pub fn apply_effect(
        &mut self,
        owner: u64,
        kind: &str,
        parameters: &str,
        art: &Json,
    ) -> Result<Json, Error> {
        let script = self
            .scripts
            .iter_mut()
            .find(|script| script.id == owner)
            .ok_or_else(|| Error::Script(format!("The script of the effect '{kind}' ended")))?;
        script.apply_effect(kind, parameters, art, &mut self.lines)
    }

    /// Draws the scripts' draw handlers again, with what changed in the document since they last
    /// read it.
    pub fn reload_overlay(&mut self) {
        for script in &mut self.scripts {
            if let Err(error) = script.reload() {
                self.lines.push(Line::Error(error.to_string()));
            }
        }
        self.redraw_overlay();
    }

    /// Where the overlay shows what the draw handlers drew, as [`Overlay::rects`] gives it.
    pub fn overlay_rects(&self) -> Vec<[i32; 4]> {
        self.overlay
            .as_ref()
            .and_then(|overlay| overlay.try_borrow().ok().map(|overlay| overlay.rects()))
            .unwrap_or_default()
    }

    /// Draws the scripts' draw handlers again for the current view.
    pub fn redraw_overlay(&mut self) {
        let Some(overlay) = self.overlay.clone() else {
            return;
        };
        let Some(view) = overlay.try_borrow().ok().and_then(|overlay| overlay.view()) else {
            return;
        };
        let mut drawn = Vec::new();
        for script in &mut self.scripts {
            match script.record_overlay(view) {
                Ok(recording) => drawn.extend(recording),
                Err(error) => self.lines.push(Line::Error(error.to_string())),
            }
        }
        // While a tool drags, Illustrator draws effects only once it's done: their outlines show
        // meanwhile.
        let mut previews = Vec::new();
        if is_mouse_down() {
            let suites = self.suites;
            for (owner, output) in crate::effects::previews(self, &suites) {
                let script = self.scripts.iter_mut().find(|script| script.id == owner);
                if let Some(Ok(paths)) = script.map(|script| script.paths(&[output])) {
                    previews.extend(paths);
                }
            }
        }
        let changed = overlay.borrow_mut().set(view, drawn, &previews);
        if changed {
            overlay.borrow().invalidate();
            // Drawn now, as Illustrator doesn't draw by itself while a tool drags:
            let app_context = self.suites.app_context;
            call!(app_context.SyncAndDraw());
        }
    }

    /// Whether the overlay shows effect outlines of a drag that ended, and needs drawing again.
    pub fn has_ended_previews(&self) -> bool {
        !is_mouse_down()
            && self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.try_borrow().ok())
                .is_some_and(|overlay| overlay.has_previews())
    }

    /// How many lines the console shows.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Shows `error`, which happened outside a run.
    pub fn report(&mut self, error: Error) {
        self.lines.push(Line::Error(error.to_string()));
    }

    /// The script effects the last runs gave art, for the host to give once no script runs, as
    /// Illustrator runs them right away.
    pub fn take_pending_effects(&mut self) -> Vec<(sdk::AIArtHandle, Vec<Json>)> {
        self.scripts
            .iter_mut()
            .flat_map(Script::take_pending_effects)
            .collect()
    }

    /// Whether scripts opened or changed palettes, or ended, which the host hasn't shown yet.
    pub fn has_palettes_to_show(&self) -> bool {
        !self.ended.is_empty() || self.scripts.iter().any(Script::has_palettes_to_show)
    }

    /// The palettes the scripts opened or changed since the last call, each with its script.
    pub fn take_palettes(&mut self) -> Vec<(u64, Json)> {
        self.scripts
            .iter_mut()
            .flat_map(|script| {
                let id = script.id;
                script
                    .take_palettes()
                    .into_iter()
                    .map(move |palette| (id, palette))
            })
            .collect()
    }

    /// The scripts that ended since the last call.
    pub fn take_ended(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ended)
    }

    /// The console's panel, as the original Scriptographer's console was: a multi-line field on
    /// top where Return runs the line it ends and ⌘Return the selection or all of it, and under it everything scripts printed, errors in
    /// the error colour. The divider between them sets the field's height.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let t = Tokens::get(ui.ctx());
        // Return goes to a new line as usual, and runs the line it ends. The text stays, to run
        // lines again.
        let entered = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.is_none());
        let line_height = ui.text_style_height(&egui::TextStyle::Monospace);
        // An inset field with a thin border, as Illustrator's; longer text than it shows scrolls in
        // it:
        let field = egui::Frame::NONE
            .outer_margin(egui::Margin {
                left: 5,
                right: 5,
                top: 6,
                bottom: 0,
            })
            .inner_margin(egui::Margin::symmetric(4, 3))
            .fill(t.input)
            .stroke(egui::Stroke::new(1.0, t.divider))
            .corner_radius(2)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("input-scroll")
                    .max_height(self.input_lines as f32 * line_height)
                    .show(ui, |ui| {
                        egui::TextEdit::multiline(&mut self.input)
                            .font(egui::TextStyle::Monospace)
                            .frame(egui::Frame::NONE)
                            .desired_rows(self.input_lines)
                            .desired_width(f32::INFINITY)
                            .show(ui)
                    })
                    .inner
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
        // ⌘Return runs the selected text, or all of it, for code longer than a line:
        let run_all = ui.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.command_only());
        if run_all && field.response.has_focus() {
            let selected = field.cursor_range.and_then(|range| {
                let [from, to] = [range.primary.index.0, range.secondary.index.0];
                let (from, to) = (from.min(to), from.max(to));
                (from < to).then(|| {
                    self.input
                        .chars()
                        .skip(from)
                        .take(to - from)
                        .collect::<String>()
                })
            });
            let source = selected.unwrap_or_else(|| self.input.clone());
            if !source.trim().is_empty() {
                self.run_source(&source);
            }
        }
        // The log keeps at least a few lines:
        let most = ((ui.available_height() - 4.0 * line_height) / line_height).max(1.0) as usize;
        resize_handle(ui, &mut self.input_lines, line_height, most);
        // Laid out from the bottom: the bar stays at the bottom, the log takes the height above it.
        let mut clear = false;
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            // The bar touches the frame, as in Illustrator's panels:
            ui.spacing_mut().item_spacing.y = 0.0;
            widgets::bottom_bar(ui, |ui| {
                // Scriptographer's console cleared with its refresh arrows.
                clear =
                    widgets::icon_button(ui, "refresh-cw", "Clear Console", true, widgets::BUTTON)
                        .clicked();
            });
            widgets::frame(ui, |ui| {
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

/// `scripts` split into those `keep` keeps and the others.
fn split(
    scripts: Vec<Script>,
    mut keep: impl FnMut(&mut Script) -> bool,
) -> (Vec<Script>, Vec<Script>) {
    let (mut kept, mut others) = (Vec::new(), Vec::new());
    for mut script in scripts {
        if keep(&mut script) {
            kept.push(script);
        } else {
            others.push(script);
        }
    }
    (kept, others)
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
    // Only shows while it's used, as the field and the log have frames of their own:
    if response.hovered() || response.dragged() || response.has_focus() {
        let line = rect.shrink2(vec2(5.0, if response.has_focus() { 5.5 } else { 6.0 }));
        ui.painter().rect_filled(line, 0.0, t.accent);
    }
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

/// Whether the mouse button is down, as when a tool drags.
fn is_mouse_down() -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() & 1 != 0
}
