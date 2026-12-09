//! A script's runtime: Scriptographer's runtime with its scope and the document bridge, for a
//! script run from its file or for the code typed in the console. What it prints goes to the
//! console's log; the console runs each script (`console.rs`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use illustrator_sdk as sdk;
use scriptographer_runtime::overlay::{BezPath, Recording, View};
use scriptographer_runtime::{
    Engine, Error, PaletteEvent, Runtime, Scope, Setup, V8, Value, call_bundle, method, object,
    truthy,
};
use serde_json::Value as Json;

use crate::bridge;
use crate::console::{Line, ToolEvent};
use crate::effects::Registry;
use crate::suites::Suites;

type Handle = <V8 as Engine>::Handle;

pub struct Script {
    pub id: u64,
    /// The script it runs, a file or a package (see `is_script()`); none for the console's.
    pub path: Option<PathBuf>,
    runtime: Runtime<V8>,
    scope: Scope<Handle>,
    effects: Rc<RefCell<Registry>>,
    /// The palettes it opened or changed since the host last took them.
    palettes: Vec<Json>,
}

impl Script {
    pub fn new(
        id: u64,
        path: Option<PathBuf>,
        suites: Suites,
        plugin: sdk::SPPluginRef,
        effects: Rc<RefCell<Registry>>,
    ) -> Result<Self, Error> {
        let mut runtime = Runtime::<V8>::new()?;
        let scope = runtime.create_scope(1000.0, 1000.0)?;
        bridge::install(&mut runtime, suites, plugin, effects.clone(), id)?;
        // Its dialogs wait for the user's answer, as Scriptographer's did:
        runtime.set_ask(Box::new(move |question| crate::ask::ask(suites, question)));
        if let Some(path) = &path {
            let storage = std::env::var_os("HOME").map(|home| {
                PathBuf::from(home).join("Library/Application Support/Scriptographer/Storage")
            });
            let setup = Setup {
                file: Some(file(path).to_string_lossy().into_owned()),
                storage,
                ..Setup::default()
            };
            runtime.set_script(&setup)?;
        }
        Ok(Self {
            id,
            path,
            runtime,
            scope,
            effects,
            palettes: Vec::new(),
        })
    }

    /// Runs `source` on the documents as they are now, and writes what it changed back.
    pub fn run(&mut self, source: &str, log: &mut Vec<Line>) {
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.execute(&self.scope, source));
        self.finish(result, log);
    }

    /// Sends `event` to the script's tool, at `time` in seconds. Returns whether it prevented the
    /// default of a key, which then is the tool's alone.
    pub fn tool_event(&mut self, event: ToolEvent, time: f64, log: &mut Vec<Line>) -> bool {
        let mut prevented = false;
        let result = match event {
            // The user may have changed the document since the last drag, or the tool was away:
            // drags and moves go on with what the script has.
            ToolEvent::Mouse(kind, point, modifiers) => {
                let refreshed = if kind == scriptographer_runtime::MouseEvent::Down {
                    bridge::refresh(&mut self.runtime, &self.scope)
                } else {
                    Ok(())
                };
                refreshed.and_then(|()| {
                    self.runtime
                        .mouse_event(&self.scope, kind, point, modifiers, time)
                })
            }
            ToolEvent::Activate(active) => bridge::refresh(&mut self.runtime, &self.scope)
                .and_then(|()| self.runtime.activate_tool(&self.scope, active)),
            ToolEvent::Key(key) => self
                .runtime
                .key_event(
                    &self.scope,
                    key.down,
                    &key.key,
                    key.character.as_deref(),
                    key.modifiers,
                )
                .map(|by_tool| prevented = by_tool),
        };
        self.finish(result, log);
        prevented
    }

    /// Sends what the user did in its palette `id`.
    pub fn palette_event(&mut self, id: u64, event: PaletteEvent, log: &mut Vec<Line>) {
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.palette_event(id, event));
        self.finish(result, log);
    }

    /// Whether its timers or frame callbacks are due, by its runtime's clock.
    pub fn is_due(&self) -> bool {
        self.runtime
            .next_turn()
            .is_some_and(|due| due <= self.runtime.time())
    }

    /// Runs its timers and frame callbacks that are due.
    pub fn run_timers(&mut self, log: &mut Vec<Line>) {
        let result = bridge::refresh(&mut self.runtime, &self.scope)
            .and_then(|()| self.runtime.run_timers());
        self.finish(result, log);
    }

    /// The paths in `items` (Paper.js JSON), in their coordinates.
    pub fn paths(&mut self, items: &[Json]) -> Result<Vec<BezPath>, Error> {
        self.runtime.paths(&self.scope, items)
    }

    /// What its effect `kind` draws of `art` with `parameters` (JSON): Paper.js JSON.
    pub fn apply_effect(
        &mut self,
        kind: &str,
        parameters: &str,
        art: &Json,
        log: &mut Vec<Line>,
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
        log.extend(self.runtime.take_output().into_iter().map(Line::Output));
        match output? {
            Value::String(output) => serde_json::from_str(&output)
                .map_err(|error| Error::Script(format!("the effect's art: {error}"))),
            _ => Err(Error::Script("the effect drew nothing".into())),
        }
    }

    /// Reads again what changed in the document since it last did.
    pub fn reload(&mut self) -> Result<(), Error> {
        bridge::refresh(&mut self.runtime, &self.scope)
    }

    /// What its items' draw handlers draw for `view`.
    pub fn record_overlay(&mut self, view: View) -> Result<Option<Recording>, Error> {
        // The current document's project, which may not be the one the script last worked on:
        bridge::follow_document(&mut self.runtime, &self.scope)?;
        let scope = self.scope.handle().clone();
        let project = self
            .runtime
            .engine()
            .with_call(|call| object(call, &scope, "project"))?;
        self.runtime.record_overlay(&project, view)
    }

    pub fn has_tool(&mut self) -> bool {
        self.runtime.has_tool(&self.scope).unwrap_or(false)
    }

    /// Whether its tool handles keys, which then are its own on the canvas.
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

    /// Whether it set `script.keepAlive`, to keep running when another script runs.
    pub fn keeps_alive(&mut self) -> bool {
        self.runtime.keep_alive().unwrap_or(false)
    }

    /// Whether it has anything left to do: a tool, palettes, timers, requests or effects.
    pub fn is_running(&mut self) -> bool {
        self.has_tool()
            || self.runtime.has_palettes()
            || self.runtime.is_running()
            || self.effects.borrow().defines(self.id)
    }

    /// Whether it runs the file `path`.
    pub fn runs(&self, path: &Path) -> bool {
        self.path.as_deref() == Some(path)
    }

    /// The palettes it opened or changed since the last call, each `{id, title, components}`.
    pub fn take_palettes(&mut self) -> Vec<Json> {
        std::mem::take(&mut self.palettes)
    }

    pub fn has_palettes_to_show(&self) -> bool {
        !self.palettes.is_empty()
    }

    /// The script effects its last run gave art, for the host to give once no script runs, as
    /// Illustrator runs them right away.
    pub fn take_pending_effects(&mut self) -> Vec<(sdk::AIArtHandle, Vec<Json>)> {
        bridge::with(&self.runtime, |bridge| {
            std::mem::take(&mut bridge.pending_effects)
        })
        .unwrap_or_default()
    }

    /// Logs what it printed and how it failed, after writing what it changed back, as far as it
    /// got, and keeps the palettes it opened or changed.
    fn finish(&mut self, result: Result<(), Error>, log: &mut Vec<Line>) {
        log.extend(self.runtime.take_output().into_iter().map(Line::Output));
        let written = bridge::write_back(&mut self.runtime, &self.scope);
        for error in [result.err(), written.err()].into_iter().flatten() {
            log.push(Line::Error(error.to_string()));
        }
        if let Err(error) = self.runtime.keep_preferences() {
            log.push(Line::Error(error.to_string()));
        }
        match self.runtime.take_palettes() {
            Ok(palettes) => self.palettes.extend(palettes),
            Err(error) => log.push(Line::Error(error.to_string())),
        }
    }
}

/// Whether `path` is a script: a `.js` file, or a package, a `.js` folder that runs its
/// `main.js`.
pub fn is_script(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "js")
        && (path.is_file() || path.join("main.js").is_file())
}

/// The file the script `path` runs: a package's `main.js`.
pub fn file(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("main.js")
    } else {
        path.to_path_buf()
    }
}

impl Drop for Script {
    /// Its effects leave their art as it is once it ended.
    fn drop(&mut self) {
        if let Ok(mut effects) = self.effects.try_borrow_mut() {
            effects.forget_owner(self.id);
        }
    }
}
