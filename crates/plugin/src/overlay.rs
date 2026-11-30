//! The overlay of the items' draw handlers (`onDraw`), as VectorCraft shows it: once a script's
//! work is done, the runtime records what they draw for the document's view, which an Illustrator
//! annotator shows over the artwork until the next work, or a change of the view, draws them again.
//! The recording becomes Illustrator art of the plug-in's own, outside the document, which
//! Illustrator draws itself into the annotation: sharp, precise, and as fast as its own drawing.
//! What vectors can't draw comes as images, drawn as PNGs.

use illustrator_sdk as sdk;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use scriptographer_runtime::overlay::kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Vec2};
use scriptographer_runtime::overlay::{Command, Gradient, Image, Paint, Recording, View};

use crate::bridge::write::{GradientPoints, GradientStop, gradient_color};
use crate::suites::{OptionalSuite, Suites, call, check};

pub struct Overlay {
    annotator: OptionalSuite<sdk::AIAnnotatorSuite>,
    drawer: OptionalSuite<sdk::AIAnnotatorDrawerSuite>,
    view: OptionalSuite<sdk::AIDocumentViewSuite>,
    draw_art: OptionalSuite<sdk::AIDrawArtSuite>,
    blend: OptionalSuite<sdk::AIBlendStyleSuite>,
    suites: Suites,
    /// Where the overlay's art lives: a dictionary of the plug-in's own, outside the artwork, for
    /// the document it was made in, as Illustrator makes dictionaries for one.
    dictionary: Option<(sdk::AIDocumentHandle, sdk::AIDictionaryRef)>,
    /// The document and the view the scripts' draw handlers last drew for, and what they drew.
    drawn_for: Option<(sdk::AIDocumentHandle, View)>,
    drawn: Vec<Drawn>,
    /// The gradients its art paints with, the document's, which go with it.
    gradients: Vec<sdk::AIGradientHandle>,
    /// Whether it shows the outlines of what effects draw during a drag.
    has_previews: bool,
}

/// A part of what the draw handlers drew: art in the dictionary, in artwork coordinates, or an
/// image of what vectors can't draw, at where it goes in the view's points.
enum Drawn {
    Art(sdk::AIArtHandle),
    Png { png: Vec<u8>, rect: sdk::AIRect },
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
        let draw_art =
            OptionalSuite::acquire(basic, sdk::kAIDrawArtSuite, sdk::kAIDrawArtSuiteVersion)?;
        let blend = OptionalSuite::acquire(
            basic,
            sdk::kAIBlendStyleSuite,
            sdk::kAIBlendStyleSuiteVersion,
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
            draw_art,
            blend,
            suites: *suites,
            dictionary: None,
            drawn_for: None,
            drawn: Vec::new(),
            gradients: Vec::new(),
            has_previews: false,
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
        let document_suite = self.suites.document;
        let mut document = std::ptr::null_mut();
        call!(document_suite.GetDocument(&mut document));
        document
    }

    /// Keeps what the scripts' draw handlers recorded for `view`, as art of its own. Returns
    /// whether what shows changed, for [`Overlay::invalidate`].
    pub fn set(&mut self, view: View, recordings: Vec<Recording>, previews: &[BezPath]) -> bool {
        let had = !self.drawn.is_empty();
        self.clear();
        self.drawn_for = Some((self.current_document(), view));
        for recording in recordings {
            self.add_recording(&recording);
        }
        self.has_previews = !previews.is_empty();
        self.add_previews(view, previews);
        had || !self.drawn.is_empty()
    }

    pub fn has_previews(&self) -> bool {
        self.has_previews
    }

    /// The outlines of effects' art, in Paper.js's coordinates, thin and in the selection's blue.
    fn add_previews(&mut self, view: View, paths: &[BezPath]) {
        let [a, b, c, d, ..] = view.matrix;
        let width = 1.0 / (a * d - b * c).abs().sqrt();
        // Paper.js's y is Illustrator's, negated:
        let to_artwork = |p: Point| sdk::AIRealPoint { h: p.x, v: -p.y };
        for path in paths {
            self.add_path(
                path,
                &to_artwork,
                |style| {
                    style.fillPaint = 0;
                    style.strokePaint = 1;
                    style.stroke.color = rgb(&[79.0 / 255.0, 128.0 / 255.0, 1.0, 1.0]);
                    style.stroke.width = width;
                },
                1.0,
            );
        }
    }

    /// Lets go of the art it drew, and of its dictionary when the document isn't its own.
    fn clear(&mut self) {
        let dictionary_suite = self.suites.dictionary;
        let drawn = std::mem::take(&mut self.drawn);
        let gradient_suite = self.suites.gradient;
        for gradient in std::mem::take(&mut self.gradients) {
            call!(gradient_suite.DeleteGradient(gradient));
        }
        let Some((document, dictionary)) = self.dictionary else {
            return;
        };
        for (index, drawn) in drawn.into_iter().enumerate() {
            if let Drawn::Art(_) = drawn {
                let key = entry_key(&self.suites, index);
                call!(dictionary_suite.DeleteEntry(dictionary, key));
            }
        }
        if document != self.current_document() {
            call!(dictionary_suite.Release(dictionary));
            self.dictionary = None;
        }
    }

    /// The dictionary for the current document's art, made when first needed.
    fn dictionary(&mut self) -> Option<sdk::AIDictionaryRef> {
        if let Some((_, dictionary)) = self.dictionary {
            return Some(dictionary);
        }
        let dictionary_suite = self.suites.dictionary;
        let mut dictionary = std::ptr::null_mut();
        check(call!(dictionary_suite.CreateDictionary(&mut dictionary))).ok()?;
        self.dictionary = Some((self.current_document(), dictionary));
        Some(dictionary)
    }

    /// Turns a recording into art, a dictionary entry for each fill and stroke, and images.
    fn add_recording(&mut self, recording: &Recording) {
        // From the view's points back to the artwork: Paper.js's y is Illustrator's, negated.
        let view = Affine::new(recording.view.matrix);
        if view.determinant().abs() < 1e-12 {
            return;
        }
        let artwork = Affine::FLIP_Y * view.inverse();
        let to_artwork = |p: Point| {
            let p = artwork * p;
            sdk::AIRealPoint { h: p.x, v: p.y }
        };
        // Lengths in the view's points, in the artwork's:
        let scale = 1.0 / view.determinant().abs().sqrt();
        for command in &recording.commands {
            match command {
                Command::Fill {
                    path,
                    paint,
                    even_odd,
                } => {
                    let Some((color, alpha)) = self.color(paint, artwork) else {
                        self.add_fallback(paint);
                        continue;
                    };
                    self.add_path(
                        path,
                        &to_artwork,
                        |style| {
                            style.fillPaint = 1;
                            style.fill.color = color;
                            style.strokePaint = 0;
                            style.evenodd = u8::from(*even_odd) as _;
                        },
                        alpha,
                    );
                }
                Command::Stroke {
                    path,
                    paint,
                    width,
                    cap,
                    join,
                    miter_limit,
                    dash,
                    dash_offset,
                } => {
                    let Some((color, alpha)) = self.color(paint, artwork) else {
                        self.add_fallback(paint);
                        continue;
                    };
                    self.add_path(
                        path,
                        &to_artwork,
                        |style| {
                            style.fillPaint = 0;
                            style.strokePaint = 1;
                            let stroke = &mut style.stroke;
                            stroke.color = color;
                            stroke.width = width * scale;
                            stroke.cap = match cap {
                                Cap::Round => sdk::AILineCap_kAIRoundCap,
                                Cap::Square => sdk::AILineCap_kAIProjectingCap,
                                Cap::Butt => sdk::AILineCap_kAIButtCap,
                            };
                            stroke.join = match join {
                                Join::Round => sdk::AILineJoin_kAIRoundJoin,
                                Join::Bevel => sdk::AILineJoin_kAIBevelJoin,
                                Join::Miter => sdk::AILineJoin_kAIMiterJoin,
                            };
                            stroke.miterLimit = *miter_limit;
                            let dashes: Vec<f32> =
                                dash.iter().take(6).map(|d| (d * scale) as f32).collect();
                            stroke.dash.length = dashes.len() as i16;
                            stroke.dash.array = [0.0; 6];
                            stroke.dash.array[..dashes.len()].copy_from_slice(&dashes);
                            stroke.dash.offset = (dash_offset * scale) as f32;
                        },
                        alpha,
                    );
                }
                Command::Image { rect, image } => {
                    self.add_image(*rect, image);
                }
                // Illustrator draws art outside the document only on its own: not in clipping
                // groups, nor with a mask, and its drawing takes no clip but a rectangle. What's
                // clipped shows whole.
                Command::PushClip { .. } | Command::PopClip => {}
            }
        }
    }

    /// The colour of `paint` and its opacity: a gradient becomes Illustrator's, its space taken to
    /// the artwork's by `artwork` after its own transform. None for a radial gradient whose inner
    /// circle has a radius, which Illustrator's gradients don't have.
    fn color(&mut self, paint: &Paint, artwork: Affine) -> Option<(sdk::AIColor, f32)> {
        let (kind, stops, transform) = match paint {
            Paint::Solid(color) => return Some((rgb(color), color[3])),
            Paint::Gradient {
                kind,
                stops,
                transform,
                ..
            } => (kind, stops, transform),
        };
        // Illustrator draws radial gradients whose matrix flips as their end colour: the gradient's
        // points flip instead, and its matrix flips them back.
        let flip = Affine::FLIP_Y;
        let xy = |p: Point| {
            let p = flip * p;
            (p.x, p.y)
        };
        let (radial, points) = match *kind {
            Gradient::Linear { start, end } => (
                false,
                GradientPoints {
                    origin: xy(start),
                    destination: xy(end),
                    highlight: None,
                },
            ),
            Gradient::Radial {
                start_center,
                start_radius,
                end_center,
                end_radius,
            } if start_radius < 1e-9 => (
                true,
                GradientPoints {
                    origin: xy(end_center),
                    destination: xy(end_center + Vec2::new(end_radius, 0.0)),
                    highlight: Some(xy(start_center)),
                },
            ),
            Gradient::Radial { .. } => return None,
        };
        let stops: Vec<_> = stops
            .iter()
            .map(|stop| GradientStop {
                offset: f64::from(stop.offset),
                color: rgb(&stop.color),
                opacity: f64::from(stop.color[3]),
            })
            .collect();
        let color = gradient_color(
            &self.suites,
            radial,
            &stops,
            points,
            (artwork * *transform * flip).as_coeffs(),
        )?;
        // SAFETY: the union's field is the one `kind` names, a gradient.
        self.gradients.push(unsafe { color.c.b.gradient });
        Some((color, 1.0))
    }

    /// The pixels of `paint`'s drawing, for what Illustrator's gradients can't draw.
    fn add_fallback(&mut self, paint: &Paint) {
        if let Paint::Gradient { fallback, .. } = paint {
            self.add_image(fallback.rect, &fallback.image);
        }
    }

    /// Adds pixels of what vectors can't draw, at `rect` in the view's points.
    fn add_image(&mut self, rect: scriptographer_runtime::overlay::kurbo::Rect, image: &Image) {
        if let Some(png) = encode(
            image.width().into(),
            image.height().into(),
            &image.straight_rgba(),
        ) {
            self.drawn.push(Drawn::Png {
                png,
                rect: sdk::AIRect {
                    left: rect.x0.round() as i32,
                    top: rect.y0.round() as i32,
                    right: rect.x1.round() as i32,
                    bottom: rect.y1.round() as i32,
                },
            });
        }
    }

    /// A new entry of `kind` in the dictionary, drawn after what's there.
    fn new_entry(&mut self, kind: sdk::AIArtType) -> Option<sdk::AIArtHandle> {
        let dictionary = self.dictionary()?;
        let dictionary_suite = self.suites.dictionary;
        let key = entry_key(&self.suites, self.drawn.len());
        let mut art = std::ptr::null_mut();
        if call!(dictionary_suite.NewArtEntry(dictionary, key, kind as i16)) != 0
            || call!(dictionary_suite.GetArtEntry(dictionary, key, &mut art)) != 0
            || art.is_null()
        {
            return None;
        }
        self.drawn.push(Drawn::Art(art));
        Some(art)
    }

    /// Adds `path`, as a path or a compound path of its subpaths, styled by `style`, with the
    /// opacity `alpha`. Each is an entry of the dictionary of its own, as Illustrator doesn't
    /// draw art made inside other art there.
    fn add_path(
        &mut self,
        path: &BezPath,
        to_artwork: &impl Fn(Point) -> sdk::AIRealPoint,
        style: impl Fn(&mut sdk::AIPathStyle),
        alpha: f32,
    ) {
        let subpaths = subpaths(path, to_artwork);
        if subpaths.is_empty() {
            return;
        }
        let art_suite = self.suites.art;
        let (top, paths) = if subpaths.len() == 1 {
            let Some(art) = self.new_entry(sdk::AIArtType_kPathArt) else {
                return;
            };
            (art, vec![art])
        } else {
            let Some(compound) = self.new_entry(sdk::AIArtType_kCompoundPathArt) else {
                return;
            };
            let mut paths = Vec::new();
            for _ in &subpaths {
                let mut art = std::ptr::null_mut();
                if call!(art_suite.NewArt(
                    sdk::AIArtType_kPathArt as i16,
                    sdk::AIPaintOrder_kPlaceInsideOnTop as i16,
                    compound,
                    &mut art
                )) == 0
                {
                    paths.push(art);
                }
            }
            (compound, paths)
        };
        let path_suite = self.suites.path;
        for (art, (segments, closed)) in paths.iter().zip(&subpaths) {
            let count = segments.len() as i16;
            call!(path_suite.SetPathSegmentCount(*art, count));
            call!(path_suite.SetPathSegments(*art, 0, count, segments.as_ptr()));
            call!(path_suite.SetPathClosed(*art, *closed as _));
        }
        // Art outside the document draws only with an art style made for it:
        let mut path_style = sdk::AIPathStyle::default();
        let mut advanced = 0;
        let style_suite = self.suites.path_style;
        call!(style_suite.GetPathStyle(top, &mut path_style, &mut advanced));
        style(&mut path_style);
        let art_style_suite = self.suites.art_style;
        let mut art_style = std::ptr::null_mut();
        if call!(art_style_suite.NewStyle(
            &mut path_style,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut art_style
        )) != 0
        {
            return;
        }
        call!(art_style_suite.SetArtStyle(top, art_style));
        if alpha < 1.0 {
            let blend_suite = self.blend.suite;
            call!(blend_suite.SetOpacity(top, f64::from(alpha)));
        }
    }

    /// How many parts it shows, as their rectangles; for the control channel's tests.
    pub fn rects(&self) -> Vec<[i32; 4]> {
        if self
            .drawn_for
            .is_none_or(|(document, _)| document != self.current_document())
        {
            return Vec::new();
        }
        self.drawn.iter().map(|_| [0; 4]).collect()
    }

    /// Has Illustrator draw the overlay again, which it may do right away.
    pub fn invalidate(&self) {
        let Some(view) = self.view() else {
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

    /// Draws what's shown, for Illustrator's draw message, through the view as it is now, so it
    /// follows the view before the draw handlers draw for it again.
    pub fn draw(&self, message: &sdk::AIAnnotatorMessage) {
        // Never what was drawn for another document:
        if self
            .drawn_for
            .is_none_or(|(document, _)| document != self.current_document())
        {
            return;
        }
        let Some(view) = self.view() else {
            return;
        };
        // What was drawn for another zoom shows only once drawn again, as what the draw handlers
        // draw in the view's points would show scaled:
        if self.drawn_for.is_some_and(|(_, drawn)| {
            let scale = |m: [f64; 6]| (m[0] * m[3] - m[1] * m[2]).abs();
            (scale(drawn.matrix) - scale(view.matrix)).abs() > 1e-9 * scale(view.matrix)
        }) {
            return;
        }
        let drawer_suite = self.drawer.suite;
        let [a, b, c, d, tx, ty] = view.matrix;
        let mut port = None;
        let release_port = |port: &mut Option<*mut sdk::AIAGMPort>| {
            if let Some(mut taken) = port.take().filter(|port| !port.is_null())
                && let Some(release) = drawer_suite.ReleaseAGMPort
            {
                // SAFETY: the port GetAGMPort gave.
                unsafe { release(&mut taken) };
            }
        };
        let draw_suite = self.draw_art.suite;
        let draw_art = |port: &mut Option<*mut sdk::AIAGMPort>, art, flags: u32| {
            let port = *port.get_or_insert_with(|| {
                drawer_suite.GetAGMPort.map_or(std::ptr::null_mut(), |get| {
                    // SAFETY: the drawer of this draw message.
                    unsafe { get(message.drawer) }
                })
            });
            if port.is_null() {
                return;
            }
            let mut data = sdk::AIDrawArtData {
                version: sdk::kAIDrawArtSuiteVersion as i16,
                flags: flags as _,
                type_: sdk::AIDrawArtOutputTypeValue_kAIDrawArtAGMPortOutput as _,
                // The view's transform, which DrawArt takes with Illustrator's y up:
                matrix: sdk::AIRealMatrix { a, b, c, d, tx, ty },
                art,
                destClipRect: sdk::AIRealRect {
                    left: 0.0,
                    top: 0.0,
                    right: view.width,
                    bottom: view.height,
                },
                greekThreshold: -1.0,
                ..Default::default()
            };
            data.output.port = sdk::AIDrawArtAGMPort {
                port,
                portBounds: sdk::AIRect {
                    left: 0,
                    top: 0,
                    right: view.width as i32,
                    bottom: view.height as i32,
                },
            };
            let options = sdk::AIColorConvertOptions {
                purpose: sdk::AIColorConvertOptions_Purpose_kForPreview,
            };
            let error = call!(draw_suite.DrawArt(&mut data, &options));
            if error != 0 {
                crate::log::line(&format!(
                    "Overlay: drawing failed: {}",
                    crate::suites::error_name(error)
                ));
            }
        };
        // In colour, not as outlines:
        let preview = sdk::AIDrawArtFlagsValue_kAIDrawArtPreviewMask as u32;
        for drawn in &self.drawn {
            match drawn {
                Drawn::Art(art) => draw_art(&mut port, *art, preview),
                Drawn::Png { png, rect } => {
                    call!(drawer_suite.DrawPNGImageCenteredUnscaled(
                        message.drawer,
                        png.as_ptr(),
                        png.len() as u32,
                        rect
                    ));
                }
            }
        }
        release_port(&mut port);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.clear();
        if let Some((_, dictionary)) = self.dictionary.take() {
            let dictionary_suite = self.suites.dictionary;
            call!(dictionary_suite.Release(dictionary));
        }
    }
}

fn entry_key(suites: &Suites, index: usize) -> sdk::AIDictKey {
    let name = std::ffi::CString::new(format!("overlay{index}")).unwrap_or_default();
    let dictionary_suite = suites.dictionary;
    dictionary_suite.Key.map_or(std::ptr::null_mut(), |key| {
        // SAFETY: the suite's function, with a NUL-terminated name.
        unsafe { key(name.as_ptr()) }
    })
}

/// A colour of a recording, as Illustrator's RGB.
fn rgb(color: &[f32; 4]) -> sdk::AIColor {
    let mut ai = sdk::AIColor {
        kind: sdk::AIColorTag_kThreeColor,
        ..Default::default()
    };
    ai.c.rgb = sdk::AIThreeColorStyle {
        red: f64::from(color[0]),
        green: f64::from(color[1]),
        blue: f64::from(color[2]),
    };
    ai
}

/// The subpaths of `path` as Illustrator's segments, in artwork coordinates, each with whether
/// it's closed.
fn subpaths(
    path: &BezPath,
    to_artwork: &impl Fn(Point) -> sdk::AIRealPoint,
) -> Vec<(Vec<sdk::AIPathSegment>, bool)> {
    let corner = |p: sdk::AIRealPoint| sdk::AIPathSegment {
        p,
        in_: p,
        out: p,
        corner: 0,
    };
    let mut subpaths = Vec::new();
    let mut segments: Vec<sdk::AIPathSegment> = Vec::new();
    let mut finish = |segments: &mut Vec<sdk::AIPathSegment>, closed: bool| {
        if closed && segments.len() > 1 {
            // A last point on the first merges into it, with its handle:
            let (first, last) = (segments[0], segments[segments.len() - 1]);
            if (first.p.h - last.p.h).abs() < 1e-9 && (first.p.v - last.p.v).abs() < 1e-9 {
                segments[0].in_ = last.in_;
                segments.pop();
            }
        }
        if !segments.is_empty() {
            subpaths.push((std::mem::take(segments), closed));
        }
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => {
                finish(&mut segments, false);
                segments.push(corner(to_artwork(p)));
            }
            PathEl::LineTo(p) => segments.push(corner(to_artwork(p))),
            PathEl::CurveTo(c1, c2, p) => {
                if let Some(last) = segments.last_mut() {
                    last.out = to_artwork(c1);
                }
                let mut segment = corner(to_artwork(p));
                segment.in_ = to_artwork(c2);
                segments.push(segment);
            }
            PathEl::QuadTo(c, p) => {
                // Recordings convert quadratics; as a cubic, in case:
                let start = segments.last().map(|s| s.p);
                let (c, p) = (to_artwork(c), to_artwork(p));
                if let Some(start) = start {
                    let two_thirds = |a: sdk::AIRealPoint, b: sdk::AIRealPoint| sdk::AIRealPoint {
                        h: a.h + (b.h - a.h) * 2.0 / 3.0,
                        v: a.v + (b.v - a.v) * 2.0 / 3.0,
                    };
                    if let Some(last) = segments.last_mut() {
                        last.out = two_thirds(start, c);
                    }
                    let mut segment = corner(p);
                    segment.in_ = two_thirds(p, c);
                    segments.push(segment);
                }
            }
            PathEl::ClosePath => finish(&mut segments, true),
        }
    }
    finish(&mut segments, false);
    subpaths
}

/// Straight RGBA pixels as a PNG, uncompressed, as it's drawn once.
fn encode(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let mut png = Vec::with_capacity(rgba.len() + 1024);
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::NoCompression);
    encoder.set_filter(png::Filter::NoFilter);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}
