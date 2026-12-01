//! A script palette's window: a small floating utility window, as the original Scriptographer's
//! palettes were floating dialogs, with its title and a close button, above the documents and
//! hidden while Illustrator is in the background. macOS keeps where the user put it, by its
//! title. Its content is an `EguiView`.

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSBackingStoreType, NSPanel, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use crate::egui_view::{EguiView, Ui};

pub struct PaletteWindow {
    window: Retained<NSPanel>,
    view: Retained<EguiView>,
    /// Held as the window only references its delegate.
    _delegate: Retained<Delegate>,
}

impl PaletteWindow {
    /// A window called `title`, which `ui` draws; `closed` is told when the user closes it.
    pub fn new(title: &str, ui: Ui, closed: fn(*const c_void)) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let frame = NSRect::new(NSPoint::new(200.0, 400.0), NSSize::new(240.0, 120.0));
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::UtilityWindow;
        // SAFETY: NSPanel's designated initializer, with a style it has.
        let window: Retained<NSPanel> = unsafe {
            msg_send![NSPanel::alloc(mtm), initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false]
        };
        window.setTitle(&NSString::from_str(title));
        window.setFloatingPanel(true);
        window.setHidesOnDeactivate(true);
        // SAFETY: the window stays with this struct, which closes it.
        unsafe { window.setReleasedWhenClosed(false) };
        let view = EguiView::new(mtm, frame, ui);
        window.setContentView(Some(&view));
        let delegate = Delegate::new(mtm, closed, view.clone());
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // Where the user last put the palette of this title:
        window.setFrameAutosaveName(&NSString::from_str(&format!(
            "Scriptographer Palette {title}"
        )));
        Some(Self {
            window,
            view,
            _delegate: delegate,
        })
    }

    /// Whether this is the window `window` names.
    pub fn is(&self, window: *const c_void) -> bool {
        std::ptr::eq(Retained::as_ptr(&self.window).cast(), window)
    }

    pub fn show(&self) {
        self.window.orderFront(None);
    }

    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    /// Shows the window as a modal one, until `stop_modal()`.
    pub fn run_modal(&self) {
        if let Some(mtm) = MainThreadMarker::new() {
            self.window.center();
            NSApplication::sharedApplication(mtm).runModalForWindow(&self.window);
            self.window.orderOut(None);
        }
    }

    /// Makes its content `width` × `height` points, and dark or light as Illustrator is.
    pub fn fit(&self, width: f64, height: f64, dark: bool) {
        let size = NSSize::new(width, height);
        if self.view.frame().size != size {
            self.window.setContentSize(size);
            // The frame that fitted it was laid out for the old size:
            self.view.request_repaint(0.0);
        }
        // SAFETY: constants AppKit defines.
        let name = unsafe {
            if dark {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            }
        };
        self.window
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }
}

impl Drop for PaletteWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
        self.window.close();
    }
}

struct DelegateIvars {
    closed: fn(*const c_void),
    view: Retained<EguiView>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScriptographerPaletteDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, notification: &NSNotification) {
            if let Some(window) = notification.object() {
                let window = Retained::as_ptr(&window).cast();
                crate::guarded("closing a palette", || (self.ivars().closed)(window));
            }
        }

        /// What the view drew before its window was on screen doesn't show: it draws again.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _notification: &NSNotification) {
            self.ivars().view.request_repaint(0.0);
        }
    }
);

impl Delegate {
    fn new(
        mtm: MainThreadMarker,
        closed: fn(*const c_void),
        view: Retained<EguiView>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { closed, view });
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }
}
