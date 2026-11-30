//! The canvas's keys for the tool script: Illustrator sends tools no key messages, so while the
//! Scriptographer tool is active, a local AppKit monitor gives the keys typed on the canvas to the
//! script, when it handles them. The keys it prevents the default of are its alone; the others go
//! on to Illustrator's shortcuts. Keys typed in text fields and the panels, and those with Command
//! (the menus' shortcuts), stay Illustrator's.

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSText,
};
use objc2_foundation::NSObjectProtocol;
use scriptographer_runtime::Modifiers;

use crate::egui_view::EguiView;

/// A key the canvas got, for the script.
pub struct Key {
    pub down: bool,
    /// Paper.js's name of the key (`'backspace'`, `'left'`, `'a'`).
    pub key: String,
    pub character: Option<String>,
    pub modifiers: Modifiers,
}

thread_local! {
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Gives the canvas's keys to `handle`, which returns whether the script took the key.
pub fn start(handle: fn(Key) -> bool) {
    stop();
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit's event, valid while the monitor runs.
        let event_ref = unsafe { event.as_ref() };
        if is_canvas_key(event_ref) && crate::guarded("a key", || handle(key(event_ref))) {
            return std::ptr::null_mut();
        }
        event.as_ptr()
    });
    let mask = NSEventMask::KeyDown | NSEventMask::KeyUp;
    // SAFETY: the block returns the event or null, as AppKit asks.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    MONITOR.with_borrow_mut(|current| *current = monitor);
}

/// The keys are Illustrator's again.
pub fn stop() {
    if let Some(monitor) = MONITOR.with_borrow_mut(Option::take) {
        // SAFETY: the monitor `start()` added.
        unsafe { NSEvent::removeMonitor(&monitor) };
    }
}

/// Whether `event` is a key typed on the canvas: not in a text field or one of the panels, and
/// without Command.
fn is_canvas_key(event: &NSEvent) -> bool {
    if event
        .modifierFlags()
        .contains(NSEventModifierFlags::Command)
    {
        return false;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(window) = NSApplication::sharedApplication(mtm).keyWindow() else {
        return false;
    };
    window.firstResponder().is_none_or(|responder| {
        !responder.isKindOfClass(NSText::class()) && !responder.isKindOfClass(EguiView::class())
    })
}

fn key(event: &NSEvent) -> Key {
    let named = match event.keyCode() {
        51 => Some("backspace"),
        117 => Some("delete"),
        36 | 76 => Some("enter"),
        53 => Some("escape"),
        48 => Some("tab"),
        49 => Some("space"),
        123 => Some("left"),
        124 => Some("right"),
        125 => Some("down"),
        126 => Some("up"),
        _ => None,
    };
    let character = event
        .characters()
        .map(|characters| characters.to_string())
        .filter(|characters| !characters.is_empty());
    let key = named.map(str::to_owned).unwrap_or_else(|| {
        event
            .charactersIgnoringModifiers()
            .map(|characters| characters.to_string().to_lowercase())
            .unwrap_or_default()
    });
    let flags = event.modifierFlags();
    Key {
        down: event.r#type() == NSEventType::KeyDown,
        key,
        character: named.is_none().then_some(character).flatten(),
        modifiers: Modifiers {
            shift: flags.contains(NSEventModifierFlags::Shift),
            control: flags.contains(NSEventModifierFlags::Control),
            alt: flags.contains(NSEventModifierFlags::Option),
            meta: flags.contains(NSEventModifierFlags::Command),
        },
    }
}
