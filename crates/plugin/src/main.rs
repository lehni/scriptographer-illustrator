//! Scriptographer for Illustrator: the plug-in's entry point.

#![no_main]

mod art;
mod console;
mod egui_view;
mod log;
mod panel;
mod suites;
mod unicode;

use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
};

use illustrator_sdk as sdk;
use panel::Panel;
use suites::{Suites, call, check};

/// The plug-in between Startup and Shutdown. Illustrator calls the plug-in on its main thread only.
struct Plugin {
    suites: Suites,
    /// Keeps the plug-in loaded, so its state lives between messages.
    access: sdk::SPAccessRef,
    plugin: sdk::SPPluginRef,
    menu_item: sdk::AIMenuItemHandle,
    /// Made once Illustrator has started, destroyed when it shuts down.
    panel: Option<Panel>,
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
    if caller == sdk::kCallerAINotify && selector == sdk::kSelectorAINotify {
        // SAFETY: notifications come with a notifier message.
        let message =
            unsafe { &*(data as *const sdk::SPMessageData).cast::<sdk::AINotifierMessage>() };
        // SAFETY: the notifier's type is one of the SDK's NUL-terminated names.
        let kind = unsafe { CStr::from_ptr(message.type_) };
        if kind == sdk::kAIApplicationStartedNotifier {
            return create_panel();
        } else if kind == sdk::kAIApplicationShutdownNotifier {
            destroy_panel();
        }
    } else if caller == sdk::kCallerAIMenu && selector == sdk::kSelectorAIGoMenuItem {
        // SAFETY: menu messages come with a menu message.
        let message = unsafe { &*(data as *const sdk::SPMessageData).cast::<sdk::AIMenuMessage>() };
        PLUGIN.with_borrow(|plugin| {
            if let Some(Plugin {
                suites,
                menu_item,
                panel: Some(panel),
                ..
            }) = plugin
                && message.menuItem == *menu_item
            {
                panel.toggle(suites);
            }
        });
    }
    // Unload and Reload (kSPAccessCaller) need nothing: the plug-in stays loaded (`Plugin::access`).
    Ok(())
}

fn startup(data: &sdk::SPMessageData) -> Result<(), sdk::ASErr> {
    std::panic::set_hook(Box::new(|info| log::line(&format!("Panic: {info}"))));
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
    let plugin = data.self_;
    let menu_item = panel::add_menu_item(plugin, &suites)?;
    let notifier = suites.notifier;
    for (name, kind) in [
        (
            c"Scriptographer Started",
            sdk::kAIApplicationStartedNotifier,
        ),
        (
            c"Scriptographer Shutdown",
            sdk::kAIApplicationShutdownNotifier,
        ),
    ] {
        let mut handle = std::ptr::null_mut();
        check(call!(notifier.AddNotifier(
            plugin,
            name.as_ptr(),
            kind.as_ptr(),
            &mut handle
        )))?;
    }
    log::line(&format!(
        "Startup: Scriptographer {}",
        env!("CARGO_PKG_VERSION")
    ));
    PLUGIN.with_borrow_mut(|state| {
        *state = Some(Plugin {
            suites,
            access,
            plugin,
            menu_item,
            panel: None,
        })
    });
    Ok(())
}

fn create_panel() -> Result<(), sdk::ASErr> {
    PLUGIN.with_borrow_mut(|state| {
        let Some(Plugin {
            suites,
            plugin,
            panel,
            ..
        }) = state
        else {
            return Ok(());
        };
        let (suites, plugin) = (*suites, *plugin);
        let mut console = console::Console::new();
        let ui: egui_view::Ui = Box::new(move |ui| match &mut console {
            Ok(console) => {
                // What the console runs may change the document.
                let _context = suites::AppContext::push(&suites, plugin);
                console.ui(ui, &mut |path| {
                    let created = art::create(&suites, path);
                    if let Err(error) = created {
                        log::line(&format!(
                            "Creating a path failed: {}",
                            suites::error_name(error)
                        ));
                    }
                    art::redraw(&suites);
                    created.is_ok()
                })
            }
            Err(error) => {
                ui.label(format!("The runtime failed to start: {error}"));
            }
        });
        *panel = Some(Panel::create(plugin, &suites, ui)?);
        log::line("Panel created");
        Ok(())
    })
}

fn destroy_panel() {
    PLUGIN.with_borrow_mut(|state| {
        if let Some(Plugin { suites, panel, .. }) = state
            && let Some(panel) = panel.take()
        {
            panel.destroy(suites);
        }
    });
}

fn shutdown() {
    if let Some(Plugin {
        suites,
        access,
        panel,
        ..
    }) = PLUGIN.take()
    {
        if let Some(panel) = panel {
            panel.destroy(&suites);
        }
        let access_suite = suites.access;
        call!(access_suite.ReleasePlugin(access));
        suites.release();
    }
    log::line("Shutdown");
}
