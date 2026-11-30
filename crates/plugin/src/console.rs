//! The console: code typed into the panel runs in Scriptographer's runtime, on a project over the
//! document (the bridge), and its output shows above it.

use std::time::Instant;

use illustrator_sdk as sdk;
use scriptographer_runtime::{
    Engine, Error, Modifiers, MouseEvent, Runtime, Scope, Setup, V8, Value, call_bundle, object,
};
use serde_json::Value as Json;

use crate::bridge;
use crate::suites::Suites;

type Handle = <V8 as Engine>::Handle;

/// What the console starts with.
const EXAMPLE: &str = "new Path.Circle({ center: [100, 100], radius: 50, fillColor: 'red' });";

pub struct Console {
    runtime: Runtime<V8>,
    scope: Scope<Handle>,
    input: String,
    lines: Vec<Line>,
    /// When the console started, for the time of tool events.
    start: Instant,
    /// The height of the input in the last frame, which the output leaves room for.
    input_height: f32,
}

/// What Scriptographer's tool sends the script that defines its handlers.
pub enum ToolEvent {
    Mouse(MouseEvent, (f64, f64), Modifiers),
    /// The tool was picked (`true`) or another one.
    Activate(bool),
}

enum Line {
    Input(String),
    Output(String),
    Error(String),
}

impl Console {
    pub fn new(suites: Suites, plugin: sdk::SPPluginRef) -> Result<Self, Error> {
        let mut runtime = Runtime::<V8>::new()?;
        let scope = runtime.create_scope(1000.0, 1000.0)?;
        bridge::install(&mut runtime, suites, plugin)?;
        Ok(Self {
            runtime,
            scope,
            input: EXAMPLE.to_owned(),
            lines: Vec::new(),
            start: Instant::now(),
            input_height: 60.0,
        })
    }

    /// Runs the input on the document as it is now, and writes what it changed back.
    fn run(&mut self) {
        // The input stays, to run again or change.
        let source = self.input.clone();
        self.run_source(&source);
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
        self.lines
            .push(Line::Input(format!("// {}", file.display())));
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
        self.lines.push(Line::Input(source.to_owned()));
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.execute(&self.scope, source));
        self.finish(result);
        self.lines[start + 1..]
            .iter()
            .map(|line| match line {
                Line::Input(text) | Line::Output(text) => text.clone(),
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
        };
        self.finish(result);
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
    }

    /// The console's panel: the output, and below it the input, which Cmd+Enter or Run runs. Run
    /// stays at the bottom, the input scrolls once it takes 40% of the panel, and the output
    /// takes the rest.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let run_key =
            ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let spacing = ui.spacing().item_spacing.y;
        let total = ui.available_height();
        let input_height = self.input_height.min(total * 0.4);
        // The separator and the button below the output, with the spacing between them:
        let below = input_height + ui.spacing().interact_size.y + 6.0 + spacing * 3.0;
        let output_height = (total - below).max(0.0);
        egui::ScrollArea::vertical()
            .id_salt("output")
            .stick_to_bottom(true)
            .auto_shrink(false)
            .max_height(output_height)
            .show(ui, |ui| {
                for line in &self.lines {
                    let text = match line {
                        Line::Input(text) => egui::RichText::new(text).monospace().weak(),
                        Line::Output(text) => egui::RichText::new(text).monospace(),
                        Line::Error(text) => egui::RichText::new(text)
                            .monospace()
                            .color(ui.visuals().error_fg_color),
                    };
                    ui.label(text);
                }
            });
        ui.separator();
        let input = egui::ScrollArea::vertical()
            .id_salt("input")
            .max_height(total * 0.4)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .code_editor()
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
            });
        // The input's height for the next frame's layout:
        self.input_height = input.inner_rect.height();
        let run_button = ui.button("Run (Cmd+Enter)").clicked();
        if (run_key || run_button) && !self.input.trim().is_empty() {
            self.run();
        }
    }
}
