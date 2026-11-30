//! The console: code typed into the panel runs in Scriptographer's runtime, on a project over the
//! document (the bridge), and its output shows above it.

use scriptographer_runtime::{Engine, Error, Runtime, Scope, V8};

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
}

enum Line {
    Input(String),
    Output(String),
    Error(String),
}

impl Console {
    pub fn new(suites: Suites) -> Result<Self, Error> {
        let mut runtime = Runtime::<V8>::new()?;
        let scope = runtime.create_scope(1000.0, 1000.0)?;
        bridge::install(&mut runtime, suites)?;
        Ok(Self {
            runtime,
            scope,
            input: EXAMPLE.to_owned(),
            lines: Vec::new(),
        })
    }

    /// Runs the input on the document as it is now, and writes what it changed back.
    fn run(&mut self) {
        // The input stays, to run again or change.
        let source = self.input.clone();
        self.lines.push(Line::Input(source.clone()));
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.execute(&self.scope, &source));
        self.lines
            .extend(self.runtime.take_output().into_iter().map(Line::Output));
        // Written even when the script failed, as far as it got:
        let written = bridge::write_back(&mut self.runtime, &self.scope);
        for error in [result.err(), written.err()].into_iter().flatten() {
            self.lines.push(Line::Error(error.to_string()));
        }
    }

    /// The console's panel: the output, and below it the input, which Cmd+Enter or Run runs.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let run_key =
            ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        let input_height = 90.0;
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink(false)
            .max_height((ui.available_height() - input_height).max(40.0))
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
        ui.add(
            egui::TextEdit::multiline(&mut self.input)
                .code_editor()
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        let run_button = ui.button("Run (Cmd+Enter)").clicked();
        if (run_key || run_button) && !self.input.trim().is_empty() {
            self.run();
        }
    }
}
