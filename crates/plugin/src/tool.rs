//! Scriptographer's tool in Illustrator's toolbox, which runs what the console last ran with mouse
//! handlers (`onMouseDown`, `onMouseDrag`, `onMouseUp`).

use illustrator_sdk as sdk;
use scriptographer_runtime::Modifiers;

use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

/// The icon's resource ID, which `Resources/txt/IDToFile.txt` names the file of.
const ICON: u32 = 16000;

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
        darkIconResID: ICON,
        sameGroupAs: sdk::kNoTool as sdk::AIToolType,
        sameToolsetAs: sdk::kNoTool as sdk::AIToolType,
        iconType: sdk::ai_IconType_kSVG,
    };
    let mut tool = std::ptr::null_mut();
    check(call!(tool_suite.AddTool(
        plugin,
        c"Scriptographer Tool".as_ptr(),
        &data,
        0,
        &mut tool
    )))?;
    Ok(tool)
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
