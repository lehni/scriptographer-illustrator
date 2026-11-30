//! Scriptographer's tool in Illustrator's toolbox, which runs what the console last ran with mouse
//! handlers (`onMouseDown`, `onMouseDrag`, `onMouseUp`).

use illustrator_sdk as sdk;
use objc2::{AllocAnyThread, rc::Retained};
use objc2_app_kit::{NSCursor, NSImage};
use objc2_foundation::{NSData, NSPoint, NSSize};
use scriptographer_runtime::Modifiers;

use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

/// The icons' resource IDs, which `Resources/txt/IDToFile.txt` names the files of: for light and
/// for dark UIs.
const ICON: u32 = 16000;
const DARK_ICON: u32 = 16001;

/// Adds the tool, during startup.
pub fn add(plugin: sdk::SPPluginRef, suites: &Suites) -> Result<sdk::AIToolHandle, sdk::ASErr> {
    let tool_suite = suites.tool;
    let title = UnicodeString::new(suites.unicode_string, "Scriptographer");
    // The strings stay alive until the tool is added, and Illustrator copies them.
    let data = sdk::AIAddToolData {
        title: sdk::ai_UnicodeString {
            fImpl: title.raw().fImpl,
        },
        tooltip: sdk::ai_UnicodeString {
            fImpl: title.raw().fImpl,
        },
        normalIconResID: ICON,
        darkIconResID: DARK_ICON,
        sameGroupAs: sdk::kNoTool as sdk::AIToolType,
        sameToolsetAs: sdk::kNoTool as sdk::AIToolType,
        iconType: sdk::ai_IconType_kSVG,
    };
    let mut tool = std::ptr::null_mut();
    check(call!(tool_suite.AddTool(
        plugin,
        c"Scriptographer Tool".as_ptr(),
        &data,
        // Its cursor is its own (`set_cursor()`):
        sdk::AIToolOptions_kToolWantsToTrackCursorOption as _,
        &mut tool
    )))?;
    Ok(tool)
}

/// Shows the tool's cursor, the original Scriptographer's pencil, as Illustrator asks the tool
/// for its cursor (`kSelectorAITrackToolCursor`).
pub fn set_cursor() {
    thread_local! {
        static CURSOR: Option<Retained<NSCursor>> = cursor();
    }
    CURSOR.with(|cursor| {
        if let Some(cursor) = cursor {
            cursor.set();
        }
    });
}

/// The pencil, its hotspot the lead's tip.
fn cursor() -> Option<Retained<NSCursor>> {
    let data = NSData::with_bytes(include_bytes!("../../../resources/cursor.svg"));
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(16.0, 16.0));
    Some(NSCursor::initWithImage_hotSpot(
        NSCursor::alloc(),
        &image,
        NSPoint::new(0.5, 14.5),
    ))
}

/// Where a tool message's cursor is, in Paper.js's coordinates (y down).
pub fn point(message: &sdk::AIToolMessage) -> (f64, f64) {
    (message.cursor.h, -message.cursor.v)
}

/// The keys held during a tool message.
pub fn modifiers(message: &sdk::AIToolMessage) -> Modifiers {
    if message.event.is_null() {
        return Modifiers::default();
    }
    // SAFETY: Illustrator's event for the message, valid while it's handled.
    let held = u32::from(unsafe { (*message.event).modifiers });
    let has = |mask: sdk::AIEventModifersValue| held & mask != 0;
    Modifiers {
        shift: has(sdk::AIEventModifersValue_aiEventModifiers_shiftKey),
        control: has(sdk::AIEventModifersValue_aiEventModifiers_controlKey),
        alt: has(sdk::AIEventModifersValue_aiEventModifiers_optionKey),
        meta: has(sdk::AIEventModifersValue_aiEventModifiers_cmdKey),
    }
}
