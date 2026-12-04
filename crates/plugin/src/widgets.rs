//! The panels' widgets, as VectorCraft draws them: icons, icon buttons and the bottom bar.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use egui::{Color32, CornerRadius, ImageSource, Rect, Response, Sense, Ui, Vec2, load::Bytes, vec2};

use crate::theme::Tokens;

/// The bottom bars' buttons, 3 points under the line above them and 4 above the panel's edge.
pub const BUTTON: f32 = 24.0;
const ABOVE: f32 = 3.5;
const BELOW: f32 = 1.0;
/// The room the bar leaves on the right for the panel's resize grip.
const GRIP: f32 = 14.0;
/// The space between the bottom bar's groups of buttons.
pub const GAP: f32 = 8.0;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../resources/icons/", $name, ".svg")))),*]
    };
}

static ICONS: &[(&str, &[u8])] = icons![
    "play",
    "square",
    "file-pen",
    "folder-open",
    "terminal",
    "refresh-cw",
    "chevron-down",
    "chevron-right",
    "file-code",
    "file-plus",
    "folder-plus",
    "dc-scriptographer-tool",
    "dc-scriptographer-tool-active",
    "eye",
    "eye-off",
    "chevron-up",
    "trash-2",
];

/// The icons, drawn white to be tinted, their strokes thinner than Lucide's 2 units, as egui's SVG
/// loader takes them: under URIs of their names, which egui caches them by.
fn icon(name: &str) -> ImageSource<'static> {
    static ICON_SET: OnceLock<HashMap<&str, Arc<[u8]>>> = OnceLock::new();
    let icons = ICON_SET.get_or_init(|| {
        ICONS
            .iter()
            .map(|(name, svg)| {
                let svg = String::from_utf8_lossy(svg)
                    .replace("currentColor", "white")
                    .replace("stroke-width=\"2\"", "stroke-width=\"1.6\"");
                (*name, Arc::from(svg.into_bytes()))
            })
            .collect()
    });
    // An icon that isn't there shows as a script's:
    let bytes = icons
        .get(name)
        .or_else(|| icons.get("file-code"))
        .cloned()
        .unwrap_or_default();
    ImageSource::Bytes {
        uri: format!("bytes://icon/{name}.svg").into(),
        bytes: Bytes::Shared(bytes),
    }
}

/// Paints icon `name` into `rect`, tinted with `tint`.
pub fn paint_icon(ui: &Ui, name: &str, rect: Rect, tint: Color32) {
    egui::Image::new(icon(name))
        .tint(tint)
        .fit_to_exact_size(rect.size())
        .paint_at(ui, rect);
}

/// A square button of `size` with icon `icon`, called `tip`, which it shows on hover; greyed and
/// unclickable unless `enabled`.
pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str, enabled: bool, size: f32) -> Response {
    let t = Tokens::get(ui.ctx());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    if enabled && resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), t.hover);
    }
    let pad = (size * 0.2).round();
    paint_icon(
        ui,
        icon,
        rect.shrink(pad),
        if enabled { t.icon } else { t.text_disabled },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    resp.on_hover_text(tip)
}

/// A panel's bottom bar: a line on top, and under it the buttons `add` adds, the bar no higher
/// than they are, clear of Illustrator's resize grip in the panel's corner.
pub fn bottom_bar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let t = Tokens::get(ui.ctx());
    let (bar, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), ABOVE + BUTTON + BELOW),
        Sense::hover(),
    );
    ui.painter().line_segment(
        [bar.left_top(), bar.right_top()],
        egui::Stroke::new(1.0, t.divider),
    );
    let buttons = Rect::from_min_size(bar.min + vec2(0.0, ABOVE), vec2(bar.width() - GRIP, BUTTON));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(buttons)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    add(&mut row);
}
