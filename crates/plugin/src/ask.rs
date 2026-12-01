//! What answers the scripts' dialogs (`Dialog` and the file pickers), as Scriptographer's did:
//! the script waits while the user answers, in Illustrator's alerts and the system's file panels,
//! and for a prompt in a modal window of the prompt's components, laid out as a palette's.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSModalResponseOK, NSOpenPanel, NSSavePanel,
};
use objc2_foundation::{NSString, NSURL};
use scriptographer_runtime::Error;
use serde_json::{Map, Value as Json, json};

use crate::palette_window::PaletteWindow;
use crate::suites::Suites;
use crate::theme::Tokens;

/// The answer to the script's `question`: `true` (OK) or `false`, for a prompt the values by
/// name, for a file panel the path or paths, or `null` (Cancel).
pub fn ask(suites: Suites, question: Json) -> Result<Json, Error> {
    let mtm =
        MainThreadMarker::new().ok_or_else(|| Error::Script("not on the main thread".into()))?;
    let text = |key: &str| question[key].as_str().unwrap_or_default().to_owned();
    Ok(match question["type"].as_str() {
        Some(kind @ ("alert" | "confirm")) => {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str(&text("title")));
            alert.setInformativeText(&NSString::from_str(&text("message")));
            alert.addButtonWithTitle(&NSString::from_str("OK"));
            if kind == "confirm" {
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
            }
            json!(alert.runModal() == NSAlertFirstButtonReturn)
        }
        Some("prompt") => {
            let components = question["components"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            prompt(suites, &text("title"), components).map_or(Json::Null, Json::Object)
        }
        Some(kind @ ("openFile" | "openFiles" | "chooseDirectory")) => {
            let panel = NSOpenPanel::openPanel(mtm);
            let folder = kind == "chooseDirectory";
            panel.setCanChooseDirectories(folder);
            panel.setCanChooseFiles(!folder);
            panel.setAllowsMultipleSelection(kind == "openFiles");
            start_in(&panel, &question);
            if panel.runModal() != NSModalResponseOK {
                return Ok(Json::Null);
            }
            let paths: Vec<String> = panel
                .URLs()
                .iter()
                .filter_map(|url| url.path().map(|path| path.to_string()))
                .collect();
            if kind == "openFiles" {
                json!(paths)
            } else {
                paths.into_iter().next().map_or(Json::Null, Json::String)
            }
        }
        Some("saveFile") => {
            let panel = NSSavePanel::savePanel(mtm);
            start_in(&panel, &question);
            if panel.runModal() != NSModalResponseOK {
                return Ok(Json::Null);
            }
            panel
                .URL()
                .and_then(|url| url.path())
                .map_or(Json::Null, |path| Json::String(path.to_string()))
        }
        other => {
            return Err(Error::Script(format!(
                "Dialogs of type {other:?} aren't supported"
            )));
        }
    })
}

/// Starts `panel` in the question's `path`: a folder, or a file, whose name it suggests.
fn start_in(panel: &NSSavePanel, question: &Json) {
    let Some(path) = question["path"].as_str().map(PathBuf::from) else {
        return;
    };
    let (folder, name) = if path.is_dir() {
        (Some(path.as_path()), None)
    } else {
        (path.parent(), path.file_name())
    };
    if let Some(folder) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&folder.to_string_lossy()));
        panel.setDirectoryURL(Some(&url));
    }
    if let Some(name) = name {
        panel.setNameFieldStringValue(&NSString::from_str(&name.to_string_lossy()));
    }
}

/// The values of `components` the user gives in a modal window called `title`; none when they
/// cancel.
fn prompt(suites: Suites, title: &str, components: Vec<Json>) -> Option<Map<String, Json>> {
    let values: Map<String, Json> = components
        .iter()
        .filter_map(|c| Some((c["name"].as_str()?.to_owned(), c["value"].clone())))
        .collect();
    let values = Rc::new(RefCell::new(values));
    let confirmed = Rc::new(Cell::new(false));
    let ui = {
        let (values, confirmed) = (values.clone(), confirmed.clone());
        Box::new(move |ui: &mut egui::Ui| {
            Tokens::read(&suites).apply(ui.ctx());
            egui::Frame::NONE.inner_margin(12.0).show(ui, |ui| {
                crate::palettes::form(ui, &components, &mut values.borrow_mut());
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("OK").clicked() {
                        confirmed.set(true);
                        stop_modal(std::ptr::null());
                    }
                    if ui.button("Cancel").clicked() {
                        stop_modal(std::ptr::null());
                    }
                });
            });
        })
    };
    let window = PaletteWindow::new(title, ui, stop_modal)?;
    let rows = values.borrow().len() as f64;
    window.fit(360.0, 70.0 + rows * 28.0, Tokens::read(&suites).dark);
    window.run_modal();
    confirmed.get().then(|| values.take())
}

/// Ends the modal window, as its buttons or its close button do.
fn stop_modal(_window: *const c_void) {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).stopModal();
    }
}
