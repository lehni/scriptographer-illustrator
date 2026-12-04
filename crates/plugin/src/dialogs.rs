//! The Scriptographer panel's dialogs, from its menu, as VectorCraft's: Script Folders, which
//! lists the folders in the panel's order, each with whether it shows, its name, its folder
//! (Choose… picks another), and buttons to move it up or down or remove it, the Examples only to
//! show or hide and move; and About Scriptographer, with the Paper.js logo, the version scripts
//! run with, who made it, and links. Each is a small window of its own.

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use egui::{Align2, Sense, Ui, vec2};

use crate::folders::{self, ScriptFolder};
use crate::palette_window::PaletteWindow;
use crate::scripts;
use crate::suites::Suites;
use crate::theme::Tokens;
use crate::widgets;

/// The Paper.js logo.
const LOGO: &[u8] = include_bytes!("../../../resources/paper-js.png");

/// Width of a folder's name field, and of its path.
const NAME_W: f32 = 140.0;
/// What "Choose…" takes, as `widgets::dialog_button()` sizes it.
const CHOOSE_W: f32 = 92.0;
const ICON_W: f32 = 22.0;

struct Dialogs {
    suites: Suites,
    /// The panel's folders, which Script Folders changes when it's confirmed.
    folders: Rc<RefCell<Vec<ScriptFolder>>>,
    /// The folders as Script Folders shows them, until it's confirmed.
    draft: Rc<RefCell<Vec<ScriptFolder>>>,
    about: Option<PaletteWindow>,
    manage: Option<PaletteWindow>,
}

thread_local! {
    static DIALOGS: RefCell<Option<Dialogs>> = const { RefCell::new(None) };
}

/// Sets up the dialogs, for the panel's `folders`.
pub fn set_up(suites: Suites, folders: Rc<RefCell<Vec<ScriptFolder>>>) {
    DIALOGS.with_borrow_mut(|dialogs| {
        *dialogs = Some(Dialogs {
            suites,
            folders,
            draft: Rc::default(),
            about: None,
            manage: None,
        })
    });
}

/// Closes the dialogs, as the plug-in shuts down.
pub fn tear_down() {
    DIALOGS.with_borrow_mut(|dialogs| *dialogs = None);
}

/// Shows Script Folders, with the folders as they are.
pub fn show_folders() {
    DIALOGS.with_borrow_mut(|dialogs| {
        let Some(dialogs) = dialogs else {
            return;
        };
        *dialogs.draft.borrow_mut() = dialogs.folders.borrow().clone();
        if dialogs.manage.is_none() {
            let (suites, folders, draft) = (
                dialogs.suites,
                dialogs.folders.clone(),
                dialogs.draft.clone(),
            );
            let ui = Box::new(move |ui: &mut Ui| {
                Tokens::read(&suites).apply(ui.ctx());
                manage(ui, &suites, &folders, &draft);
            });
            dialogs.manage = PaletteWindow::new("Script Folders", ui, closed);
        }
        let Some(window) = &dialogs.manage else {
            return;
        };
        let rows = dialogs.draft.borrow().len() as f64;
        window.fit(
            560.0,
            105.0 + rows * 29.0,
            Tokens::read(&dialogs.suites).dark,
        );
        window.show();
    });
}

/// Shows About Scriptographer.
pub fn show_about() {
    DIALOGS.with_borrow_mut(|dialogs| {
        let Some(dialogs) = dialogs else {
            return;
        };
        let suites = dialogs.suites;
        if dialogs.about.is_none() {
            let ui = Box::new(move |ui: &mut Ui| {
                Tokens::read(&suites).apply(ui.ctx());
                about(ui);
            });
            dialogs.about = PaletteWindow::new("About Scriptographer", ui, closed);
        }
        let Some(window) = &dialogs.about else {
            return;
        };
        window.fit(440.0, 190.0, Tokens::read(&suites).dark);
        window.show();
    });
}

/// The dialogs' windows stay, hidden, until they show again.
fn closed(_window: *const c_void) {}

/// Which dialog.
#[derive(Clone, Copy)]
enum Kind {
    Folders,
    About,
}

/// Hides dialog `kind`, from its own buttons.
fn hide(kind: Kind) {
    DIALOGS.with_borrow(|dialogs| {
        let window = dialogs.as_ref().and_then(|dialogs| match kind {
            Kind::Folders => dialogs.manage.as_ref(),
            Kind::About => dialogs.about.as_ref(),
        });
        if let Some(window) = window {
            window.hide();
        }
    });
}

fn manage(
    ui: &mut Ui,
    suites: &Suites,
    folders: &Rc<RefCell<Vec<ScriptFolder>>>,
    draft: &Rc<RefCell<Vec<ScriptFolder>>>,
) {
    let t = Tokens::get(ui.ctx());
    egui::Frame::NONE.inner_margin(16.0).show(ui, |ui| {
        let mut list = draft.borrow_mut();
        let count = list.len();
        // What a row's buttons ask for, done after the list is drawn.
        let mut action = None;
        for (i, folder) in list.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let icon = if folder.visible { "eye" } else { "eye-off" };
                if widgets::icon_button(ui, icon, "Show in Panel", true, egui::Vec2::splat(ICON_W))
                    .clicked()
                {
                    folder.visible = !folder.visible;
                }
                // The Examples' name can't change, but lines up with the others:
                if folder.is_examples {
                    ui.add_sized(
                        vec2(NAME_W, 21.0),
                        egui::TextEdit::singleline(&mut folder.name.as_str()),
                    );
                } else {
                    ui.add_sized(
                        vec2(NAME_W, 21.0),
                        egui::TextEdit::singleline(&mut folder.name),
                    );
                }
                // The path takes the room the rest leaves:
                let spacing = ui.spacing().item_spacing.x;
                let path_w = ui.available_width() - CHOOSE_W - 3.0 * ICON_W - 4.0 * spacing;
                // A long path shows its end, where its folder's name is; all of it on hover.
                let path = folder.path.to_string_lossy().into_owned();
                // In the dialog's one size, as Illustrator's dialogs have:
                let font = egui::TextStyle::Body.resolve(ui.style());
                let mut shown = path.clone();
                while shown.chars().count() > 1
                    && ui
                        .painter()
                        .layout_no_wrap(shown.clone(), font.clone(), t.text_dim)
                        .size()
                        .x
                        > path_w
                {
                    shown = format!("…{}", shown.chars().skip(2).collect::<String>());
                }
                let (rect, resp) = ui.allocate_exact_size(vec2(path_w, 22.0), Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    shown,
                    font,
                    t.text_dim,
                );
                resp.on_hover_text(path);
                // The Examples' can't change; shown, so the rows line up.
                if ui
                    .add_enabled_ui(!folder.is_examples, |ui| {
                        widgets::dialog_button(ui, "Choose…", false)
                    })
                    .inner
                    .clicked()
                {
                    action = Some(Row::Choose(i));
                }
                if widgets::icon_button(
                    ui,
                    "chevron-up",
                    "Move Up",
                    i > 0,
                    egui::Vec2::splat(ICON_W),
                )
                .clicked()
                {
                    action = Some(Row::Swap(i - 1));
                }
                if widgets::icon_button(
                    ui,
                    "chevron-down",
                    "Move Down",
                    i + 1 < count,
                    egui::Vec2::splat(ICON_W),
                )
                .clicked()
                {
                    action = Some(Row::Swap(i));
                }
                if widgets::icon_button(
                    ui,
                    "trash-2",
                    "Remove",
                    !folder.is_examples,
                    egui::Vec2::splat(ICON_W),
                )
                .clicked()
                {
                    action = Some(Row::Remove(i));
                }
            });
        }
        ui.add_space(6.0);
        if widgets::dialog_button(ui, "Add Folder…", false).clicked() {
            action = Some(Row::Add);
        }
        match action {
            Some(Row::Swap(i)) => list.swap(i, i + 1),
            Some(Row::Remove(i)) => {
                list.remove(i);
            }
            Some(Row::Choose(i)) => {
                if let Some(path) = scripts::choose_folder() {
                    list[i].path = path;
                }
            }
            Some(Row::Add) => {
                if let Some(path) = scripts::choose_folder() {
                    list.push(ScriptFolder {
                        name: scripts::file_name(&path),
                        path,
                        visible: true,
                        is_examples: false,
                    });
                }
            }
            None => {}
        }
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::dialog_button(ui, "OK", true).clicked() {
                *folders.borrow_mut() = list.clone();
                folders::save(suites, &list);
                hide(Kind::Folders);
            }
            if widgets::dialog_button(ui, "Cancel", false).clicked() {
                hide(Kind::Folders);
            }
        });
    });
}

/// What a row's buttons do.
enum Row {
    Choose(usize),
    /// Swap the rows at this index and the next.
    Swap(usize),
    Remove(usize),
    Add,
}

fn about(ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    egui::Frame::NONE.inner_margin(16.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            // The logo is drawn on white.
            egui::Frame::NONE
                .fill(egui::Color32::WHITE)
                .corner_radius(8)
                .inner_margin(6)
                .show(ui, |ui| {
                    if let Some(logo) = logo(ui.ctx()) {
                        ui.add(egui::Image::new(&logo).fit_to_exact_size(vec2(96.0, 96.0)));
                    }
                });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Scriptographer")
                        .size(22.0)
                        .color(t.text_strong),
                );
                ui.label(format!(
                    "Scripting with Paper.js {}",
                    scriptographer_runtime::paper_version()
                ));
                ui.add_space(8.0);
                ui.label("Paper.js by Jürg Lehni and Jonathan Puckey");
                ui.add_space(8.0);
                for url in ["https://paperjs.org", "https://scriptographer.org"] {
                    if ui.link(url.trim_start_matches("https://")).clicked() {
                        scripts::open_url(url);
                    }
                }
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
            if widgets::dialog_button(ui, "Close", true).clicked() {
                hide(Kind::About);
            }
        });
    });
}

/// The Paper.js logo as a texture, decoded once.
fn logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    // The window's only texture of its own, kept by its type:
    let id = egui::Id::NULL;
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(LOGO));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let size = [info.width as usize, info.height as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels[..info.buffer_size()]);
    let texture = ctx.load_texture("paper-js-logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}
