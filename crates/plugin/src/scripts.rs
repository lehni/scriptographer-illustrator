//! The Scriptographer panel, as VectorCraft's and the original Scriptographer's: the scripts folder
//! as a tree. Tool scripts (they define mouse or key handlers) have a pencil, the one the
//! Scriptographer tool stands for a coloured one. Double-click opens a script in its editor. The
//! bottom bar runs the selected script, opens it in its editor or shows it in its folder, and on
//! the right shows or hides the console. The arrow keys move the selection and open and close
//! folders, Return opens the selected script in its editor (a folder: opens or closes it) and ⌘E
//! runs it. Its folders are the script folders the user manages (`folders`), each a root of the
//! tree; their context menu opens Manage Script Folders.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use egui::{Align2, FontId, Sense, Ui, vec2};
use illustrator_sdk as sdk;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel, NSWorkspace};
use objc2_foundation::{NSArray, NSFileManager, NSString, NSURL};

use crate::console::Console;
use crate::folders::{self, ScriptFolder};
use crate::script::is_script;
use crate::suites::{OptionalSuite, Suites, call};
use crate::theme::Tokens;
use crate::unicode::UnicodeString;
use crate::widgets::{self, BUTTON, GAP};

/// The tree's rows, as tight as Illustrator's lists.
const ROW: f32 = 20.0;
const INDENT: f32 = 14.0;

pub struct Scripts {
    suites: Suites,
    /// The script folders, which Manage Script Folders changes too.
    folders: Rc<RefCell<Vec<ScriptFolder>>>,
    selected: Option<PathBuf>,
    open: BTreeSet<PathBuf>,
    /// Whether each script is a tool script, for the time it was last changed.
    tools: HashMap<PathBuf, (SystemTime, bool)>,
    /// The tool script, which the Scriptographer tool stands for, and the scripts that run, as the
    /// console last said.
    active: Option<PathBuf>,
    running: Vec<PathBuf>,
    /// The context menu that shows, as the commands of its items, separators as `None`.
    menu: Vec<Option<Command>>,
    /// The script or folder renamed in its row, the name as typed, and whether its field takes
    /// the focus yet.
    renaming: Option<(PathBuf, String, bool)>,
    /// A click on the selected row's name, which renames it, as in the Finder, unless it turns
    /// into a double click until the time given.
    rename_click: Option<(PathBuf, f64)>,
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
    Menu,
}

/// What the rows' context menu does to the row's script or folder.
#[derive(Clone, Copy)]
enum Command {
    Run,
    Stop,
    Edit,
    Reveal,
    Rename,
    Duplicate,
    Trash,
    NewScript,
    NewFolder,
    ManageFolders,
}

impl Command {
    fn title(self) -> &'static str {
        match self {
            Self::Run => "Run",
            Self::Stop => "Stop",
            Self::Edit => "Edit",
            Self::Reveal => "Show in Folder",
            Self::Rename => "Rename…",
            Self::Duplicate => "Duplicate",
            Self::Trash => "Move to Trash",
            Self::NewScript => "New Script…",
            Self::NewFolder => "New Folder…",
            Self::ManageFolders => "Manage Script Folders…",
        }
    }
}

/// The rows' context menu.
fn menu_id() -> egui::Id {
    egui::Id::NULL.with("scripts-menu")
}

impl Scripts {
    pub fn new(suites: Suites, folders: Rc<RefCell<Vec<ScriptFolder>>>) -> Self {
        // The folders start open:
        let open = folders
            .borrow()
            .iter()
            .map(|folder| folder.path.clone())
            .collect();
        Self {
            suites,
            folders,
            selected: None,
            open,
            tools: HashMap::new(),
            active: None,
            running: Vec::new(),
            menu: Vec::new(),
            renaming: None,
            rename_click: None,
        }
    }

    /// The panel. `toggle_console` shows or hides the console's panel.
    pub fn ui(&mut self, ui: &mut Ui, console: &mut Console, toggle_console: impl FnOnce()) {
        let shown: Vec<ScriptFolder> = (self.folders.borrow().iter())
            .filter(|folder| folder.visible && folder.path.is_dir())
            .cloned()
            .collect();
        if shown.is_empty() {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Add the folder your scripts are in.")
                    .color(Tokens::get(ui.ctx()).text)
                    .size(12.5),
            );
            ui.add_space(4.0);
            if ui.button("Add Folder…").clicked() {
                self.add_folder();
            }
            return;
        }
        let rows = self.rows(&shown);
        let (mut run, mut edit) = (None, None);
        let mut toggle = false;
        let mut create = None;
        let mut stop = false;
        self.active = console.tool_path();
        self.running = console.running();
        // Laid out from the bottom: the bar stays at the bottom, the tree takes the height above it.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            // The bar touches the frame, as in Illustrator's panels:
            ui.spacing_mut().item_spacing.y = 0.0;
            widgets::bottom_bar(ui, |ui| {
                let script = self.selected.clone().filter(|path| is_script(path));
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
            widgets::frame(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("tree")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Rows touch, as in Illustrator's lists:
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (depth, entry) in &rows {
                            match self.row(ui, *depth, entry) {
                                Some(Action::Select) => self.selected = Some(entry.path.clone()),
                                Some(Action::Toggle) => self.toggle(&entry.path),
                                Some(Action::Edit) => edit = Some(entry.path.clone()),
                                Some(Action::Menu) => {
                                    self.selected = Some(entry.path.clone());
                                    self.show_menu(ui.ctx(), *depth, entry);
                                }
                                None => {}
                            }
                        }
                    });
            });
        });
        // What the context menu asked for, on the selected row, as it's the one right-clicked:
        let command = crate::dropdown::picked(ui.ctx(), menu_id())
            .and_then(|index| self.menu.get(index).copied().flatten());
        if let (Some(command), Some(path)) = (command, self.selected.clone()) {
            match command {
                Command::Run => run = Some(path),
                Command::Stop => stop = true,
                Command::Edit => edit = Some(path),
                Command::Reveal => reveal(&path),
                Command::Rename => self.start_rename(&path),
                Command::Duplicate => self.duplicate(&path),
                Command::Trash => {
                    if trash(&path) {
                        self.selected = None;
                    }
                }
                Command::NewScript => create = Some(Create::Script),
                Command::NewFolder => create = Some(Create::Folder),
                Command::ManageFolders => crate::dialogs::show_folders(),
            }
        }
        if let Some((path, at)) = self.rename_click.clone() {
            let now = ui.input(|input| input.time);
            if self.selected.as_ref() != Some(&path) || self.renaming.is_some() {
                self.rename_click = None;
            } else if now >= at {
                self.rename_click = None;
                self.start_rename(&path);
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        // The keys type into the name while a row is renamed:
        if self.renaming.is_none() {
            self.keys(ui.ctx(), &rows, &mut run, &mut edit);
        }
        if toggle {
            toggle_console();
        }
        if let Some(create) = create {
            let into = self.selected.as_ref().and_then(|path| {
                if !is_script(path) {
                    Some(path.clone())
                } else {
                    path.parent().map(Path::to_path_buf)
                }
            });
            // Else in the first of the user's folders, as the Examples are the plug-in's:
            let into = into.or_else(|| {
                (shown.iter())
                    .find(|folder| !folder.is_examples)
                    .map(|folder| folder.path.clone())
            });
            let made = into.and_then(|into| match create {
                Create::Script => new_script(&into),
                Create::Folder => self.new_folder(&into),
            });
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
            open(&crate::script::file(&path));
        }
    }

    /// Shows the context menu of the row of `entry` at `depth`: what can be done with its script or
    /// folder. The script folders are the panel's, and the Examples the plug-in's, so what would
    /// change them is disabled.
    fn show_menu(&mut self, ctx: &egui::Context, depth: usize, entry: &Entry) {
        let can_change = self.can_change(&entry.path);
        let new =
            [Command::NewScript, Command::NewFolder].map(|command| Some((command, can_change)));
        let items: Vec<Option<(Command, bool)>> = if !entry.folder {
            let running = self.running.contains(&entry.path);
            let mut items = vec![Some((Command::Run, true))];
            items.extend(running.then_some(Some((Command::Stop, true))));
            items.extend([Some((Command::Edit, true)), Some((Command::Reveal, true))]);
            items.extend(
                [Command::Rename, Command::Duplicate, Command::Trash]
                    .map(|command| Some((command, can_change))),
            );
            items.push(None);
            items.extend(new);
            items
        } else if depth == 0 {
            let mut items = new.to_vec();
            items.extend([
                Some((Command::Reveal, true)),
                None,
                Some((Command::ManageFolders, true)),
            ]);
            items
        } else {
            let mut items = new.to_vec();
            items.push(Some((Command::Reveal, true)));
            items.extend(
                [Command::Rename, Command::Trash].map(|command| Some((command, can_change))),
            );
            items
        };
        self.menu = items
            .iter()
            .map(|item| item.map(|(command, _)| command))
            .collect();
        let items = (items.iter())
            .map(|item| item.map(|(command, enabled)| (command.title().to_owned(), enabled)))
            .collect();
        crate::dropdown::context(ctx, menu_id(), items);
    }

    /// A name asked for in Illustrator's dialog `title`, which suggests `name`; none when cancelled,
    /// empty, or not a name for a file.
    fn ask_name(&self, title: &str, name: &str) -> Option<String> {
        let user = OptionalSuite::<sdk::AIUserSuite>::acquire(
            self.suites.basic,
            sdk::kAIUserSuite,
            sdk::kAIUserSuiteVersion,
        )?;
        let user_suite = user.suite;
        let text = |text: &str| UnicodeString::new(self.suites.unicode_string, text);
        let (title, label) = (text(title), text("Name:"));
        let mut name = text(name);
        let asked = call!(user_suite.GetInputFromUser(
            title.raw(),
            std::ptr::null(),
            label.raw(),
            name.raw_mut(),
            None,
            std::ptr::null_mut(),
            0
        ));
        let name = name.text().trim().to_owned();
        (asked == 0 && !name.is_empty() && !name.contains('/')).then_some(name)
    }

    /// A new folder in `folder`, named in Illustrator's dialog, which suggests the first free
    /// Untitled N, as in Scriptographer.
    fn new_folder(&self, folder: &Path) -> Option<PathBuf> {
        let name = self.ask_name("New Folder", &free_name(folder, "Untitled", ""))?;
        let path = folder.join(name);
        std::fs::create_dir(&path).ok().map(|()| path)
    }

    /// Whether `path` may change: not when it's in the Examples, which are the plug-in's.
    fn can_change(&self, path: &Path) -> bool {
        !(self.folders.borrow().iter())
            .any(|folder| folder.is_examples && path.starts_with(&folder.path))
    }

    /// Starts renaming the script or folder `path` in its row: a script folder by the name in the
    /// list, as Manage Script Folders does, the others by their file's name.
    fn start_rename(&mut self, path: &Path) {
        let listed = (self.folders.borrow().iter())
            .find(|folder| folder.path == path)
            .map(|folder| folder.name.clone());
        let name = listed.unwrap_or_else(|| file_name(path));
        self.renaming = Some((path.to_path_buf(), name, true));
    }

    /// Renames the script or folder `path` to `name`, unless one of it is there; selected, and open
    /// as it was. A script keeps its extension when the name has none, so it stays in the panel.
    fn rename(&mut self, path: &Path, name: &str) {
        let name = name.trim();
        if name.is_empty() || name.contains('/') {
            return;
        }
        let listed = self
            .folders
            .borrow()
            .iter()
            .position(|folder| folder.path == path);
        if let Some(index) = listed {
            let mut folders = self.folders.borrow_mut();
            folders[index].name = name.to_owned();
            folders::save(&self.suites, &folders);
            return;
        }
        let Some(folder) = path.parent() else {
            return;
        };
        let mut name = name.to_owned();
        if is_script(path)
            && Path::new(&name).extension().is_none()
            && let Some(extension) = path.extension()
        {
            name = format!("{name}.{}", extension.to_string_lossy());
        }
        let renamed = folder.join(name);
        if renamed == path || renamed.exists() || std::fs::rename(path, &renamed).is_err() {
            return;
        }
        // Its open folders, and itself, stay open under their new path:
        let moved: Vec<PathBuf> = (self.open.iter())
            .filter(|open| open.starts_with(path))
            .cloned()
            .collect();
        for open in moved {
            self.open.remove(&open);
            if let Ok(rest) = open.strip_prefix(path) {
                self.open.insert(renamed.join(rest));
            }
        }
        self.selected = Some(renamed);
    }

    /// A copy of the script `path` next to it, named as the Finder names copies; selected.
    fn duplicate(&mut self, path: &Path) {
        let (Some(folder), Some(stem)) = (path.parent(), path.file_stem()) else {
            return;
        };
        let extension = path
            .extension()
            .map(|extension| format!(".{}", extension.to_string_lossy()))
            .unwrap_or_default();
        let base = format!("{} copy", stem.to_string_lossy());
        let copy = folder.join(free_name(folder, &base, &extension));
        if NSFileManager::defaultManager()
            .copyItemAtURL_toURL_error(&url(path), &url(&copy))
            .is_ok()
        {
            self.selected = Some(copy);
        }
    }

    /// Asks for a folder of scripts, and adds it to the script folders.
    fn add_folder(&mut self) {
        if let Some(path) = choose_folder() {
            let mut folders = self.folders.borrow_mut();
            folders.push(ScriptFolder {
                name: file_name(&path),
                path: path.clone(),
                visible: true,
                is_examples: false,
            });
            folders::save(&self.suites, &folders);
            self.open.insert(path);
        }
    }

    /// The field that renames its row's script or folder, in `rect`: focused with the name selected
    /// up to its extension as it starts, Return or leaving it renames, Escape doesn't.
    fn rename_field(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let Some((path, name, starts)) = &mut self.renaming else {
            return;
        };
        let id = egui::Id::NULL.with(("rename", &*path));
        // As high as the row, its text where the row's name was, so nothing moves:
        let font = FontId::proportional(12.5);
        let text_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
        // In a child of its own, as the row took its room already:
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let resp = field.add(
            egui::TextEdit::singleline(name)
                .id(id)
                .font(font)
                .margin(egui::vec2(4.0, (rect.height() - text_height) / 2.0))
                .min_size(rect.size()),
        );
        if std::mem::take(starts) {
            resp.request_focus();
            let stem = Path::new(name.as_str())
                .file_stem()
                .filter(|_| is_script(path))
                .map_or(name.chars().count(), |stem| {
                    stem.to_string_lossy().chars().count()
                });
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(stem),
                )));
            state.store(ui.ctx(), id);
        } else if resp.lost_focus() {
            let cancelled = ui.input(|input| input.key_pressed(egui::Key::Escape));
            if let Some((path, name, _)) = self.renaming.take()
                && !cancelled
            {
                self.rename(&path, &name);
            }
        }
    }

    /// The visible rows: the folders `shown`, and the contents of open folders, with their depth.
    /// Listed each time they show, as scripts change outside Illustrator.
    fn rows(&mut self, shown: &[ScriptFolder]) -> Vec<(usize, Entry)> {
        let mut rows: Vec<(usize, Entry)> = shown
            .iter()
            .map(|folder| {
                let entry = Entry {
                    name: folder.name.clone(),
                    path: folder.path.clone(),
                    folder: true,
                };
                (0, entry)
            })
            .collect();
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
        let x = rect.left() + 3.0 + depth as f32 * INDENT;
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
        if self
            .renaming
            .as_ref()
            .is_some_and(|(path, ..)| *path == entry.path)
        {
            self.rename_field(
                ui,
                egui::Rect::from_min_max(egui::pos2(x + 32.0, rect.top()), rect.max),
            );
            return None;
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
        if resp.secondary_clicked() {
            action = Some(Action::Menu);
        }
        // A click on the name of the row that's selected already renames it, once it's no double
        // click, as in the Finder:
        let now = ui.input(|input| input.time);
        if resp.double_clicked() {
            self.rename_click = None;
        } else if resp.clicked()
            && self.selected.as_deref() == Some(&entry.path)
            && resp
                .interact_pointer_pos()
                .is_some_and(|pointer| pointer.x >= x + 32.0)
            && self.can_change(&entry.path)
        {
            // The system's, as the Finder waits for it:
            let interval = objc2_app_kit::NSEvent::doubleClickInterval();
            self.rename_click = Some((entry.path.clone(), now + interval));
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

pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The folders and scripts in `folder`: folders first, each sorted by name; hidden ones, and
/// `.js` folders that aren't packages, left out.
fn entries(folder: &Path) -> Vec<Entry> {
    let mut entries: Vec<Entry> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !file_name(path).starts_with('.'))
        .filter_map(|path| {
            let folder = path.is_dir() && path.extension().is_none_or(|ext| ext != "js");
            (folder || is_script(&path)).then(|| Entry {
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

/// Opens `url` in the browser.
pub fn open_url(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// Moves `path` to the Trash, where the Finder can put it back; whether it did.
fn trash(path: &Path) -> bool {
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url(path), None)
        .is_ok()
}

/// Shows `path` selected in its folder, in the Finder.
fn reveal(path: &Path) {
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url(path)]));
}

/// Asks for a folder, in the system's open panel.
pub fn choose_folder() -> Option<PathBuf> {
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
