//! The scripts tab: the scripts in a folder the user picks, as a tree, which run on a double-click
//! or with Run.

use std::path::{Path, PathBuf};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};

use crate::console::Console;
use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

pub struct Scripts {
    suites: Suites,
    folder: Option<PathBuf>,
    selected: Option<PathBuf>,
}

/// The preference that keeps the folder.
const PREFIX: &std::ffi::CStr = c"Scriptographer";
const FOLDER: &std::ffi::CStr = c"scriptsFolder";

impl Scripts {
    pub fn new(suites: Suites) -> Self {
        let folder = folder_preference(&suites).filter(|folder| folder.is_dir());
        Self {
            suites,
            folder,
            selected: None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, console: &mut Console) {
        ui.horizontal(|ui| {
            if ui.button("Choose Folder…").clicked()
                && let Some(folder) = choose_folder()
            {
                set_folder_preference(&self.suites, &folder);
                self.folder = Some(folder);
            }
            let run = ui.add_enabled(self.selected.is_some(), egui::Button::new("Run"));
            if run.clicked()
                && let Some(file) = self.selected.clone()
            {
                console.run_file(&file);
            }
        });
        ui.separator();
        let Some(folder) = self.folder.clone() else {
            ui.label("Choose the folder your scripts are in.");
            return;
        };
        let mut run = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                self.tree(ui, &folder, &mut run);
            });
        if let Some(file) = run {
            console.run_file(&file);
        }
    }

    /// The scripts in `folder`: its folders first, then its files, each by name.
    fn tree(&mut self, ui: &mut egui::Ui, folder: &Path, run: &mut Option<PathBuf>) {
        let (folders, files) = entries(folder);
        for child in folders {
            let name = child
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            egui::CollapsingHeader::new(name)
                .id_salt(&child)
                .show(ui, |ui| self.tree(ui, &child, run));
        }
        for file in files {
            let name = file
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let response = ui.selectable_label(self.selected.as_ref() == Some(&file), name);
            if response.clicked() {
                self.selected = Some(file.clone());
            }
            if response.double_clicked() {
                *run = Some(file);
            }
        }
    }
}

/// The folders and the scripts in `folder`, each sorted by name; hidden ones left out.
fn entries(folder: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
        })
        .collect();
    paths.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
    });
    let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| path.is_dir());
    let files = files
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "js"))
        .collect();
    (folders, files)
}

/// Asks for a folder, in the system's open panel.
fn choose_folder() -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setAllowsMultipleSelection(false);
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URL()?
        .path()
        .map(|path| PathBuf::from(path.to_string()))
}

fn folder_preference(suites: &Suites) -> Option<PathBuf> {
    let preference = suites.preference;
    let mut value = UnicodeString::empty(suites.unicode_string);
    check(call!(preference.GetUnicodeStringPreference(
        PREFIX.as_ptr(),
        FOLDER.as_ptr(),
        value.raw_mut()
    )))
    .ok()?;
    let text = value.text();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

fn set_folder_preference(suites: &Suites, folder: &Path) {
    let preference = suites.preference;
    let value = UnicodeString::new(suites.unicode_string, &folder.to_string_lossy());
    call!(preference.PutUnicodeStringPreference(PREFIX.as_ptr(), FOLDER.as_ptr(), value.raw()));
}
