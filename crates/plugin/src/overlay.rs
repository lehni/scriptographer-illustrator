//! The overlay of the items' draw handlers (`onDraw`), as VectorCraft shows it: once a script's
//! work is done, the runtime draws them into pixels for the document's view, which an Illustrator
//! annotator shows over the artwork until the next work, or a change of the view, draws them again.

use illustrator_sdk as sdk;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use scriptographer_runtime::overlay::{Overlay as Pixels, View};

use crate::suites::{OptionalSuite, Suites, call, check};

pub struct Overlay {
    annotator: OptionalSuite<sdk::AIAnnotatorSuite>,
    drawer: OptionalSuite<sdk::AIAnnotatorDrawerSuite>,
    view: OptionalSuite<sdk::AIDocumentViewSuite>,
    document: &'static sdk::AIDocumentSuite,
    /// The document and the view the scripts' draw handlers last drew for, and what each drew, as
    /// a PNG of the part of the view it drew in.
    drawn_for: Option<(sdk::AIDocumentHandle, View)>,
    drawn: Vec<Drawn>,
}

struct Drawn {
    png: Vec<u8>,
    /// Where it goes in the view, in its points.
    rect: sdk::AIRect,
}

impl Overlay {
    /// Adds the annotator, during startup; none when Illustrator lacks a suite it needs.
    pub fn add(plugin: sdk::SPPluginRef, suites: &Suites) -> Option<Self> {
        let basic = suites.basic;
        let annotator = OptionalSuite::<sdk::AIAnnotatorSuite>::acquire(
            basic,
            sdk::kAIAnnotatorSuite,
            sdk::kAIAnnotatorSuiteVersion,
        )?;
        let drawer = OptionalSuite::acquire(
            basic,
            sdk::kAIAnnotatorDrawerSuite,
            sdk::kAIAnnotatorDrawerSuiteVersion,
        )?;
        let view = OptionalSuite::acquire(
            basic,
            sdk::kAIDocumentViewSuite,
            sdk::kAIDocumentViewSuiteVersion,
        )?;
        let annotator_suite = annotator.suite;
        let mut handle = std::ptr::null_mut();
        check(call!(annotator_suite.AddAnnotator(
            plugin,
            c"Scriptographer Overlay".as_ptr(),
            &mut handle
        )))
        .ok()?;
        Some(Self {
            annotator,
            drawer,
            view,
            document: suites.document,
            drawn_for: None,
            drawn: Vec::new(),
        })
    }

    /// The current document view, as the runtime draws for it: its size, its device pixels per
    /// point, and the transform from Paper.js's coordinates (y down) to its points.
    pub fn view(&self) -> Option<View> {
        let view_suite = self.view.suite;
        let mut bounds = sdk::AIRealRect {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        check(call!(
            view_suite.GetDocumentViewBounds(std::ptr::null_mut(), &mut bounds)
        ))
        .ok()?;
        let point = |h: f64, v: f64| {
            let artwork = sdk::AIRealPoint { h, v };
            let mut point = sdk::AIRealPoint { h: 0.0, v: 0.0 };
            check(call!(view_suite.FixedArtworkPointToViewPoint(
                std::ptr::null_mut(),
                &artwork,
                &mut point
            )))
            .ok()
            .map(|()| (point.h, point.v))
        };
        // Paper.js's y is Illustrator's, negated:
        const UNIT: f64 = 1000.0;
        let origin = point(0.0, 0.0)?;
        let x = point(UNIT, 0.0)?;
        let y = point(0.0, -UNIT)?;
        let (top_left, bottom_right) = (
            point(bounds.left, bounds.top)?,
            point(bounds.right, bounds.bottom)?,
        );
        let pixel_ratio = MainThreadMarker::new()
            .and_then(NSScreen::mainScreen)
            .map_or(1.0, |screen| screen.backingScaleFactor());
        Some(View {
            width: (bottom_right.0 - top_left.0).abs().ceil(),
            height: (bottom_right.1 - top_left.1).abs().ceil(),
            pixel_ratio,
            matrix: [
                (x.0 - origin.0) / UNIT,
                (x.1 - origin.1) / UNIT,
                (y.0 - origin.0) / UNIT,
                (y.1 - origin.1) / UNIT,
                origin.0,
                origin.1,
            ],
        })
    }

    /// Whether what's shown was drawn for `view` of the current document.
    pub fn is_drawn_for(&self, view: &View) -> bool {
        self.drawn_for == Some((self.current_document(), *view))
    }

    fn current_document(&self) -> sdk::AIDocumentHandle {
        let document_suite = self.document;
        let mut document = std::ptr::null_mut();
        call!(document_suite.GetDocument(&mut document));
        document
    }

    /// Keeps `pixels`, what the scripts' draw handlers drew for `view`. Returns whether what shows
    /// changed, for [`Overlay::invalidate`].
    pub fn set(&mut self, view: View, pixels: Vec<Pixels>) -> bool {
        let had = !self.drawn.is_empty();
        self.drawn_for = Some((self.current_document(), view));
        self.drawn = pixels
            .iter()
            .filter_map(|pixels| encode(view, pixels))
            .collect();
        had || !self.drawn.is_empty()
    }

    /// Where what's shown goes in the view, in its points: `[left, top, right, bottom]` each, as
    /// Illustrator draws it for the current document.
    pub fn rects(&self) -> Vec<[i32; 4]> {
        if self
            .drawn_for
            .is_none_or(|(document, _)| document != self.current_document())
        {
            return Vec::new();
        }
        self.drawn
            .iter()
            .map(|drawn| {
                [
                    drawn.rect.left,
                    drawn.rect.top,
                    drawn.rect.right,
                    drawn.rect.bottom,
                ]
            })
            .collect()
    }

    /// Has Illustrator draw the overlay again, which it may do right away.
    pub fn invalidate(&self) {
        let Some((_, view)) = self.drawn_for else {
            return;
        };
        let annotator_suite = self.annotator.suite;
        let all = sdk::AIRect {
            left: 0,
            top: 0,
            right: view.width as i32,
            bottom: view.height as i32,
        };
        call!(annotator_suite.InvalAnnotationRect(std::ptr::null_mut(), &all));
    }

    /// Draws what's shown, for Illustrator's draw message.
    pub fn draw(&self, message: &sdk::AIAnnotatorMessage) {
        // Never what was drawn for another document:
        if self
            .drawn_for
            .is_none_or(|(document, _)| document != self.current_document())
        {
            return;
        }
        let drawer_suite = self.drawer.suite;
        for drawn in &self.drawn {
            call!(drawer_suite.DrawPNGImageCenteredUnscaled(
                message.drawer,
                drawn.png.as_ptr(),
                drawn.png.len() as u32,
                &drawn.rect
            ));
        }
    }
}

/// What the draw handlers drew, as a PNG, with where it goes in the view; none when they drew
/// nothing.
fn encode(view: View, pixels: &Pixels) -> Option<Drawn> {
    if pixels.width() == 0 || pixels.height() == 0 {
        return None;
    }
    // Whole points, so the image sits exactly where it was drawn and doesn't shift by a pixel as
    // what's drawn changes:
    let step = (view.pixel_ratio.round() as u32).max(1);
    let (x, y) = (u32::from(pixels.origin.0), u32::from(pixels.origin.1));
    let (left, top) = (x - x % step, y - y % step);
    let right = (x + u32::from(pixels.width())).div_ceil(step) * step;
    let bottom = (y + u32::from(pixels.height())).div_ceil(step) * step;
    // Straight alpha, as PNGs have it:
    let mut samples = Vec::with_capacity(((right - left) * (bottom - top) * 4) as usize);
    for y in top..bottom {
        for x in left..right {
            let pixel = match (u16::try_from(x), u16::try_from(y)) {
                (Ok(x), Ok(y)) => pixels.pixel(x, y),
                _ => [0; 4],
            };
            let a = pixel[3];
            let straight = |c: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            samples.extend([
                straight(pixel[0]),
                straight(pixel[1]),
                straight(pixel[2]),
                a,
            ]);
        }
    }
    let mut png = Vec::new();
    craft_png::write_8bit(
        &mut png,
        right - left,
        bottom - top,
        craft_png::Layout::Rgba,
        &samples,
    )
    .ok()?;
    let point = |pixel: u32| (pixel / step) as i32;
    let rect = sdk::AIRect {
        left: point(left),
        top: point(top),
        right: point(right),
        bottom: point(bottom),
    };
    Some(Drawn { png, rect })
}
