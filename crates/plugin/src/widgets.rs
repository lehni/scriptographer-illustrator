//! The panels' widgets, as VectorCraft draws them: icons, icon buttons and the bottom bar.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use egui::{
    Color32, CornerRadius, ImageSource, Rect, Response, Sense, Ui, Vec2, load::Bytes, vec2,
};

use crate::theme::Tokens;

/// The bottom bars' buttons, side by side, with icons about as high as the text, as Illustrator's
/// panels have.
pub const BUTTON: Vec2 = vec2(26.0, 20.0);
const ICON: f32 = 11.0;
/// The room under the bar for Illustrator's resize handle at the panel's bottom edge.
const BELOW: f32 = 2.0;
/// The room the bar leaves on the right for the panel's resize grip.
const GRIP: f32 = 16.0;
/// The space between the bottom bar's groups of buttons.
pub const GAP: f32 = 6.0;
/// How far a panel's frame lies inside it, at the sides and at the top.
const INSET: egui::Vec2 = vec2(5.0, 6.0);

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

/// A button of `size` with icon `icon`, called `tip`, which it shows on hover; greyed and
/// unclickable unless `enabled`.
pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str, enabled: bool, size: Vec2) -> Response {
    let t = Tokens::get(ui.ctx());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if enabled && resp.hovered() {
        ui.painter().rect(
            rect,
            CornerRadius::ZERO,
            t.hover,
            egui::Stroke::new(1.0, t.edge),
            egui::StrokeKind::Inside,
        );
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(ICON.min(size.min_elem())));
    paint_icon(
        ui,
        icon,
        icon_rect,
        if enabled { t.icon } else { t.icon_disabled },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    tooltip(resp, tip)
}

/// Shows `tip` while `resp`'s widget is hovered, as Illustrator's tooltips.
pub fn tooltip(resp: Response, tip: &str) -> Response {
    crate::tooltip::request(&resp, tip);
    resp
}

/// A panel's bottom bar: the buttons `add` adds, under the panel's frame, the bar no higher than
/// they are, clear of Illustrator's resize grip in the panel's corner.
pub fn bottom_bar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let (bar, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), BUTTON.y + BELOW), Sense::hover());
    let buttons = Rect::from_min_size(
        bar.min + vec2(INSET.x, 0.0),
        vec2(bar.width() - INSET.x - GRIP, BUTTON.y),
    );
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(buttons)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 0.0;
    add(&mut row);
}

/// A panel's frame, as Illustrator's panels have around their lists: inset from the panel's sides
/// and top, with a thin border, and `add`'s content inside it, filling it.
pub fn frame<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = Tokens::get(ui.ctx());
    let space = ui.available_rect_before_wrap();
    let frame = Rect::from_min_max(space.min + INSET, space.max - vec2(INSET.x, 0.0));
    ui.painter().rect_stroke(
        frame,
        0.0,
        egui::Stroke::new(1.0, t.divider),
        egui::StrokeKind::Inside,
    );
    let inside = frame.shrink(1.0);
    let builder = egui::UiBuilder::new()
        .max_rect(inside)
        .layout(egui::Layout::top_down(egui::Align::Min));
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(inside);
        ui.set_min_size(inside.size());
        add(ui)
    })
    .inner
}
