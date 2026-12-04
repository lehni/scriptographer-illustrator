//! Pull-downs whose lists are the system's pop-up menus, so they open beyond the panel or palette
//! that shows them, as Illustrator's do.
//!
//! A click on the field asks for its menu while egui runs a frame (`show()`); the view pops it up
//! once the frame is done (`pop()`), as the menu waits for the user, and the field gives the
//! picked option on the next frame.

use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{NSPopUpButtonCell, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::theme::Tokens;

/// The menu a frame asked for.
#[derive(Clone)]
struct Request {
    id: egui::Id,
    options: Vec<String>,
    selected: Option<usize>,
    rect: egui::Rect,
}

fn requested() -> egui::Id {
    egui::Id::NULL.with("dropdown-requested")
}

/// The cell on the right with the chevron, as Illustrator's fields have.
const CHEVRON: f32 = 20.0;

/// A pull-down of `options`, `selected` showing, `width` wide; the option picked, once it is.
pub fn show(
    ui: &mut egui::Ui,
    id: egui::Id,
    options: &[String],
    selected: Option<usize>,
    width: f32,
) -> Option<usize> {
    let t = Tokens::get(ui.ctx());
    let height = ui.spacing().interact_size.y;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let painter = ui.painter();
    let fill = if resp.hovered() { t.hover } else { t.input };
    painter.rect(
        rect,
        2.0,
        fill,
        egui::Stroke::new(1.0, t.divider),
        egui::StrokeKind::Inside,
    );
    let chevron =
        egui::Rect::from_min_max(egui::pos2(rect.right() - CHEVRON, rect.top()), rect.max);
    painter.vline(
        chevron.left(),
        rect.y_range(),
        egui::Stroke::new(1.0, t.divider),
    );
    crate::widgets::paint_icon(
        ui,
        "chevron-down",
        egui::Rect::from_center_size(chevron.center(), egui::Vec2::splat(12.0)),
        t.icon,
    );
    let text = selected
        .and_then(|index| options.get(index))
        .cloned()
        .unwrap_or_default();
    painter.text(
        rect.left_center() + egui::vec2(6.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::TextStyle::Body.resolve(ui.style()),
        if ui.is_enabled() {
            t.text
        } else {
            t.icon_disabled
        },
    );
    let ctx = ui.ctx();
    if resp.clicked() {
        let request = Request {
            id,
            options: options.to_vec(),
            selected,
            rect,
        };
        ctx.data_mut(|data| data.insert_temp(requested(), request));
        ctx.request_repaint();
    }
    // What the menu gave it:
    let picked = id.with("picked");
    let index = ctx.data(|data| data.get_temp::<usize>(picked));
    if index.is_some() {
        ctx.data_mut(|data| data.remove::<usize>(picked));
    }
    index
}

/// Pops up the menu that `ctx`'s last frame in `view` asked for, over its field, and keeps what
/// the user picks for the field's next frame.
pub fn pop(ctx: &egui::Context, view: &NSView) {
    let request = ctx.data_mut(|data| {
        let request = data.get_temp::<Request>(requested());
        data.remove::<Request>(requested());
        request
    });
    let (Some(request), Some(mtm)) = (request, MainThreadMarker::new()) else {
        return;
    };
    let cell = NSPopUpButtonCell::initTextCell_pullsDown(
        NSPopUpButtonCell::alloc(mtm),
        &NSString::from_str(""),
        false,
    );
    for option in &request.options {
        // Through the menu, as `addItemWithTitle` drops titles that are there already:
        if let Some(menu) = cell.menu() {
            // SAFETY: an item without an action, which the cell picks from as it tracks.
            unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(option),
                    None,
                    &NSString::from_str(""),
                )
            };
        }
    }
    if let Some(index) = request.selected {
        cell.selectItemAtIndex(index as isize);
    }
    let rect = request.rect;
    let frame = NSRect::new(
        NSPoint::new(rect.left().into(), rect.top().into()),
        NSSize::new(rect.width().into(), rect.height().into()),
    );
    // Waits until the user picks or leaves the menu:
    cell.performClickWithFrame_inView(frame, view);
    let index = cell.indexOfSelectedItem();
    if index >= 0 && Some(index as usize) != request.selected {
        ctx.data_mut(|data| data.insert_temp(request.id.with("picked"), index as usize));
        ctx.request_repaint();
    }
}
