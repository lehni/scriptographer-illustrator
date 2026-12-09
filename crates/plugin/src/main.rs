//! Scriptographer for Illustrator: the plug-in's entry point.

#![no_main]

mod ask;
mod bridge;
mod console;
mod control;
mod dialogs;
mod dropdown;
mod effects;
mod egui_view;
mod file_path;
mod folders;
mod keys;
mod log;
mod overlay;
mod palette_window;
mod palettes;
mod panel;
mod script;
mod scripts;
mod suites;
mod theme;
mod tool;
mod tooltip;
mod unicode;
mod widgets;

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

/// The plug-in between Startup and Shutdown. Illustrator calls the plug-in on its main thread only.
struct Plugin {
    suites: Suites,
    /// Keeps the plug-in loaded, so its state lives between messages.
    access: sdk::SPAccessRef,
    plugin: sdk::SPPluginRef,
    /// The Window menu's items for the scripts' and the console's panels.
    menu_items: [sdk::AIMenuItemHandle; 2],
    /// The scripts' and the console's panels, made once Illustrator has started, destroyed when
    /// it shuts down.
    panels: Vec<Panel>,
    /// The timer that ticks for the scripts' timers.
    _ticker: Option<suites::OptionalSuite<sdk::AITimerSuite>>,
    /// The script's palettes, as panels.
    palettes: palettes::Palettes,
    /// The overlay's annotator, added at startup, which shows what the scripts draw.
    overlay: Option<Rc<RefCell<overlay::Overlay>>>,
    /// The control channel, when Illustrator started with one.
    control: Option<control::Control>,
    /// The console, which runs the scripts, Scriptographer's tool and the effects.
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
            report_panic(&format!("{caller:?} {selector:?}"));
            suites::PANICKED
        }
    }
}

/// Runs `f`, which AppKit calls outside Illustrator's messages (a timer, an event monitor, a
/// window's delegate): a panic stays here, as unwinding into AppKit ends Illustrator.
pub fn guarded<R: Default>(what: &str, f: impl FnOnce() -> R) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        report_panic(what);
        R::default()
    })
}

/// Tells the user that the plug-in failed doing `what`, in the console, and logs it, after the
/// panic hook logged where.
fn report_panic(what: &str) {
    log::line(&format!("{what} panicked"));
    let console = PLUGIN.with(|state| {
        state
            .try_borrow()
            .ok()
            .and_then(|state| state.as_ref()?.console.clone())
    });
    if let Some(console) = console
        && let Ok(mut console) = console.try_borrow_mut()
    {
        console.report(scriptographer_runtime::Error::Script(format!(
            "Scriptographer failed: {what}. Its log is in ~/Library/Logs/Scriptographer.log."
        )));
    }
    after_console();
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
            return create_panels();
        } else if kind == sdk::kAIApplicationShutdownNotifier {
            destroy_panels();
        } else if kind == sdk::kAIUIBrightnessChangedNotifier
            || kind == sdk::kAIApplicationActivatedNotifier
        {
            // Also as Illustrator comes back to the front, so what changed in the Finder shows,
            // as Scriptographer's panel did:
            repaint();
        } else if kind == sdk::kAIArtSelectionChangedNotifier {
            document_changed();
        } else if kind == sdk::kAIDocumentViewChangedNotifier {
            view_changed();
        }
    } else if caller == sdk::kCallerAIMenu && selector == sdk::kSelectorAIGoMenuItem {
        // SAFETY: menu messages come with a menu message.
        let message = unsafe { &*(data as *const sdk::SPMessageData).cast::<sdk::AIMenuMessage>() };
        PLUGIN.with_borrow(|plugin| {
            if let Some(Plugin {
                suites,
                menu_items,
                panels,
                ..
            }) = plugin
                && let Some(panel) = menu_items
                    .iter()
                    .position(|item| *item == message.menuItem)
                    .and_then(|at| panels.get(at))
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
        } else if selector == sdk::kSelectorAITrackToolCursor {
            // Illustrator asks for the cursor as the mouse moves:
            tool::set_cursor();
            Some(mouse(MouseEvent::Move))
        } else if selector == sdk::kSelectorAISelectTool {
            keys::start(key_event);
            Some(ToolEvent::Activate(true))
        } else if selector == sdk::kSelectorAIDeselectTool {
            keys::stop();
            Some(ToolEvent::Activate(false))
        } else {
            None
        };
        if let Some(event) = event {
            tool_event(event);
        }
        // Illustrator's timer waits while a tool drags; the scripts' timers run on meanwhile, for
        // `tool.eventInterval` among others:
        if selector == sdk::kSelectorAIToolMouseDown {
            drag_timer::start();
        } else if selector == sdk::kSelectorAIToolMouseUp
            || selector == sdk::kSelectorAIDeselectTool
        {
            drag_timer::stop();
        }
    }
    if caller == sdk::kCallerAIAnnotation && selector == sdk::kSelectorAIDrawAnnotation {
        // SAFETY: annotation messages come with an annotator message.
        let message =
            unsafe { &*(data as *const sdk::SPMessageData).cast::<sdk::AIAnnotatorMessage>() };
        draw_overlay(message);
    }
    if caller == sdk::kCallerAITimer && selector == sdk::kSelectorAIGoTimer {
        tick();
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
    let menu_items = [
        panel::add_menu_item(plugin, &suites, "Scriptographer")?,
        panel::add_menu_item(plugin, &suites, "Scriptographer Console")?,
    ];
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
        (c"Scriptographer Theme", sdk::kAIUIBrightnessChangedNotifier),
        (
            c"Scriptographer Activated",
            sdk::kAIApplicationActivatedNotifier,
        ),
        // Sent for changes of the artwork too, unlike the document's own notifier:
        (
            c"Scriptographer Artwork",
            sdk::kAIArtSelectionChangedNotifier,
        ),
        (c"Scriptographer View", sdk::kAIDocumentViewChangedNotifier),
    ] {
        let mut handle = std::ptr::null_mut();
        check(call!(notifier.AddNotifier(
            plugin,
            name.as_ptr(),
            kind.as_ptr(),
            &mut handle
        )))?;
    }
    let ticker = start_ticker(plugin, &suites);
    let control = control::Control::start(poll_control).unwrap_or_else(|error| {
        log::line(&format!("Startup: the control channel failed: {error}"));
        None
    });
    log::line(&format!(
        "Startup: Scriptographer {}",
        env!("CARGO_PKG_VERSION")
    ));
    PLUGIN.with_borrow_mut(|state| {
        *state = Some(Plugin {
            suites,
            access,
            plugin,
            menu_items,
            _ticker: ticker,
            panels: Vec::new(),
            palettes: palettes::Palettes::default(),
            overlay: overlay::Overlay::add(plugin, &suites)
                .map(|overlay| Rc::new(RefCell::new(overlay))),
            control,
            console: None,
        })
    });
    Ok(())
}

fn create_panels() -> Result<(), sdk::ASErr> {
    PLUGIN.with_borrow_mut(|state| {
        let Some(Plugin {
            suites,
            plugin,
            panels,
            console,
            overlay,
            ..
        }) = state
        else {
            return Ok(());
        };
        let (suites, plugin) = (*suites, *plugin);
        let made =
            Console::new(suites, plugin, overlay.clone()).map(|made| Rc::new(RefCell::new(made)));
        let shown = made
            .as_ref()
            .map(Rc::clone)
            .map_err(|error| error.to_string());
        let folders = Rc::new(RefCell::new(folders::load(&suites, plugin)));
        dialogs::set_up(suites, folders.clone());
        let mut scripts = scripts::Scripts::new(suites, folders);
        let scripts_ui = panel_ui(suites, &shown, move |ui, console| {
            let lines = console.line_count();
            scripts.ui(ui, console, || toggle_panel(1));
            // What a script printed, or how it failed, shows in the console:
            if console.line_count() > lines {
                show_panel(1);
            }
        });
        let console_ui = panel_ui(suites, &shown, |ui, console| console.ui(ui));
        let mut scripts_panel = Panel::create(
            plugin,
            &suites,
            "com.scriptographer.panel",
            "Scriptographer",
            scripts_ui,
        )?;
        scripts_panel.set_menu(
            &suites,
            &[
                (MENU_FOLDERS, "Manage Script Folders…"),
                (MENU_REFERENCE, "Paper.js Reference…"),
                (MENU_ABOUT, "About Scriptographer…"),
            ],
            Some(panel_menu),
        )?;
        panels.push(scripts_panel);
        panels.push(Panel::create(
            plugin,
            &suites,
            "com.scriptographer.console",
            "Scriptographer Console",
            console_ui,
        )?);
        *console = made.ok();
        log::line("Panels created");
        Ok(())
    })
}

/// The Scriptographer panel's menu items.
const MENU_FOLDERS: u32 = 1;
const MENU_REFERENCE: u32 = 2;
const MENU_ABOUT: u32 = 3;

/// The user picked item `id` of the Scriptographer panel's menu.
extern "C" fn panel_menu(_panel: sdk::AIPanelRef, id: u32) {
    guarded("the panel's menu", || match id {
        MENU_FOLDERS => dialogs::show_folders(),
        MENU_REFERENCE => scripts::open_url("https://paperjs.org/reference/"),
        MENU_ABOUT => dialogs::show_about(),
        _ => {}
    });
}

/// A panel's UI, which draws in Illustrator's theme with `draw`, given the console once the
/// runtime started.
fn panel_ui(
    suites: Suites,
    shown: &Result<Rc<RefCell<Console>>, String>,
    mut draw: impl FnMut(&mut egui::Ui, &mut Console) + 'static,
) -> egui_view::Ui {
    let shown = shown.clone();
    Box::new(move |ui| {
        theme::Tokens::read(&suites).apply(ui.ctx());
        match &shown {
            Ok(console) => {
                if let Ok(mut console) = console.try_borrow_mut() {
                    draw(ui, &mut console);
                }
                // What the panel ran may have opened palettes:
                if console
                    .try_borrow()
                    .is_ok_and(|console| console.has_palettes_to_show())
                {
                    after_console();
                }
            }
            Err(error) => {
                ui.label(format!("The runtime failed to start: {error}"));
            }
        }
    })
}

/// Shows or hides panel `at` (0: the scripts, 1: the console), from a panel's events.
fn toggle_panel(at: usize) {
    PLUGIN.with_borrow(|state| {
        if let Some(Plugin { suites, panels, .. }) = state
            && let Some(panel) = panels.get(at)
        {
            panel.toggle(suites);
        }
    });
}

/// Shows panel `at`, and draws it again.
fn show_panel(at: usize) {
    PLUGIN.with_borrow(|state| {
        if let Some(Plugin { suites, panels, .. }) = state
            && let Some(panel) = panels.get(at)
        {
            panel.show(suites);
            panel.repaint();
        }
    });
}

/// After the console ran something: gives art the script effects the run gave it, shows the
/// palettes the script opened or changed, and draws the panels again. Skipped while the plug-in's
/// state is in use further up, as when a panel draws for the first time while it's being made.
pub fn after_console() {
    give_effects();
    PLUGIN.with(|state| {
        let Ok(mut state) = state.try_borrow_mut() else {
            return;
        };
        let Some(Plugin {
            suites,
            palettes,
            console: Some(console),
            ..
        }) = state.as_mut()
        else {
            return;
        };
        let (changed, ended) = console
            .try_borrow_mut()
            .map(|mut console| (console.take_palettes(), console.take_ended()))
            .unwrap_or_default();
        palettes.forget(&ended);
        if !changed.is_empty() {
            palettes.show(suites, console, changed);
        }
    });
    repaint();
}

/// Gives art the script effects the console's last run gave it, and draws again those Illustrator
/// asked for meanwhile, now that the console is free for Illustrator to run them.
fn give_effects() {
    let Some((suites, plugin, console)) = PLUGIN.with(|state| {
        let state = state.try_borrow().ok()?;
        let plugin = state.as_ref()?;
        Some((plugin.suites, plugin.plugin, plugin.console.clone()?))
    }) else {
        return;
    };
    let Some(pending) = console
        .try_borrow_mut()
        .ok()
        .map(|mut console| console.take_pending_effects())
    else {
        return;
    };
    if pending.is_empty() && !effects::has_deferred() {
        return;
    }
    let _context = suites::AppContext::push(&suites, plugin);
    let failed: Vec<_> = pending
        .into_iter()
        .filter_map(|(art, effects)| effects::set_art_effects(&suites, art, &effects).err())
        .collect();
    effects::redraw_deferred(&suites);
    // Drawn now: while a tool drags, Illustrator only draws the selection by itself.
    let app_context = suites.app_context;
    call!(app_context.SyncAndDraw());
    if let Ok(mut console) = console.try_borrow_mut() {
        for error in failed {
            console.report(error);
        }
    }
}

/// The user closed a palette's panel: the script's palette closes.
pub fn palette_closed(window: *const c_void) {
    let closed = PLUGIN.with(|state| {
        let mut state = state.try_borrow_mut().ok()?;
        let plugin = state.as_mut()?;
        Some((plugin.palettes.close(window)?, plugin.console.clone()?))
    });
    if let Some((id, console)) = closed
        && let Ok(mut console) = console.try_borrow_mut()
    {
        console.palette_event(id, scriptographer_runtime::PaletteEvent::Close);
    }
    after_console();
}

/// Draws the panels again, as what they show changed outside their own events.
fn repaint() {
    PLUGIN.with_borrow(|state| {
        for panel in state.iter().flat_map(|plugin| &plugin.panels) {
            panel.repaint();
        }
    });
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
    after_console();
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
    // A script that changes the document may make Illustrator ask for an effect's art: it keeps
    // its art as it is, and draws again once the script is done.
    let Ok(mut console) = console.try_borrow_mut() else {
        if selector == sdk::kSelectorAIGoLiveEffect {
            // SAFETY: this selector comes with a Go message.
            let message = unsafe { &*message.cast::<sdk::AILiveEffectGoMessage>() };
            effects::defer(message.srcArt);
        }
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
    after_console();
    Ok(())
}

/// Draws what the scripts' draw handlers drew, drawn again first when the view changed and no
/// script runs; while one does, what they last drew shows.
fn draw_overlay(message: &sdk::AIAnnotatorMessage) {
    let Some(overlay) =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.overlay.clone()))
    else {
        return;
    };
    // What's drawn follows the view right away; the draw handlers draw for it again on the next
    // tick, as making art inside Illustrator's drawing isn't allowed.
    let stale = overlay
        .borrow()
        .view()
        .is_some_and(|view| !overlay.borrow().is_drawn_for(&view));
    if stale {
        OVERLAY_STALE.set(true);
    }
    if let Ok(overlay) = overlay.try_borrow() {
        overlay.draw(message);
    }
}

/// Adds the timer that ticks for the scripts' timers, during startup: each tick,
/// as Illustrator has 60 a second. None without Illustrator's timer suite.
fn start_ticker(
    plugin: sdk::SPPluginRef,
    suites: &Suites,
) -> Option<suites::OptionalSuite<sdk::AITimerSuite>> {
    let timer = suites::OptionalSuite::<sdk::AITimerSuite>::acquire(
        suites.basic,
        sdk::kAITimerSuite,
        sdk::kAITimerSuiteVersion,
    )?;
    let timer_suite = timer.suite;
    let mut handle = std::ptr::null_mut();
    let name = c"Scriptographer".as_ptr();
    // What the scripts change in its ticks is undoable, where Illustrator has the option:
    let added = if timer.version() >= sdk::kAITimerSuiteVersion {
        call!(timer_suite.AddTimerWithOptions(
            plugin,
            name,
            1,
            sdk::AITimerOptions_kAITimerOptionUndoableContext,
            &mut handle
        ))
    } else {
        call!(timer_suite.AddTimer(plugin, name, 1, &mut handle))
    };
    check(added).ok()?;
    Some(timer)
}

thread_local! {
    /// The view changed since the scripts' draw handlers last drew for it.
    static OVERLAY_STALE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Each tick: the overlay drawn again for a changed view, and the scripts' timers that are due.
fn tick() {
    let console =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
    if console.is_some_and(|console| {
        console
            .try_borrow()
            .is_ok_and(|console| console.has_ended_previews())
    }) {
        OVERLAY_STALE.set(true);
    }
    if OVERLAY_STALE.replace(false) {
        let console =
            PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
        if let Some(console) = console
            && let Ok(mut console) = console.try_borrow_mut()
        {
            let _context = console.context();
            console.redraw_overlay();
        }
    }
    // The effects Illustrator asked for while the console was busy:
    if effects::has_deferred() {
        give_effects();
    }
    let console =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
    let ran = console.is_some_and(|console| {
        console.try_borrow_mut().is_ok_and(|mut console| {
            let lines = console.line_count();
            console.run_timers();
            console.line_count() != lines || console.has_palettes_to_show()
        })
    });
    if ran {
        after_console();
    }
}

/// The user changed the document, with Illustrator's tools or the scripts: what the scripts draw
/// over it follows, unless a script runs, which draws it again when it's done.
fn document_changed() {
    let console =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
    if let Some(console) = console
        && let Ok(mut console) = console.try_borrow_mut()
    {
        console.reload_overlay();
    }
}

/// The user zoomed or scrolled: the scripts' draw handlers draw for the new view before
/// Illustrator draws it, as what they draw in the view's points would show scaled.
fn view_changed() {
    let console =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
    if let Some(console) = console
        && let Ok(mut console) = console.try_borrow_mut()
    {
        let _context = console.context();
        console.redraw_overlay();
    }
}

/// Answers the control channel's requests.
fn poll_control() {
    // Taken out while it runs, as what it runs may send the plug-in messages:
    let Some((Some(mut control), Some(console))) = PLUGIN.with_borrow_mut(|state| {
        state
            .as_mut()
            .map(|plugin| (plugin.control.take(), plugin.console.clone()))
    }) else {
        return;
    };
    if let Ok(mut console) = console.try_borrow_mut() {
        control.poll(&mut console);
    }
    PLUGIN.with_borrow_mut(|state| {
        if let Some(plugin) = state {
            plugin.control = Some(control);
        }
    });
    after_console();
}

/// Gives a key typed on the canvas to the script, when its tool handles keys. Returns whether it
/// did.
fn key_event(key: keys::Key) -> bool {
    let Some(console) =
        PLUGIN.with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()))
    else {
        return false;
    };
    let Ok(mut console) = console.try_borrow_mut() else {
        return false;
    };
    if !console.handles_keys() {
        return false;
    }
    // Outside Illustrator's messages, what the script changes needs its context:
    let context = console.context();
    let prevented = console.tool_event(ToolEvent::Key(key));
    drop((console, context));
    after_console();
    prevented
}

/// The scripts' timers while a tool drags, when Illustrator's own timer doesn't run: a system
/// timer that also runs as AppKit tracks the mouse.
mod drag_timer {
    use std::cell::RefCell;
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};

    thread_local! {
        static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
    }

    pub fn start() {
        TIMER.with_borrow_mut(|timer| {
            if timer.is_some() {
                return;
            }
            let block =
                RcBlock::new(|_: NonNull<NSTimer>| crate::guarded("the scripts' timers", tick));
            // SAFETY: the block only runs the scripts' timers; `stop()` invalidates the timer.
            let new =
                unsafe { NSTimer::timerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
            // SAFETY: a timer and Foundation's constant mode, on the main thread's run loop.
            unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&new, NSRunLoopCommonModes) };
            *timer = Some(new);
        });
    }

    pub fn stop() {
        if let Some(timer) = TIMER.with_borrow_mut(Option::take) {
            timer.invalidate();
        }
    }

    /// Runs the timers that are due, in Illustrator's context, as the tool's messages do.
    fn tick() {
        let console = crate::PLUGIN
            .with_borrow(|state| state.as_ref().and_then(|plugin| plugin.console.clone()));
        let ran = console.is_some_and(|console| {
            console.try_borrow_mut().is_ok_and(|mut console| {
                let context = console.context();
                let lines = console.line_count();
                console.run_timers();
                drop(context);
                console.line_count() != lines || console.has_palettes_to_show()
            })
        });
        if ran {
            crate::after_console();
        }
    }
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
    after_console();
}

fn destroy_panels() {
    PLUGIN.with_borrow_mut(|state| {
        if let Some(Plugin {
            suites,
            panels,
            palettes,
            ..
        }) = state
        {
            palettes.destroy();
            dialogs::tear_down();
            for panel in panels.drain(..) {
                panel.destroy(suites);
            }
        }
    });
}

fn shutdown() {
    if let Some(Plugin {
        suites,
        access,
        panels,
        console,
        ..
    }) = PLUGIN.take()
    {
        // The bridge in the console's runtime releases its UIDs with the suites:
        drop(console);
        bridge::text::release();
        for panel in panels {
            panel.destroy(&suites);
        }
        let access_suite = suites.access;
        call!(access_suite.ReleasePlugin(access));
        suites.release();
    }
    log::line("Shutdown");
}
