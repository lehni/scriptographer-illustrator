//! The Scriptographer panel, as VectorCraft's and the original Scriptographer's: the scripts folder
//! as a tree. Tool scripts (they define mouse or key handlers) have a pencil, the one the
//! Scriptographer tool stands for a coloured one. Double-click opens a script in its editor. The
//! bottom bar runs the selected script, opens it in its editor or shows it in its folder, and on
//! the right shows or hides the console. The arrow keys move the selection and open and close
//! folders, Return opens the selected script in its editor (a folder: opens or closes it) and ⌘E
//! runs it. The folder's context menu changes it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Align2, FontId, Sense, Ui, vec2};
use illustrator_sdk as sdk;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};

use crate::console::Console;
use crate::suites::{OptionalSuite, Suites, call, check};
use crate::theme::Tokens;
use crate::unicode::UnicodeString;
use crate::widgets::{self, BUTTON, GAP};

const ROW: f32 = 22.0;
const INDENT: f32 = 14.0;

/// The preference that keeps the folder.
const PREFIX: &std::ffi::CStr = c"Scriptographer";
const FOLDER: &std::ffi::CStr = c"scriptsFolder";

pub struct Scripts {
    suites: Suites,
    folder: Option<PathBuf>,
    selected: Option<PathBuf>,
    open: BTreeSet<PathBuf>,
    /// Whether each script is a tool script, for the time it was last changed.
    tools: HashMap<PathBuf, (SystemTime, bool)>,
    /// The tool script, which the Scriptographer tool stands for, and the scripts that run, as the
    /// console last said.
    active: Option<PathBuf>,
    running: Vec<PathBuf>,
}

struct Entry {
    name: String,
    path: PathBuf,
    folder: bool,
}

/// What the bottom bar creates.
enum Create {
    Script,
    Folder,
}

enum Action {
    Select,
    Toggle,
    Edit,
    ChooseFolder,
}

impl Scripts {
    pub fn new(suites: Suites) -> Self {
        let folder = folder_preference(&suites).filter(|folder| folder.is_dir());
        let open = folder.iter().cloned().collect();
        Self {
            suites,
            folder,
            selected: None,
            open,
            tools: HashMap::new(),
            active: None,
            running: Vec::new(),
        }
    }

    /// The panel. `toggle_console` shows or hides the console's panel.
    pub fn ui(&mut self, ui: &mut Ui, console: &mut Console, toggle_console: impl FnOnce()) {
        let Some(folder) = self.folder.clone() else {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Choose the folder your scripts are in.")
                    .color(Tokens::get(ui.ctx()).text)
                    .size(12.5),
            );
            ui.add_space(4.0);
            if ui.button("Choose Scripts Folder…").clicked() {
                self.choose_folder();
            }
            return;
        };
        let rows = self.rows(&folder);
        let (mut run, mut edit) = (None, None);
        let mut toggle = false;
        let mut create = None;
        let mut stop = false;
        self.active = console.tool_path();
        self.running = console.running();
        // Laid out from the bottom: the bar stays at the bottom, the tree takes the height above it.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            widgets::bottom_bar(ui, |ui| {
                let script = self.selected.clone().filter(|path| path.is_file());
                if widgets::icon_button(ui, "play", "Execute Script", script.is_some(), BUTTON)
                    .clicked()
                {
                    run = script.clone();
                }
                stop = widgets::icon_button(
                    ui,
                    "square",
                    "Stop Running Scripts",
                    !self.running.is_empty(),
                    BUTTON,
                )
                .clicked();
                ui.add_space(GAP);
                if widgets::icon_button(ui, "file-pen", "Edit Script…", script.is_some(), BUTTON)
                    .clicked()
                {
                    edit = script.clone();
                }
                if widgets::icon_button(
                    ui,
                    "folder-open",
                    "Show in Folder",
                    self.selected.is_some(),
                    BUTTON,
                )
                .clicked()
                    && let Some(path) = &self.selected
                {
                    reveal(path);
                }
                ui.add_space(GAP);
                // New scripts and folders go in the selected folder, or the selected script's:
                if widgets::icon_button(ui, "file-plus", "Create a New Script…", true, BUTTON)
                    .clicked()
                {
                    create = Some(Create::Script);
                }
                if widgets::icon_button(ui, "folder-plus", "Create New Folder…", true, BUTTON)
                    .clicked()
                {
                    create = Some(Create::Folder);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    toggle =
                        widgets::icon_button(ui, "terminal", "Show / Hide Console", true, BUTTON)
                            .clicked();
                });
            });
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("tree")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (depth, entry) in &rows {
                            match self.row(ui, *depth, entry) {
                                Some(Action::Select) => self.selected = Some(entry.path.clone()),
                                Some(Action::Toggle) => self.toggle(&entry.path),
                                Some(Action::Edit) => edit = Some(entry.path.clone()),
                                Some(Action::ChooseFolder) => self.choose_folder(),
                                None => {}
                            }
                        }
                    });
            });
        });
        self.keys(ui.ctx(), &rows, &mut run, &mut edit);
        if toggle {
            toggle_console();
        }
        if let Some(create) = create {
            let into = self.selected.as_ref().and_then(|path| {
                if path.is_dir() {
                    Some(path.clone())
                } else {
                    path.parent().map(Path::to_path_buf)
                }
            });
            let into = into.unwrap_or(folder);
            let made = match create {
                Create::Script => new_script(&into),
                Create::Folder => self.new_folder(&into),
            };
            // The new script or folder is selected, its folders open:
            if let Some(made) = made {
                self.open
                    .extend(made.ancestors().skip(1).map(Path::to_path_buf));
                self.selected = Some(made);
            }
        }
        if let Some(path) = run {
            console.run_file(&path);
        }
        if stop {
            console.stop();
        }
        if let Some(path) = edit {
            open(&path);
        }
    }

    /// A new folder in `folder`, named in Illustrator's dialog, which suggests the first free
    /// Untitled N, as in Scriptographer.
    fn new_folder(&self, folder: &Path) -> Option<PathBuf> {
        let user = OptionalSuite::<sdk::AIUserSuite>::acquire(
            self.suites.basic,
            sdk::kAIUserSuite,
            sdk::kAIUserSuiteVersion,
        )?;
        let user_suite = user.suite;
        let text = |text: &str| UnicodeString::new(self.suites.unicode_string, text);
        let (title, label) = (text("New Folder"), text("Name:"));
        let mut name = text(&free_name(folder, "Untitled", ""));
        let asked = call!(user_suite.GetInputFromUser(
            title.raw(),
            std::ptr::null(),
            label.raw(),
            name.raw_mut(),
            None,
            std::ptr::null_mut(),
            0
        ));
        let name = name.text();
        if asked != 0 || name.trim().is_empty() || name.contains('/') {
            return None;
        }
        let path = folder.join(name.trim());
        std::fs::create_dir(&path).ok().map(|()| path)
    }

    /// Asks for the scripts folder, and keeps it in Illustrator's preferences.
    pub fn choose_folder(&mut self) {
        if let Some(folder) = choose_folder() {
            set_folder_preference(&self.suites, &folder);
            self.open = BTreeSet::from([folder.clone()]);
            self.folder = Some(folder);
            self.selected = None;
        }
    }

    /// The visible rows: the folder, and the contents of open folders, with their depth. Listed
    /// each time they show, as scripts change outside Illustrator.
    fn rows(&mut self, folder: &Path) -> Vec<(usize, Entry)> {
        let mut rows = vec![(
            0,
            Entry {
                name: file_name(folder),
                path: folder.to_path_buf(),
                folder: true,
            },
        )];
        let mut at = 0;
        while at < rows.len() {
            let (depth, entry) = &rows[at];
            if entry.folder && self.open.contains(&entry.path) {
                let children = entries(&entry.path)
                    .into_iter()
                    .map(|child| (depth + 1, child))
                    .collect::<Vec<_>>();
                rows.splice(at + 1..at + 1, children);
            }
            at += 1;
        }
        rows
    }

    fn toggle(&mut self, path: &Path) {
        if !self.open.remove(path) {
            self.open.insert(path.to_path_buf());
        }
    }

    /// Whether the script at `path` defines mouse or key handlers, which makes it a tool.
    fn is_tool(&mut self, path: &Path) -> bool {
        let modified = std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Some((time, tool)) = self.tools.get(path)
            && *time == modified
        {
            return *tool;
        }
        const HANDLERS: [&str; 6] = [
            "onMouseDown",
            "onMouseUp",
            "onMouseDrag",
            "onMouseMove",
            "onKeyDown",
            "onKeyUp",
        ];
        let source = std::fs::read_to_string(path).unwrap_or_default();
        let tool =
            source.contains("tool.") || HANDLERS.iter().any(|handler| source.contains(handler));
        self.tools.insert(path.to_path_buf(), (modified, tool));
        tool
    }

    fn row(&mut self, ui: &mut Ui, depth: usize, entry: &Entry) -> Option<Action> {
        let t = Tokens::get(ui.ctx());
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        if self.selected.as_deref() == Some(&entry.path) {
            ui.painter().rect_filled(rect, 0.0, t.row_selected);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, 0.0, t.hover);
        }
        let x = rect.left() + 4.0 + depth as f32 * INDENT;
        let icon_rect = |x: f32| {
            egui::Rect::from_center_size(egui::pos2(x + 7.0, rect.center().y), vec2(14.0, 14.0))
        };
        let mut action = None;
        let icon = if entry.folder {
            let disclosure = icon_rect(x);
            let toggle = ui.interact(
                disclosure,
                ui.scope_id().with(("disclosure", &entry.path)),
                Sense::click(),
            );
            let open = self.open.contains(&entry.path);
            widgets::paint_icon(
                ui,
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                disclosure,
                t.text_dim,
            );
            if toggle.clicked() {
                action = Some(Action::Toggle);
            }
            "folder-open"
        } else if self.is_tool(&entry.path) {
            "dc-scriptographer-tool"
        } else {
            "file-code"
        };
        // The tool script the Scriptographer tool stands for has the coloured pencil.
        if self.active.as_deref() == Some(&entry.path) {
            widgets::paint_icon(
                ui,
                "dc-scriptographer-tool-active",
                icon_rect(x + 16.0),
                egui::Color32::WHITE,
            );
        } else {
            widgets::paint_icon(ui, icon, icon_rect(x + 16.0), t.icon);
        }
        ui.painter().text(
            egui::pos2(x + 36.0, rect.center().y),
            Align2::LEFT_CENTER,
            &entry.name,
            FontId::proportional(12.5),
            if self.running.contains(&entry.path) {
                t.accent
            } else {
                t.text_strong
            },
        );
        resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::ListItem,
                true,
                self.selected.as_deref() == Some(&entry.path),
                &entry.name,
            )
        });
        // The folder's menu changes it:
        if depth == 0 {
            resp.context_menu(|ui| {
                if ui.button("Choose Scripts Folder…").clicked() {
                    action = Some(Action::ChooseFolder);
                }
            });
        }
        if action.is_none() {
            if resp.double_clicked() {
                action = Some(if entry.folder {
                    Action::Toggle
                } else {
                    Action::Edit
                });
            } else if resp.clicked() {
                action = Some(Action::Select);
            }
        }
        action
    }

    /// The panel's keys, as the original Scriptographer's: ↑ and ↓ select the row above or below,
    /// ← and → close and open the selected folder, Return opens the selected script in its editor
    /// (a folder: opens or closes it) and ⌘E runs it.
    fn keys(
        &mut self,
        ctx: &egui::Context,
        rows: &[(usize, Entry)],
        run: &mut Option<PathBuf>,
        edit: &mut Option<PathBuf>,
    ) {
        use egui::{Key, Modifiers};
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|selected| rows.iter().position(|(_, entry)| &entry.path == selected));
        let folder = at
            .and_then(|i| rows.get(i))
            .is_some_and(|(_, entry)| entry.folder);
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let path = |i: usize| rows.get(i).map(|(_, entry)| entry.path.clone());
        if pressed(Key::ArrowDown) {
            self.selected = path(at.map_or(0, |i| (i + 1).min(rows.len().saturating_sub(1))))
                .or(self.selected.take());
        } else if pressed(Key::ArrowUp) {
            self.selected = path(at.map_or(0, |i| i.saturating_sub(1))).or(self.selected.take());
        } else if pressed(Key::ArrowRight) {
            if folder && let Some(selected) = &self.selected {
                self.open.insert(selected.clone());
            }
        } else if pressed(Key::ArrowLeft) {
            // A folder closes; in an open folder's script, its folder is selected.
            if let Some(selected) = self.selected.clone() {
                if folder && self.open.contains(&selected) {
                    self.open.remove(&selected);
                } else if let Some(parent) = selected
                    .parent()
                    .filter(|parent| rows.iter().any(|(_, entry)| entry.path == *parent))
                {
                    self.selected = Some(parent.to_path_buf());
                }
            }
        } else if pressed(Key::Enter) {
            match self.selected.clone() {
                Some(selected) if folder => self.toggle(&selected),
                Some(selected) => *edit = Some(selected),
                None => {}
            }
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::E))
            && !folder
            && let Some(selected) = self.selected.clone()
        {
            *run = Some(selected);
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The folders and scripts in `folder`: folders first, each sorted by name; hidden ones left out.
fn entries(folder: &Path) -> Vec<Entry> {
    let mut entries: Vec<Entry> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !file_name(path).starts_with('.'))
        .filter_map(|path| {
            let folder = path.is_dir();
            (folder || path.extension().is_some_and(|ext| ext == "js")).then(|| Entry {
                name: file_name(&path),
                path,
                folder,
            })
        })
        .collect();
    entries.sort_by_key(|entry| (!entry.folder, entry.name.to_lowercase()));
    entries
}

fn url(path: &Path) -> objc2::rc::Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

/// A new, empty script in `folder`, named in the save panel, which suggests the first free
/// Untitled N.js, as in Scriptographer.
fn new_script(folder: &Path) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setDirectoryURL(Some(&url(folder)));
    panel.setNameFieldStringValue(&NSString::from_str(&free_name(folder, "Untitled", ".js")));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let path = PathBuf::from(panel.URL()?.path()?.to_string());
    // The panel may have asked whether to replace a file: a new script never does.
    if path.exists() {
        return None;
    }
    std::fs::write(&path, "").ok().map(|()| path)
}

/// The first of `base`, `base 2`, `base 3`… with `extension` that `folder` has no file of.
fn free_name(folder: &Path, base: &str, extension: &str) -> String {
    (1..)
        .map(|n| {
            if n == 1 {
                format!("{base}{extension}")
            } else {
                format!("{base} {n}{extension}")
            }
        })
        .find(|name| !folder.join(name).exists())
        .unwrap_or_default()
}

/// Opens the script at `path` in the editor the system opens scripts in.
fn open(path: &Path) {
    NSWorkspace::sharedWorkspace().openURL(&url(path));
}

/// Shows `path` selected in its folder, in the Finder.
fn reveal(path: &Path) {
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url(path)]));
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
