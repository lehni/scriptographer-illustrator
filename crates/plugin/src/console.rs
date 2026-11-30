//! The console: code typed into the panel runs in Scriptographer's runtime, its output shows above
//! it, and the paths it makes go to the document.

use scriptographer_runtime::{Engine, Error, Runtime, Scope, V8, Value, handle, method, object};
use serde_json::Value as Json;

use crate::art::NewPath;

type Handle = <V8 as Engine>::Handle;

/// What the console starts with.
const EXAMPLE: &str = "new Path.Circle({ center: [100, 100], radius: 50, fillColor: 'red' });";

pub struct Console {
    runtime: Runtime<V8>,
    scope: Scope<Handle>,
    input: String,
    lines: Vec<Line>,
    /// The items written to the document, in a `WeakSet` scripts don't see. The full bridge keys
    /// items to their art instead.
    written: Handle,
}

enum Line {
    Input(String),
    Output(String),
    Error(String),
}

impl Console {
    pub fn new() -> Result<Self, Error> {
        let mut runtime = Runtime::<V8>::new()?;
        let scope = runtime.create_scope(1000.0, 1000.0)?;
        // Its changes say what the script made, for the document.
        runtime.engine().with_call(|call| {
            let project = object(call, scope.handle(), "project")?;
            call.set(&project, "trackChanges", &Value::Bool(true))
        })?;
        let written = handle(runtime.engine().eval("new WeakSet()")?, "WeakSet")?;
        Ok(Self {
            runtime,
            scope,
            input: EXAMPLE.to_owned(),
            lines: Vec::new(),
            written,
        })
    }

    /// Runs the input, then hands each new path to `write`, which returns whether it wrote it.
    fn run(&mut self, write: &mut dyn FnMut(&NewPath) -> bool) {
        // The input stays, to run again or change.
        let source = self.input.clone();
        self.lines.push(Line::Input(source.clone()));
        let result = self.runtime.execute(&self.scope, &source);
        self.lines
            .extend(self.runtime.take_output().into_iter().map(Line::Output));
        if let Err(error) = result.and_then(|()| self.write_back(write)) {
            self.lines.push(Line::Error(error.to_string()));
        }
    }

    /// Writes the paths the script inserted, those not written yet, to the document.
    fn write_back(&mut self, write: &mut dyn FnMut(&NewPath) -> bool) -> Result<(), Error> {
        let (scope, written) = (self.scope.handle().clone(), self.written.clone());
        self.runtime.engine().with_call(|call| {
            let project = object(call, &scope, "project")?;
            let changes = handle(method(call, &project, "takeChanges", &[])?, "takeChanges()")?;
            let length = call.get(&changes, "length")?;
            for index in 0..call.to_number(&length)? as usize {
                let entry = object(call, &changes, &index.to_string())?;
                let Value::Js(item) = call.get(&entry, "item")? else {
                    continue;
                };
                let class = call.get(&item, "className")?;
                let is_written = method(call, &written, "has", &[Value::Js(item.clone())])?;
                let is_inserted = method(call, &item, "isInserted", &[])?;
                if call.to_string(&class)? != "Path"
                    || matches!(is_written, Value::Bool(true))
                    || !matches!(is_inserted, Value::Bool(true))
                {
                    continue;
                }
                let json = method(call, &item, "exportJSON", &[])?;
                let json: Json = serde_json::from_str(&call.to_string(&json)?)
                    .map_err(|error| Error::Script(error.to_string()))?;
                if let Some(path) = NewPath::from_json(&json)
                    && write(&path)
                {
                    method(call, &written, "add", &[Value::Js(item)])?;
                }
            }
            Ok(())
        })
    }

    /// The console's panel: the output, and below it the input, which Cmd+Enter or Run runs.
    pub fn ui(&mut self, ui: &mut egui::Ui, write: &mut dyn FnMut(&NewPath) -> bool) {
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
            self.run(write);
        }
    }
}
