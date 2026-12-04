//! Tooltips as Illustrator shows them: in a small window of their own over everything, so they
//! reach beyond the panel that asks for them, at the bottom right of the cursor's image where it
//! rested as they showed, there until they go, without fading.
//!
//! A widget asks for its tooltip while egui runs a panel's frame (`request()`); the panel's view
//! shows what was asked for once the frame is done (`show()`).

use std::cell::RefCell;

use objc2::{MainThreadMarker, MainThreadOnly as _, rc::Retained};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSPanel, NSTextField, NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::theme::Tokens;

/// What a frame asked for: whose tooltip, its text, and where the pointer rested.
#[derive(Clone)]
struct Request {
    id: egui::Id,
    text: String,
    at: egui::Pos2,
}

/// The bottom right of the arrow cursor's shape, from its tip. The cursor's image leaves room
/// around it, so its size doesn't tell.
const ARROW: egui::Vec2 = egui::vec2(11.0, 17.0);

fn requested() -> egui::Id {
    egui::Id::NULL.with("tooltip-requested")
}

fn shown() -> egui::Id {
    egui::Id::NULL.with("tooltip-shown")
}

/// Asks for `text` as the tooltip of `resp`'s widget, once egui would show one.
pub fn request(resp: &egui::Response, text: &str) {
    if !egui::Tooltip::should_show_tooltip(resp, false) {
        return;
    }
    let ctx = &resp.ctx;
    // Where the pointer rested as it showed, while it stays:
    let at = ctx
        .data(|data| data.get_temp::<Request>(shown()))
        .filter(|shown| shown.id == resp.id)
        .map(|shown| shown.at)
        .or_else(|| ctx.pointer_latest_pos());
    if let Some(at) = at {
        let request = Request {
            id: resp.id,
            text: text.to_owned(),
            at,
        };
        ctx.data_mut(|data| data.insert_temp(requested(), request));
    }
}

thread_local! {
    static WINDOW: RefCell<Option<(Retained<NSPanel>, Retained<NSTextField>)>> =
        const { RefCell::new(None) };
}

/// Shows the tooltip that `ctx`'s last frame in `view` asked for, or hides the one it showed.
pub fn show(ctx: &egui::Context, view: &NSView) {
    let take = |id| {
        ctx.data_mut(|data| {
            let request = data.get_temp::<Request>(id);
            data.remove::<Request>(id);
            request
        })
    };
    let (request, previous) = (take(requested()), take(shown()));
    let Some(request) = request else {
        if previous.is_some() {
            hide();
        }
        return;
    };
    let Some(window) = view.window() else {
        return;
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let t = Tokens::get(ctx);
    WINDOW.with_borrow_mut(|tooltip| {
        let (panel, label) = tooltip.get_or_insert_with(|| new_window(mtm));
        label.setStringValue(&NSString::from_str(&request.text));
        label.setTextColor(Some(&color(t.tooltip_text)));
        panel.setBackgroundColor(Some(&color(t.tooltip)));
        label.sizeToFit();
        let size = label.frame().size;
        let padding = NSSize::new(6.0, 1.5);
        label.setFrameOrigin(NSPoint::new(padding.width, padding.height));
        // At the bottom right of the arrow cursor, as Illustrator's own tooltips are:
        let point = NSPoint::new(
            f64::from(request.at.x + ARROW.x),
            f64::from(request.at.y + ARROW.y),
        );
        let point = window.convertPointToScreen(view.convertPoint_toView(point, None));
        panel.setFrame_display(
            NSRect::new(
                NSPoint::new(point.x, point.y - size.height - 2.0 * padding.height),
                NSSize::new(
                    size.width + 2.0 * padding.width,
                    size.height + 2.0 * padding.height,
                ),
            ),
            true,
        );
        panel.orderFrontRegardless();
    });
    ctx.data_mut(|data| data.insert_temp(shown(), request));
}

/// Hides the tooltip, as the pointer leaves its panel.
pub fn hide() {
    WINDOW.with_borrow(|tooltip| {
        if let Some((panel, _)) = tooltip {
            panel.orderOut(None);
        }
    });
}

fn new_window(mtm: MainThreadMarker) -> (Retained<NSPanel>, Retained<NSTextField>) {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::ZERO,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setIgnoresMouseEvents(true);
    panel.setHasShadow(true);
    // Over the panels and their menus, as the system's tooltips are:
    panel.setLevel(101);
    // SAFETY: the panel is ours, and stays until Illustrator quits.
    unsafe { panel.setReleasedWhenClosed(false) };
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    if let Some(content) = panel.contentView() {
        content.addSubview(&label);
    }
    (panel, label)
}

fn color(color: egui::Color32) -> Retained<NSColor> {
    let [r, g, b, a] = color.to_normalized_gamma_f32();
    NSColor::colorWithSRGBRed_green_blue_alpha(r.into(), g.into(), b.into(), a.into())
}
