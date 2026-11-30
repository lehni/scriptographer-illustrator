//! Scriptographer for Illustrator: the plug-in's entry point.

#![no_main]

mod bridge;
mod console;
mod effects;
mod egui_view;
mod log;
mod panel;
mod scripts;
mod suites;
mod tool;
mod unicode;

use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
    rc::Rc,
};

use console::{Console, ToolEvent};
use illustrator_sdk as sdk;
use panel::Panel;
use scriptographer_runtime::MouseEvent;
use suites::{Suites, call, check};

/// The tabs of Scriptographer's panel.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Scripts,
    Console,
}

/// The plug-in between Startup and Shutdown. Illustrator calls the plug-in on its main thread only.
struct Plugin {
    suites: Suites,
    /// Keeps the plug-in loaded, so its state lives between messages.
    access: sdk::SPAccessRef,
    plugin: sdk::SPPluginRef,
    menu_item: sdk::AIMenuItemHandle,
    /// Made once Illustrator has started, destroyed when it shuts down.
    panel: Option<Panel>,
    /// The panel's console, which Scriptographer's tool runs the script of too.
    console: Option<Rc<RefCell<Console>>>,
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
    let (caller, selector) = unsafe { (CStr::from_ptr(caller), CStr::from_ptr(selector)) };
    let result = std::panic::catch_unwind(|| handle(caller, selector, message));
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

fn handle(caller: &CStr, selector: &CStr, message: *mut c_void) -> Result<(), sdk::ASErr> {
    // Messages the plug-in changes, before any reference to them is made:
    if caller == sdk::kCallerAILiveEffect {
        return live_effect(selector, message);
    }
    if caller == sdk::kCallerAIScriptMessage {
        // SAFETY: script messages come with a script message, whose output the plug-in sets.
        return script_message(selector, unsafe {
            &mut *message.cast::<sdk::AIScriptMessage>()
        });
    }
    // SAFETY: every message starts with its data.
    let data = unsafe { &*message.cast::<sdk::SPMessageData>() };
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
    if caller == sdk::kCallerAITool {
        // SAFETY: tool messages come with a tool message.
        let message = unsafe { &*(data as *const sdk::SPMessageData).cast::<sdk::AIToolMessage>() };
        let mouse = |kind| ToolEvent::Mouse(kind, tool::point(message), tool::modifiers(message));
        let event = if selector == sdk::kSelectorAIToolMouseDown {
            Some(mouse(MouseEvent::Down))
        } else if selector == sdk::kSelectorAIToolMouseDrag {
            Some(mouse(MouseEvent::Move))
        } else if selector == sdk::kSelectorAIToolMouseUp {
            Some(mouse(MouseEvent::Up))
        } else if selector == sdk::kSelectorAISelectTool {
            Some(ToolEvent::Activate(true))
        } else if selector == sdk::kSelectorAIDeselectTool {
            Some(ToolEvent::Activate(false))
        } else {
            None
        };
        if let Some(event) = event {
            tool_event(event);
        }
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
    tool::add(plugin, &suites)?;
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
            console: None,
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
            console,
            ..
        }) = state
        else {
            return Ok(());
        };
        let (suites, plugin) = (*suites, *plugin);
        let made = Console::new(suites, plugin).map(|made| Rc::new(RefCell::new(made)));
        let shown = made
            .as_ref()
            .map(Rc::clone)
            .map_err(|error| error.to_string());
        let mut scripts = scripts::Scripts::new(suites);
        let mut tab = Tab::Scripts;
        let ui: egui_view::Ui = Box::new(move |ui| match &shown {
            Ok(console) => {
                // What the scripts run reads and changes the document.
                let _context = suites::AppContext::push(&suites, plugin);
                let Ok(mut console) = console.try_borrow_mut() else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab, Tab::Scripts, "Scripts");
                    ui.selectable_value(&mut tab, Tab::Console, "Console");
                });
                ui.separator();
                match tab {
                    Tab::Scripts => {
                        let lines = console.line_count();
                        scripts.ui(ui, &mut console);
                        // What a script printed, or how it failed, shows:
                        if console.line_count() > lines + 1 {
                            tab = Tab::Console;
                        }
                    }
                    Tab::Console => console.ui(ui),
                }
            }
            Err(error) => {
                ui.label(format!("The runtime failed to start: {error}"));
            }
        });
        *panel = Some(Panel::create(plugin, &suites, ui)?);
        *console = made.ok();
        log::line("Panel created");
        Ok(())
    })
}

/// Scripts' messages to the plug-in (ExtendScript's `app.sendScriptMessage("Scriptographer",
/// selector, input)`): `run` runs the input in the console and answers with what it printed.
fn script_message(selector: &CStr, message: &mut sdk::AIScriptMessage) -> Result<(), sdk::ASErr> {
    let Some((suites, console)) = PLUGIN.with_borrow(|state| {
        state
            .as_ref()
            .and_then(|plugin| Some((plugin.suites, plugin.console.clone()?)))
    }) else {
        return Ok(());
    };
    if selector != c"run" {
        return Err(sdk::kSPBadParameterError);
    }
    let source = unicode::text(suites.unicode_string, &message.inParam);
    let output = match console.try_borrow_mut() {
        Ok(mut console) => console.run_source(&source).join("\n"),
        Err(_) => "Error: the console is busy".to_owned(),
    };
    unicode::assign(suites.unicode_string, &mut message.outParam, &output);
    PLUGIN.with_borrow(|state| {
        if let Some(Plugin {
            panel: Some(panel), ..
        }) = state
        {
            panel.repaint();
        }
    });
    Ok(())
}

/// Illustrator's messages to the live effects the console's scripts define.
fn live_effect(selector: &CStr, message: *mut c_void) -> Result<(), sdk::ASErr> {
    let Some((suites, console)) = PLUGIN.with_borrow(|state| {
        state
            .as_ref()
            .and_then(|plugin| Some((plugin.suites, plugin.console.clone()?)))
    }) else {
        return Ok(());
    };
    // A script that changes the document may make Illustrator ask for an effect's art: the effect
    // then keeps its art until it's asked again.
    let Ok(mut console) = console.try_borrow_mut() else {
        return Ok(());
    };
    if selector == sdk::kSelectorAIEditLiveEffectParameters {
        // SAFETY: this selector comes with an edit message.
        let message = unsafe { &*message.cast::<sdk::AILiveEffectEditParamMessage>() };
        effects::edit_parameters(&console, &suites, message)?;
    } else if selector == sdk::kSelectorAIGoLiveEffect {
        // SAFETY: this selector comes with a Go message, whose art the plug-in may replace.
        let message = unsafe { &mut *message.cast::<sdk::AILiveEffectGoMessage>() };
        effects::go(&mut console, &suites, message)?;
    }
    drop(console);
    PLUGIN.with_borrow(|state| {
        if let Some(Plugin {
            panel: Some(panel), ..
        }) = state
        {
            panel.repaint();
        }
    });
    Ok(())
}

/// Sends a tool message to the console's script, then shows what it printed.
fn tool_event(event: ToolEvent) {
    let console =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
    if let Some(console) = console
        && let Ok(mut console) = console.try_borrow_mut()
    {
        console.tool_event(event);
    }
    PLUGIN.with_borrow(|state| {
        if let Some(Plugin {
            panel: Some(panel), ..
        }) = state
        {
            panel.repaint();
        }
    });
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
        console,
        ..
    }) = PLUGIN.take()
    {
        // The bridge in the console's runtime releases its UIDs with the suites:
        drop(console);
        if let Some(panel) = panel {
            panel.destroy(&suites);
        }
        let access_suite = suites.access;
        call!(access_suite.ReleasePlugin(access));
        suites.release();
    }
    log::line("Shutdown");
}
