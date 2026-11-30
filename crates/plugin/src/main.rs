//! Scriptographer for Illustrator: the plug-in's entry point.

#![no_main]

mod log;
mod suites;

use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
};

use illustrator_sdk as sdk;
use suites::{Suites, call};

/// The plug-in between Startup and Shutdown. Illustrator calls the plug-in on its main thread only.
struct Plugin {
    suites: Suites,
    /// Keeps the plug-in loaded, so its state lives between messages.
    access: sdk::SPAccessRef,
}

thread_local! {
    static PLUGIN: RefCell<Option<Plugin>> = const { RefCell::new(None) };
}

/// Illustrator calls this with every message to the plug-in: a caller and a selector naming the
/// message, and the message's data, which starts with `SPMessageData`.
///
/// # Safety
///
/// Illustrator passes valid, NUL-terminated caller and selector strings and a message of the kind
/// they name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn PluginMain(
    caller: *const c_char,
    selector: *const c_char,
    message: *mut c_void,
) -> sdk::ASErr {
    // SAFETY: as Illustrator promises (see above).
    let (caller, selector, data) = unsafe {
        (
            CStr::from_ptr(caller),
            CStr::from_ptr(selector),
            &*message.cast::<sdk::SPMessageData>(),
        )
    };
    let result = std::panic::catch_unwind(|| handle(caller, selector, data));
    match result {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => {
            log::line(&format!(
                "{caller:?} {selector:?} failed: {}",
                suites::error_name(error)
            ));
            error
        }
        Err(_) => {
            log::line(&format!("{caller:?} {selector:?} panicked"));
            suites::PANICKED
        }
    }
}

fn handle(caller: &CStr, selector: &CStr, data: &sdk::SPMessageData) -> Result<(), sdk::ASErr> {
    if caller == sdk::kSPInterfaceCaller {
        if selector == sdk::kSPInterfaceStartupSelector {
            return startup(data);
        } else if selector == sdk::kSPInterfaceShutdownSelector {
            shutdown();
        }
    }
    // Unload and Reload (kSPAccessCaller) need nothing: the plug-in stays loaded (`Plugin::access`).
    Ok(())
}

fn startup(data: &sdk::SPMessageData) -> Result<(), sdk::ASErr> {
    // SAFETY: Illustrator's basic suite, for the plug-in's lifetime.
    let basic: &'static sdk::SPBasicSuite = unsafe { &*data.basic };
    let suites = Suites::acquire(basic).map_err(|error| {
        log::line(&format!("Startup: acquiring the suites failed: {error}"));
        sdk::kSPSuiteNotFoundError
    })?;
    let access_suite = suites.access;
    let mut access = std::ptr::null_mut();
    let error = call!(access_suite.AcquirePlugin(data.self_, &mut access));
    if error != 0 {
        suites.release();
        return Err(error);
    }
    log::line(&format!(
        "Startup: Scriptographer {}, suites acquired",
        env!("CARGO_PKG_VERSION")
    ));
    PLUGIN.with_borrow_mut(|plugin| *plugin = Some(Plugin { suites, access }));
    Ok(())
}

fn shutdown() {
    if let Some(Plugin { suites, access }) = PLUGIN.take() {
        let access_suite = suites.access;
        call!(access_suite.ReleasePlugin(access));
        suites.release();
    }
    log::line("Shutdown");
}
