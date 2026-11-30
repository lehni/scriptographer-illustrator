//! The scripts' palettes (`new Palette`) as Illustrator panels, one per title, so Illustrator keeps
//! where the user put them. Their components lay out as VectorCraft's and Scriptographer's: labels
//! with a colon, right-aligned in a column as wide as the widest one, then fields as wide as their
//! `width`, or their `length` in H's. What the user changes goes to the script at once; closing the
//! panel closes the palette.

use std::cell::RefCell;
use std::rc::Rc;

use illustrator_sdk as sdk;
use scriptographer_runtime::PaletteEvent;
use serde_json::{Map, Value, json};

use crate::console::Console;
use crate::egui_view;
use crate::panel::Panel;
use crate::suites::Suites;
use crate::theme::Tokens;

/// The labels' and fields' text size, and the space between the label column and the fields.
const FONT: f32 = 12.0;
const GAP: f32 = 8.0;

#[derive(Default)]
pub struct Palettes {
    views: Vec<View>,
}

/// A palette's panel, which shows the palette of its title the script last opened.
struct View {
    title: String,
    panel: Panel,
    state: Rc<RefCell<State>>,
}

struct State {
    /// The palette's script and its id in the script's runtime; none once it's closed.
    id: Option<(u64, u64)>,
    /// The palette's panel, once made, which takes the size of its components, as the original
    /// Scriptographer's palettes did.
    panel: sdk::AIPanelRef,
    size: Option<egui::Vec2>,
    components: Vec<Value>,
    values: Map<String, Value>,
}

impl Palettes {
    /// Shows the palettes the script reported as new or changed, each `{id, title, components}`.
    pub fn show(
        &mut self,
        plugin: sdk::SPPluginRef,
        suites: &Suites,
        console: &Rc<RefCell<Console>>,
        changed: Vec<(u64, Value)>,
    ) {
        for (script, palette) in changed {
            let Some(id) = palette["id"].as_u64().map(|id| (script, id)) else {
                continue;
            };
            let title = palette["title"].as_str().unwrap_or("Palette").to_owned();
            let components = palette["components"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let values = components
                .iter()
                .filter_map(|c| Some((c["name"].as_str()?.to_owned(), c["value"].clone())))
                .collect();
            if let Some(view) = self.views.iter().find(|view| view.title == title) {
                let panel = view.state.borrow().panel;
                *view.state.borrow_mut() = State {
                    id: Some(id),
                    components,
                    values,
                    panel,
                    size: None,
                };
                set_menu(suites, &view.panel, &view.state.borrow().components);
                view.panel.show(suites);
                view.panel.repaint();
                continue;
            }
            let state = Rc::new(RefCell::new(State {
                id: Some(id),
                components,
                values,
                panel: std::ptr::null_mut(),
                size: None,
            }));
            let ui = palette_ui(*suites, console.clone(), state.clone());
            match Panel::create(
                plugin,
                suites,
                &format!("com.scriptographer.palette.{title}"),
                &title,
                ui,
            ) {
                Ok(panel) => {
                    panel.on_closed(suites, closed);
                    state.borrow_mut().panel = panel.raw();
                    set_menu(suites, &panel, &state.borrow().components);
                    self.views.push(View {
                        title,
                        panel,
                        state,
                    });
                }
                Err(error) => crate::log::line(&format!(
                    "The palette {title} failed: {}",
                    crate::suites::error_name(error)
                )),
            }
        }
    }

    /// The id of the palette whose panel the user closed, which is closed now.
    pub fn close(&mut self, panel: sdk::AIPanelRef) -> Option<(u64, u64)> {
        let view = self.views.iter().find(|view| view.panel.is(panel))?;
        view.state.borrow_mut().id.take()
    }

    /// The id of the palette whose panel's menu the user picked `item` in, and the name of its
    /// component.
    pub fn picked(&self, panel: sdk::AIPanelRef, item: u32) -> Option<((u64, u64), String)> {
        let view = self.views.iter().find(|view| view.panel.is(panel))?;
        let state = view.state.borrow();
        let component = state
            .components
            .get(usize::try_from(item).ok()?.checked_sub(1)?)?;
        Some((state.id?, component["name"].as_str()?.to_owned()))
    }

    /// Hides the palettes of the scripts that ended.
    pub fn forget(&mut self, suites: &Suites, ended: &[u64]) {
        for view in &self.views {
            let mut state = view.state.borrow_mut();
            if state.id.is_some_and(|(script, _)| ended.contains(&script)) {
                state.id = None;
                view.panel.hide(suites);
            }
        }
    }

    /// Illustrator requires panels to be destroyed when it shuts down.
    pub fn destroy(&mut self, suites: &Suites) {
        for view in self.views.drain(..) {
            view.panel.destroy(suites);
        }
    }
}

/// The panel's menu: the palette's menu entries and separators, each by its component's index + 1.
fn set_menu(suites: &Suites, panel: &Panel, components: &[Value]) {
    let items: Vec<(u32, Option<String>, bool)> = components
        .iter()
        .enumerate()
        .filter(|(_, c)| is_menu(c) && c["visible"].as_bool() != Some(false))
        .map(|(index, c)| {
            let text = (c["type"] != "menu-separator").then(|| {
                c["label"]
                    .as_str()
                    .map_or_else(|| text(&c["value"]), str::to_owned)
            });
            (
                index as u32 + 1,
                text,
                c["enabled"].as_bool().unwrap_or(true),
            )
        })
        .collect();
    panel.set_menu(suites, &items, picked);
}

/// Illustrator's notification that the user picked an entry of a palette's menu.
extern "C" fn picked(panel: sdk::AIPanelRef, item: u32) {
    let _ = std::panic::catch_unwind(|| crate::palette_picked(panel, item));
}

/// Illustrator's notification that the user closed a panel.
extern "C" fn closed(panel: sdk::AIPanelRef) {
    let _ = std::panic::catch_unwind(|| crate::palette_closed(panel));
}

/// A palette panel's UI: its components, and what the user did with them, sent to the script.
fn palette_ui(
    suites: Suites,
    console: Rc<RefCell<Console>>,
    state: Rc<RefCell<State>>,
) -> egui_view::Ui {
    Box::new(move |ui| {
        Tokens::read(&suites).apply(ui.ctx());
        let mut events = Vec::new();
        let id = {
            let mut state = state.borrow_mut();
            let State {
                id,
                components,
                values,
                panel,
                size,
            } = &mut *state;
            let layout = Layout::new(ui, components);
            let mut content = egui::Vec2::ZERO;
            egui::Frame::NONE.inner_margin(8).show(ui, |ui| {
                for c in components.iter() {
                    let Some(name) = c["name"].as_str() else {
                        continue;
                    };
                    match component(ui, &layout, c, values.get(name).unwrap_or(&Value::Null)) {
                        Some(Edit::Value(value, send)) => {
                            values.insert(name.to_owned(), value.clone());
                            if send {
                                events.push(PaletteEvent::Change(name.to_owned(), value));
                            }
                        }
                        Some(Edit::Click) => events.push(PaletteEvent::Click(name.to_owned())),
                        None => {}
                    }
                }
                content = ui.min_rect().size();
            });
            // The panel as large as its components and their margins:
            let fitting = content + egui::vec2(16.0, 16.0);
            if !panel.is_null() && *size != Some(fitting) {
                *size = Some(fitting);
                crate::panel::fit(&suites, *panel, fitting);
            }
            *id
        };
        let Some(id) = id.filter(|_| !events.is_empty()) else {
            return;
        };
        if let Ok(mut console) = console.try_borrow_mut() {
            for event in events {
                console.palette_event(id, event);
            }
        }
        crate::after_console();
    })
}

/// What the user did with a component: a new value, and whether it goes to the script now (a
/// text field's when it's done), or a click.
enum Edit {
    Value(Value, bool),
    Click,
}

/// How a palette's components lay out, as Scriptographer's.
struct Layout {
    /// The width of the label column.
    label: f32,
    /// The width of an H.
    h: f32,
}

impl Layout {
    fn new(ui: &egui::Ui, components: &[Value]) -> Self {
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(
                    text.to_owned(),
                    egui::FontId::proportional(FONT),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        };
        let label = components
            .iter()
            .filter(|c| c["visible"].as_bool() != Some(false))
            .filter_map(label)
            .map(|label| measure(&format!("{label}:")))
            .fold(0.0, f32::max);
        Self {
            label,
            h: measure("H"),
        }
    }

    /// The width of component `c`'s field.
    fn field_width(&self, c: &Value) -> f32 {
        if let Some(width) = c["width"].as_f64() {
            return width as f32;
        }
        let length = |default: u64| c["length"].as_u64().unwrap_or(default) as f32 * self.h + 8.0;
        match kind(c) {
            "number" => length(8),
            "slider" | "range" => length(12) + 5.0 * self.h + 8.0,
            "string" | "list" => length(16),
            _ => 0.0,
        }
    }
}

/// Component `c`'s label, when it has one: rulers, texts and menu entries have none.
fn label(c: &Value) -> Option<&str> {
    c["label"]
        .as_str()
        .filter(|l| !l.is_empty() && !matches!(kind(c), "ruler" | "text") && !is_menu(c))
}

fn is_menu(c: &Value) -> bool {
    matches!(kind(c), "menu-entry" | "menu-separator")
}

fn kind(c: &Value) -> &str {
    c["type"].as_str().unwrap_or("string")
}

/// Component `c` showing `value`, with its label: a row, a ruler or a line of text. Hidden
/// components take no room, disabled ones are greyed, and `toolTip` shows over the row.
fn component(ui: &mut egui::Ui, layout: &Layout, c: &Value, value: &Value) -> Option<Edit> {
    let name = c["name"].as_str().unwrap_or_default();
    if c["visible"].as_bool() == Some(false) || is_menu(c) {
        return None;
    }
    let enabled = c["enabled"].as_bool().unwrap_or(true);
    let tip = c["toolTip"].as_str().filter(|tip| !tip.is_empty());
    let width = if c["fullSize"].as_bool() == Some(true) {
        None
    } else {
        Some(layout.field_width(c))
    };
    let response = ui.add_enabled_ui(enabled, |ui| match kind(c) {
        "ruler" => {
            ui.separator();
            None
        }
        "text" => {
            ui.label(value.as_str().or(c["label"].as_str()).unwrap_or_default());
            None
        }
        "button" => row(ui, layout, label(c), |ui| {
            ui.button(text(value)).clicked().then_some(Edit::Click)
        }),
        kind => row(ui, layout, label(c), |ui| {
            let width = width.unwrap_or_else(|| ui.available_width());
            field(ui, width, name, kind, c, value)
        }),
    });
    if let Some(tip) = tip {
        response.response.on_hover_text(tip);
    }
    response.inner
}

/// A row: the component's label with a colon, right-aligned in the label column, then its field.
fn row(
    ui: &mut egui::Ui,
    layout: &Layout,
    label: Option<&str>,
    add: impl FnOnce(&mut egui::Ui) -> Option<Edit>,
) -> Option<Edit> {
    let dim = Tokens::get(ui.ctx()).text_dim;
    ui.horizontal(|ui| {
        if layout.label > 0.0 {
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(layout.label, 22.0), egui::Sense::hover());
            if let Some(label) = label {
                ui.painter().text(
                    rect.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    format!("{label}:"),
                    egui::FontId::proportional(FONT),
                    dim,
                );
            }
            ui.add_space(GAP - ui.spacing().item_spacing.x);
        }
        add(ui)
    })
    .inner
}

/// The field of a component of type `kind` showing `value`.
fn field(
    ui: &mut egui::Ui,
    width: f32,
    name: &str,
    kind: &str,
    c: &Value,
    value: &Value,
) -> Option<Edit> {
    let (min, max) = (
        c["min"].as_f64().or(c["range"][0].as_f64()),
        c["max"].as_f64().or(c["range"][1].as_f64()),
    );
    let send = |value: Value| Some(Edit::Value(value, true));
    match kind {
        "number" => {
            let (lo, hi) = (min.unwrap_or(f64::MIN), max.unwrap_or(f64::MAX));
            let mut v = value.as_f64().unwrap_or(0.0).clamp(lo, hi);
            let decimals = c["fractionDigits"].as_u64().unwrap_or(3) as usize;
            let step = c["increment"].as_f64().unwrap_or(1.0);
            let suffix = suffix(c["units"].as_str().unwrap_or_default());
            let steppers = c["steppers"].as_bool() == Some(true);
            let stepper = if steppers {
                2.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.x)
            } else {
                0.0
            };
            let drag = egui::DragValue::new(&mut v)
                .range(lo..=hi)
                .max_decimals(decimals)
                .speed(step)
                .suffix(suffix);
            let mut changed = ui
                .add_sized([width - stepper, ui.spacing().interact_size.y], drag)
                .changed();
            if steppers {
                if ui.small_button("−").clicked() {
                    v = (v - step).clamp(lo, hi);
                    changed = true;
                }
                if ui.small_button("+").clicked() {
                    v = (v + step).clamp(lo, hi);
                    changed = true;
                }
            }
            changed.then(|| json!(v)).and_then(send)
        }
        "slider" | "range" => {
            let (lo, hi) = (
                min.unwrap_or(0.0),
                max.unwrap_or(1.0).max(min.unwrap_or(0.0)),
            );
            let mut v = value.as_f64().unwrap_or(0.0);
            ui.spacing_mut().slider_width =
                (width - 5.0 * ui.text_style_height(&egui::TextStyle::Body)).max(40.0);
            let decimals = c["fractionDigits"].as_u64().unwrap_or(2) as usize;
            ui.add(egui::Slider::new(&mut v, lo..=hi).max_decimals(decimals))
                .changed()
                .then(|| json!(v))
                .and_then(send)
        }
        "boolean" | "checkbox" => {
            let mut on = value.as_bool().unwrap_or(false);
            ui.checkbox(&mut on, "")
                .changed()
                .then(|| json!(on))
                .and_then(send)
        }
        "list" => {
            let options = c["options"].as_array().cloned().unwrap_or_default();
            let mut picked = None;
            egui::ComboBox::from_id_salt(("palette-list", name))
                .selected_text(text(value))
                .width(width)
                .show_ui(ui, |ui| {
                    for option in &options {
                        if ui.selectable_label(option == value, text(option)).clicked() {
                            picked = Some(option.clone());
                        }
                    }
                });
            picked.and_then(send)
        }
        "color" => {
            let mut rgb = parse_hex(value.as_str().unwrap_or("#000000"));
            ui.color_edit_button_srgb(&mut rgb)
                .changed()
                .then(|| json!(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])))
                .and_then(send)
        }
        "string" => {
            let mut text = text(value);
            let multiline = c["multiline"].as_bool() == Some(true);
            let edit = if multiline {
                egui::TextEdit::multiline(&mut text)
                    .desired_rows(c["rows"].as_u64().unwrap_or(4) as usize)
            } else {
                egui::TextEdit::singleline(&mut text)
            };
            let response = ui.add(edit.desired_width(width));
            // The value changes as it's typed, and goes to the script once the field is done:
            if response.changed() {
                Some(Edit::Value(json!(text), false))
            } else if response.lost_focus() {
                send(json!(text))
            } else {
                None
            }
        }
        // Fonts: not yet.
        _ => None,
    }
}

/// The suffix of Scriptographer's `units` of a number.
fn suffix(units: &str) -> &'static str {
    match units {
        "point" => " pt",
        "pica" => " pc",
        "inch" => " in",
        "millimeter" => " mm",
        "centimeter" => " cm",
        "percent" => "%",
        "degree" => "°",
        _ => "",
    }
}

/// A value as text: strings as they are, everything else as JSON.
fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

/// `#rrggbb` as bytes; black when it isn't one.
fn parse_hex(hex: &str) -> [u8; 3] {
    let channel = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .unwrap_or(0)
    };
    if hex.len() == 7 && hex.starts_with('#') {
        [channel(1), channel(3), channel(5)]
    } else {
        [0, 0, 0]
    }
}
