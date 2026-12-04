//! Pull-downs and context menus as the system's pop-up menus, so they open beyond the panel or
//! palette that shows them, as Illustrator's do.
//!
//! A click asks for the menu while egui runs a frame (`show()`, `context()`); the view pops it up
//! once the frame is done (`pop()`), as the menu waits for the user, and what was picked is there
//! on the next frame (`picked()`).

use objc2::{MainThreadMarker, MainThreadOnly as _};
use objc2_app_kit::{NSMenuItem, NSPopUpButtonCell, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::theme::Tokens;

/// The menu a frame asked for: its items and whether each is enabled, separators as `None`, the
/// one ticked, and where: over a field, or under the pointer.
#[derive(Clone)]
struct Request {
    id: egui::Id,
    items: Vec<Option<(String, bool)>>,
    selected: Option<usize>,
    rect: egui::Rect,
    is_context: bool,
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
        let items = options
            .iter()
            .map(|option| Some((option.clone(), true)))
            .collect();
        request(
            ctx,
            Request {
                id,
                items,
                selected,
                rect,
                is_context: false,
            },
        );
    }
    picked(ctx, id).filter(|&index| Some(index) != selected)
}

/// Asks for the context menu `id` of `items` and whether each is enabled, separators as `None`,
/// under the pointer.
pub fn context(ctx: &egui::Context, id: egui::Id, items: Vec<Option<(String, bool)>>) {
    if let Some(at) = ctx.pointer_latest_pos() {
        let rect = egui::Rect::from_min_size(at, egui::Vec2::splat(1.0));
        let request = Request {
            id,
            items,
            selected: None,
            rect,
            is_context: true,
        };
        self::request(ctx, request);
    }
}

/// The item of menu `id` that the user picked, once.
pub fn picked(ctx: &egui::Context, id: egui::Id) -> Option<usize> {
    let picked = id.with("picked");
    ctx.data_mut(|data| {
        let index = data.get_temp::<usize>(picked);
        data.remove::<usize>(picked);
        index
    })
}

fn request(ctx: &egui::Context, request: Request) {
    ctx.data_mut(|data| data.insert_temp(requested(), request));
    ctx.request_repaint();
}

/// Pops up the menu that `ctx`'s last frame in `view` asked for, and keeps what the user picks
/// for the next frame.
pub fn pop(ctx: &egui::Context, view: &NSView) {
    let request = ctx.data_mut(|data| {
        let request = data.get_temp::<Request>(requested());
        data.remove::<Request>(requested());
        request
    });
    let (Some(request), Some(mtm)) = (request, MainThreadMarker::new()) else {
        return;
    };
    // A context menu pulls down from the pointer:
    let cell = NSPopUpButtonCell::initTextCell_pullsDown(
        NSPopUpButtonCell::alloc(mtm),
        &NSString::from_str(""),
        request.is_context,
    );
    let Some(menu) = cell.menu() else {
        return;
    };
    let offset = usize::from(request.is_context);
    // Its title first, when it pulls down, which the menu leaves out:
    let title = request.is_context.then(|| Some((String::new(), true)));
    menu.setAutoenablesItems(false);
    for item in title.iter().chain(&request.items) {
        match item {
            None => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Some((title, enabled)) => {
                // Through the menu, as `addItemWithTitle` drops titles that are there already.
                // SAFETY: an item without an action, which the cell picks from as it tracks.
                let item = unsafe {
                    menu.addItemWithTitle_action_keyEquivalent(
                        &NSString::from_str(title),
                        None,
                        &NSString::from_str(""),
                    )
                };
                item.setEnabled(*enabled);
            }
        }
    }
    if let Some(index) = request.selected {
        cell.selectItemAtIndex((index + offset) as isize);
    }
    let rect = request.rect;
    let frame = NSRect::new(
        NSPoint::new(rect.left().into(), rect.top().into()),
        NSSize::new(rect.width().into(), rect.height().into()),
    );
    // Waits until the user picks or leaves the menu:
    cell.performClickWithFrame_inView(frame, view);
    let index = cell.indexOfSelectedItem();
    if index >= offset as isize {
        let index = index as usize - offset;
        ctx.data_mut(|data| data.insert_temp(request.id.with("picked"), index));
        ctx.request_repaint();
    }
}
