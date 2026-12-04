//! An `NSView` that runs egui and draws it with wgpu on Metal, for a host that gives us a view of
//! its own to fill (as Illustrator's panels do): it translates AppKit's events into egui's input,
//! repaints when egui asks, and follows its frame and its window's scale.

use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    time::{Duration, Instant},
};

use egui_wgpu::wgpu;
use objc2::{
    AnyThread as _, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol, Sel},
    sel,
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSEvent, NSEventModifierFlags, NSPasteboard, NSPasteboardTypeString,
    NSResponder, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSObject,
    NSObjectNSDelayedPerforming, NSPoint, NSRange, NSRect, NSRunLoopCommonModes, NSSize, NSString,
    NSUInteger,
};
use objc2_quartz_core::{CALayer, CAMetalLayer, kCAGravityTopLeft};
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, RawDisplayHandle, RawWindowHandle,
};

/// What the view draws: egui's root `Ui`, each frame.
pub type Ui = Box<dyn FnMut(&mut egui::Ui)>;

pub struct Ivars {
    /// The view's backing layer, which wgpu draws into.
    layer: Retained<CAMetalLayer>,
    state: RefCell<State>,
    /// A repaint is scheduled with `performSelector:withObject:afterDelay:`. Kept out of `state`,
    /// so one asked for while a frame paints isn't lost.
    is_repaint_scheduled: Cell<bool>,
}

struct State {
    context: egui::Context,
    ui: Ui,
    events: Vec<egui::Event>,
    is_focused: bool,
    start: Instant,
    gpu: Option<Gpu>,
}

/// The view's Metal surface and egui's renderer on it, made on the first paint in a window.
struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
}

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScriptographerEguiView"]
    #[ivars = Ivars]
    pub struct EguiView;

    unsafe impl NSObjectProtocol for EguiView {}

    /// A text input client, as text views are: hosts let such views have the keys they edit text
    /// with, and the input methods of composed text need one.
    unsafe impl NSTextInputClient for EguiView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, _string: &AnyObject, _range: NSRange) {
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, _selector: Sel) {}

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, _string: &AnyObject, _selected: NSRange, _replacement: NSRange) {}

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {}

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(NSNotFound as usize, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            NSRange::new(NSNotFound as usize, 0)
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            false
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, _range: NSRange, _actual: *mut NSRange) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect_for_character_range(&self, _range: NSRange, _actual: *mut NSRange) -> NSRect {
            NSRect::ZERO
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, _point: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }
    }

    impl EguiView {
        /// The view's own layer is the Metal layer, so frames, sizes and scales are the view's.
        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            Retained::into_super(self.ivars().layer.clone())
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.set_focused(true);
            true
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            self.set_focused(false);
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: NSView's own method, with what it takes.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            // Right away, so the new size shows with the resized window, not a frame later.
            self.paint();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            self.request_repaint(0.0);
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            self.request_repaint(0.0);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            self.pointer_button(event, egui::PointerButton::Primary, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.pointer_button(event, egui::PointerButton::Primary, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.pointer_button(event, egui::PointerButton::Secondary, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.pointer_button(event, egui::PointerButton::Secondary, false);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.push(egui::Event::PointerGone);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let is_precise = event.hasPreciseScrollingDeltas();
            let delta = egui::vec2(event.scrollingDeltaX() as f32, event.scrollingDeltaY() as f32);
            let modifiers = modifiers(event.modifierFlags());
            self.push(egui::Event::MouseWheel {
                unit: if is_precise { egui::MouseWheelUnit::Point } else { egui::MouseWheelUnit::Line },
                delta,
                source: if is_precise {
                    egui::MouseWheelSource::Trackpad
                } else {
                    egui::MouseWheelSource::Wheel
                },
                phase: egui::TouchPhase::Move,
                modifiers,
            });
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            self.push(egui::Event::ModifiersChanged(modifiers(event.modifierFlags())));
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.key(event, true);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.key(event, false);
        }

        /// Command-key shortcuts reach the view here before the host's menus take them: the view
        /// keeps them while egui edits text.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let is_first_responder = self
                .window()
                .and_then(|window| window.firstResponder())
                .is_some_and(|responder| std::ptr::eq(&*responder, self.as_super().as_super()));
            let wants_keyboard = self
                .ivars()
                .state
                .try_borrow()
                .is_ok_and(|state| state.context.egui_wants_keyboard_input());
            if is_first_responder && wants_keyboard {
                self.key(event, true);
                true
            } else {
                false
            }
        }

        /// The Edit menu's actions, when the host sends them down the responder chain.
        #[unsafe(method(copy:))]
        fn copy_action(&self, _sender: Option<&AnyObject>) {
            self.push(egui::Event::Copy);
        }

        #[unsafe(method(cut:))]
        fn cut_action(&self, _sender: Option<&AnyObject>) {
            self.push(egui::Event::Cut);
        }

        #[unsafe(method(paste:))]
        fn paste_action(&self, _sender: Option<&AnyObject>) {
            if let Some(text) = paste() {
                self.push(egui::Event::Paste(text));
            }
        }

        #[unsafe(method(repaint))]
        fn repaint(&self) {
            self.ivars().is_repaint_scheduled.set(false);
            self.paint();
        }
    }
);

impl EguiView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, ui: Ui) -> Retained<Self> {
        let context = egui::Context::default();
        // The panels' icons are SVGs:
        egui_extras::install_image_loaders(&context);
        let layer = CAMetalLayer::new();
        // Frames show in the same Core Animation transaction as the view's new size, and until
        // the next frame a resized layer shows the last one unscaled.
        layer.setPresentsWithTransaction(true);
        // SAFETY: a constant Core Animation defines.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        let this = Self::alloc(mtm).set_ivars(Ivars {
            layer,
            state: RefCell::new(State {
                context,
                ui,
                events: Vec::new(),
                is_focused: false,
                start: Instant::now(),
                gpu: None,
            }),
            is_repaint_scheduled: Cell::new(false),
        });
        // SAFETY: NSView's designated initializer.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setWantsLayer(true);
        this.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the tracking area's owner is the view, which outlives it.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    /// Input paints right away: the host's run loop can take long to come back to a deferred
    /// repaint.
    fn push(&self, event: egui::Event) {
        if let Ok(mut state) = self.ivars().state.try_borrow_mut() {
            state.events.push(event);
        }
        self.paint();
    }

    /// Paints on a later turn of the run loop: for egui's own timers (a blinking cursor, an
    /// animation), and when a paint is asked for while one runs.
    pub fn request_repaint(&self, delay: f64) {
        if self.ivars().is_repaint_scheduled.replace(true) {
            return;
        }
        // In the common modes, so the view repaints during live resizes and drags too.
        // SAFETY: `repaint` is the view's own method, taking no argument; the mode is AppKit's.
        unsafe {
            let modes = NSArray::from_slice(&[NSRunLoopCommonModes]);
            self.performSelector_withObject_afterDelay_inModes(sel!(repaint), None, delay, &modes);
        }
    }

    fn set_focused(&self, is_focused: bool) {
        self.ivars().state.borrow_mut().is_focused = is_focused;
        self.push(egui::Event::WindowFocused(is_focused));
    }

    fn position(&self, event: &NSEvent) -> egui::Pos2 {
        let point: NSPoint = self.convertPoint_fromView(event.locationInWindow(), None);
        egui::pos2(point.x as f32, point.y as f32)
    }

    fn pointer_moved(&self, event: &NSEvent) {
        self.push(egui::Event::PointerMoved(self.position(event)));
    }

    fn pointer_button(&self, event: &NSEvent, button: egui::PointerButton, pressed: bool) {
        let pos = self.position(event);
        let modifiers = modifiers(event.modifierFlags());
        self.push(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        });
    }

    fn key(&self, event: &NSEvent, pressed: bool) {
        let modifiers = modifiers(event.modifierFlags());
        let mut events = Vec::new();
        let key = key(event.keyCode()).or_else(|| {
            let characters = event.charactersIgnoringModifiers()?.to_string();
            egui::Key::from_name(&characters.to_uppercase())
        });
        if let Some(key) = key {
            events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: pressed && event.isARepeat(),
                modifiers,
            });
        }
        if pressed && !modifiers.command && !modifiers.ctrl {
            let text: String = event
                .characters()
                .map(|characters| characters.to_string())
                .unwrap_or_default()
                .chars()
                // AppKit's function keys are characters in the private use area.
                .filter(|char| !char.is_control() && !('\u{F700}'..='\u{F8FF}').contains(char))
                .collect();
            if !text.is_empty() {
                events.push(egui::Event::Text(text));
            }
        }
        if let Ok(mut state) = self.ivars().state.try_borrow_mut() {
            state.events.extend(events);
        }
        self.paint();
    }

    /// Runs egui for one frame and draws it, once the view is in a window and has a size. A
    /// panic stays here: unwinding into AppKit and the host aborts it.
    fn paint(&self) {
        crate::guarded("drawing a panel", || self.paint_frame());
    }

    fn paint_frame(&self) {
        let Some(window) = self.window() else {
            return;
        };
        // A hidden panel's layer hands out nothing to draw into, and asking for it waits for a
        // second: it draws again as it shows.
        if !window.isVisible() || self.isHiddenOrHasHiddenAncestor() {
            return;
        }
        let size = self.bounds().size;
        let scale = window.backingScaleFactor() as f32;
        let width = (size.width as f32 * scale).round() as u32;
        let height = (size.height as f32 * scale).round() as u32;
        if width == 0 || height == 0 {
            return;
        }
        let Ok(mut state) = self.ivars().state.try_borrow_mut() else {
            // Called back while painting: paint again once this frame is done.
            self.request_repaint(0.0);
            return;
        };
        if state.gpu.is_none() {
            state.gpu = Gpu::new(self);
        }
        let State {
            context,
            ui,
            events,
            is_focused,
            start,
            gpu,
            ..
        } = &mut *state;
        let Some(gpu) = gpu else {
            return;
        };
        gpu.resize(self, width, height, scale);

        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size.width as f32, size.height as f32),
            )),
            events: std::mem::take(events),
            focused: *is_focused,
            time: Some(start.elapsed().as_secs_f64()),
            ..Default::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(scale);
        }
        let mut output = context.run_ui(input, |root| ui(root));
        crate::tooltip::show(context, self);
        let context = context.clone();
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                copy(text);
            }
        }
        let textures = std::mem::take(&mut output.textures_delta);
        let primitives = context.tessellate(output.shapes, output.pixels_per_point);
        let fill = context
            .global_style()
            .visuals
            .panel_fill
            .to_normalized_gamma_f32();
        let clear = wgpu::Color {
            r: fill[0].into(),
            g: fill[1].into(),
            b: fill[2].into(),
            a: 1.0,
        };
        gpu.draw(&primitives, textures, output.pixels_per_point, clear);

        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        drop(state);
        // Once the frame is done, as the menu waits for the user, and its choice repaints:
        crate::dropdown::pop(&context, self);
        if delay < Duration::from_secs(1) {
            self.request_repaint(delay.as_secs_f64());
        }
    }
}

impl Gpu {
    fn new(view: &EguiView) -> Option<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let handle = AppKitWindowHandle::new(NonNull::from(view).cast());
        // SAFETY: the surface lives in the view's ivars, so the view outlives it.
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::AppKit(handle),
            })
        }
        .ok()?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .or_else(|| capabilities.formats.first().copied())?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: 0,
            height: 0,
            present_mode: wgpu::PresentMode::AutoVsync,
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
            alpha_mode: capabilities
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: Vec::new(),
        };
        let renderer =
            egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        Some(Self {
            surface,
            device,
            queue,
            config,
            renderer,
        })
    }

    fn resize(&mut self, view: &EguiView, width: u32, height: u32, scale: f32) {
        // The view's layer draws at the window's scale, which changes between screens.
        view.ivars().layer.setContentsScale(scale.into());
        if self.config.width == width && self.config.height == height {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    fn draw(
        &mut self,
        primitives: &[egui::ClippedPrimitive],
        mut textures: egui::TexturesDelta,
        pixels_per_point: f32,
        clear: wgpu::Color,
    ) {
        // egui's texture changes apply whether this frame draws or not, else they are lost.
        for (id, deltas) in textures.set.drain() {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        if let wgpu::CurrentSurfaceTexture::Success(frame)
        | wgpu::CurrentSurfaceTexture::Suboptimal(frame) = self.surface.get_current_texture()
        {
            self.present(frame, primitives, pixels_per_point, clear);
        }
        for id in textures.free.drain() {
            self.renderer.free_texture(&id);
        }
    }

    fn present(
        &mut self,
        frame: wgpu::SurfaceTexture,
        primitives: &[egui::ClippedPrimitive],
        pixels_per_point: f32,
        clear: wgpu::Color,
    ) {
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let commands = self.renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            primitives,
            &screen,
        );
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.renderer
                .render(&mut pass.forget_lifetime(), primitives, &screen);
        }
        self.queue
            .submit(commands.into_iter().chain([encoder.finish()]));
        self.queue.present(frame);
    }
}

fn modifiers(flags: NSEventModifierFlags) -> egui::Modifiers {
    let command = flags.contains(NSEventModifierFlags::Command);
    egui::Modifiers {
        alt: flags.contains(NSEventModifierFlags::Option),
        ctrl: flags.contains(NSEventModifierFlags::Control),
        shift: flags.contains(NSEventModifierFlags::Shift),
        mac_cmd: command,
        command,
    }
}

/// The keys egui names that AppKit reports by their key code rather than a character.
fn key(code: u16) -> Option<egui::Key> {
    use egui::Key;
    Some(match code {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        49 => Key::Space,
        51 => Key::Backspace,
        53 => Key::Escape,
        115 => Key::Home,
        116 => Key::PageUp,
        117 => Key::Delete,
        119 => Key::End,
        121 => Key::PageDown,
        123 => Key::ArrowLeft,
        124 => Key::ArrowRight,
        125 => Key::ArrowDown,
        126 => Key::ArrowUp,
        _ => return None,
    })
}

fn copy(text: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    // SAFETY: a constant AppKit defines.
    let kind = unsafe { NSPasteboardTypeString };
    pasteboard.setString_forType(&NSString::from_str(text), kind);
}

fn paste() -> Option<String> {
    // SAFETY: a constant AppKit defines.
    let kind = unsafe { NSPasteboardTypeString };
    NSPasteboard::generalPasteboard()
        .stringForType(kind)
        .map(|text| text.to_string())
}
