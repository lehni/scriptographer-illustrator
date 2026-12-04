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
/// Lucide's icons leave a twelfth of their box free around them: this draws them about as large as
/// Illustrator's.
const ICON: f32 = 14.0;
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

/// A number field with stacked arrows in a cell at its start, as Illustrator's: `drag` shows the
/// number after them. Whether it changed, and whether an arrow stepped it up or down.
pub fn stepper_field(ui: &mut Ui, width: f32, drag: egui::DragValue<'_>) -> (bool, Option<bool>) {
    const ARROWS: f32 = 18.0;
    let t = Tokens::get(ui.ctx());
    let height = ui.spacing().interact_size.y;
    let (rect, field) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().rect(
        rect,
        2.0,
        t.input,
        egui::Stroke::new(1.0, t.divider),
        egui::StrokeKind::Inside,
    );
    let arrows = Rect::from_min_size(rect.min, vec2(ARROWS, height));
    ui.painter().vline(
        arrows.right(),
        rect.y_range(),
        egui::Stroke::new(1.0, t.divider),
    );
    let mut stepped = None;
    for (up, half, icon) in [
        (
            true,
            Rect::from_min_max(arrows.min, arrows.right_center()),
            "chevron-up",
        ),
        (
            false,
            Rect::from_min_max(arrows.left_center(), arrows.max),
            "chevron-down",
        ),
    ] {
        let resp = ui.interact(half, field.id.with(("stepper", up)), Sense::click());
        let tint = if resp.hovered() { t.text } else { t.icon };
        paint_icon(
            ui,
            icon,
            Rect::from_center_size(half.center(), Vec2::splat(9.0)),
            tint,
        );
        if resp.clicked() {
            stepped = Some(up);
        }
    }
    // The number, without a frame of its own:
    let number = Rect::from_min_max(
        rect.min + vec2(ARROWS + 1.0, 1.0),
        rect.max - vec2(1.0, 1.0),
    );
    let changed = ui
        .scope_builder(egui::UiBuilder::new().max_rect(number), |ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            for widget in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                widget.weak_bg_fill = Color32::TRANSPARENT;
                widget.bg_stroke = egui::Stroke::NONE;
            }
            ui.add_sized(number.size(), drag).changed()
        })
        .inner;
    (changed, stepped)
}

/// A check box as Illustrator's: a 12 point square with small corners, filled with its tick cut out
/// when it's on, its outline when it's off. Clicking it toggles `on`.
pub fn checkbox(ui: &mut Ui, on: &mut bool) -> Response {
    const SIZE: f32 = 12.0;
    let t = Tokens::get(ui.ctx());
    let height = ui.spacing().interact_size.y;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(SIZE, height), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let color = if ui.is_enabled() {
        t.check
    } else {
        t.icon_disabled
    };
    let square = Rect::from_center_size(rect.center(), Vec2::splat(SIZE));
    let painter = ui.painter();
    if *on {
        painter.rect_filled(square, 2.0, color);
        let tick = [
            square.lerp_inside(vec2(0.25, 0.52)),
            square.lerp_inside(vec2(0.43, 0.7)),
            square.lerp_inside(vec2(0.76, 0.3)),
        ];
        painter.add(egui::Shape::line(
            tick.to_vec(),
            egui::Stroke::new(1.6, t.panel),
        ));
    } else {
        painter.rect_stroke(
            square,
            2.0,
            egui::Stroke::new(1.0, color),
            egui::StrokeKind::Inside,
        );
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, ""));
    resp
}

/// A button as Illustrator's dialogs have: rounded ends and an outline in the text's colour, without
/// a fill, the outline twice as thick when it's the dialog's `default` one.
pub fn dialog_button(ui: &mut Ui, text: &str, default: bool) -> Response {
    const HEIGHT: f32 = 26.0;
    const PADDING: f32 = 18.0;
    let t = Tokens::get(ui.ctx());
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, t.text);
    let width = (galley.size().x + 2.0 * PADDING).max(70.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
    let enabled = ui.is_enabled();
    let color = if enabled { t.text } else { t.icon_disabled };
    if enabled && resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, HEIGHT / 2.0, t.tool_active);
    } else if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, HEIGHT / 2.0, t.hover);
    }
    let stroke = egui::Stroke::new(if default { 2.0 } else { 1.0 }, color);
    ui.painter()
        .rect_stroke(rect, HEIGHT / 2.0, stroke, egui::StrokeKind::Inside);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    resp
}
