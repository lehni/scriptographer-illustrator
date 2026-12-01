//! Text frames as Paper.js text items: point text is a `PointText`, area text an `AreaText` and
//! text on a path a `PathText`, with its matrix, its text path, and its runs with their character
//! styles, in the form of `exportJSON()`. Read and written through Illustrator's text engine,
//! whose suites the bridge acquires when it first meets text, so Illustrator without them still
//! loads the plug-in.

use std::cell::RefCell;
use std::collections::HashMap;

use illustrator_sdk as sdk;
use scriptographer_runtime::overlay::kurbo::{CubicBez, ParamCurve, ParamCurveArclen, Point, Vec2};
use serde_json::{Map, Value as Json, json};

use crate::suites::{OptionalSuite, Suites, call, check};

/// A text engine suite's function, which returns its own error (`ATEErr`), as the SDK's.
macro_rules! ate {
    ($suite:ident . $function:ident ($($arg:expr),* $(,)?)) => {
        match $suite.$function {
            // SAFETY: the suites come from Illustrator, and the callers pass what the SDK asks.
            Some(function) => (unsafe { function($($arg),*) }) as sdk::ASErr,
            None => crate::suites::MISSING,
        }
    };
}

/// A text engine suite's `Release` of a reference.
macro_rules! release {
    ($suite:ident . $function:ident ($($arg:expr),* $(,)?)) => {
        if let Some(function) = $suite.$function {
            // SAFETY: the suites come from Illustrator, and the callers pass a reference they hold.
            unsafe { function($($arg),*) }
        }
    };
}

/// The suites text needs.
struct TextSuites {
    /// The plug-in's suites, for the colours.
    suites: Suites,
    frame: OptionalSuite<sdk::AITextFrameSuite>,
    ate_frame: OptionalSuite<sdk::ATE_TextFrameSuite>,
    range: OptionalSuite<sdk::ATE_TextRangeSuite>,
    runs: OptionalSuite<sdk::ATE_TextRunsIteratorSuite>,
    chars: OptionalSuite<sdk::ATE_CharFeaturesSuite>,
    paras: OptionalSuite<sdk::ATE_ParaFeatures1Suite>,
    story: OptionalSuite<sdk::ATE_StorySuite>,
    frames: OptionalSuite<sdk::ATE_TextFramesIteratorSuite>,
    font: OptionalSuite<sdk::ATE_FontSuite>,
    paint: OptionalSuite<sdk::ATE_ApplicationPaintSuite>,
    ai_paint: OptionalSuite<sdk::AIATEPaintSuite>,
    ai_font: OptionalSuite<sdk::AIFontSuite>,
    transform: OptionalSuite<sdk::AITransformArtSuite>,
    /// The fonts found for families, weights and slants, as finding one goes through them all.
    fonts: RefCell<HashMap<(String, u16, String), sdk::AIFontKey>>,
}

thread_local! {
    /// Acquired when first needed, kept until the plug-in shuts down ([`release`]).
    static TEXT: RefCell<Option<Option<TextSuites>>> = const { RefCell::new(None) };
}

impl TextSuites {
    fn acquire(suites: Suites) -> Option<Self> {
        let basic = suites.basic;
        Some(Self {
            suites,
            frame: OptionalSuite::acquire(
                basic,
                sdk::kAITextFrameSuite,
                sdk::kAITextFrameSuiteVersion,
            )?,
            ate_frame: OptionalSuite::acquire(
                basic,
                sdk::kTextFrameSuite,
                sdk::kTextFrameSuiteVersion,
            )?,
            range: OptionalSuite::acquire(
                basic,
                sdk::kTextRangeSuite,
                sdk::kTextRangeSuiteVersion,
            )?,
            runs: OptionalSuite::acquire(
                basic,
                sdk::kTextRunsIteratorSuite,
                sdk::kTextRunsIteratorSuiteVersion,
            )?,
            chars: OptionalSuite::acquire(
                basic,
                sdk::kCharFeaturesSuite,
                sdk::kCharFeaturesSuiteVersion,
            )?,
            paras: OptionalSuite::acquire(
                basic,
                sdk::kParaFeaturesSuite,
                sdk::kParaFeaturesSuiteVersion101,
            )?,
            story: OptionalSuite::acquire(basic, sdk::kStorySuite, sdk::kStorySuiteVersion)?,
            frames: OptionalSuite::acquire(
                basic,
                sdk::kTextFramesIteratorSuite,
                sdk::kTextFramesIteratorSuiteVersion,
            )?,
            font: OptionalSuite::acquire(basic, sdk::kFontSuite, sdk::kFontSuiteVersion)?,
            paint: OptionalSuite::acquire(
                basic,
                sdk::kApplicationPaintSuite,
                sdk::kApplicationPaintSuiteVersion,
            )?,
            ai_paint: OptionalSuite::acquire(
                basic,
                sdk::kAIATEPaintSuite,
                sdk::kAIATEPaintSuiteVersion,
            )?,
            ai_font: OptionalSuite::acquire(basic, sdk::kAIFontSuite, sdk::kAIFontSuiteVersion)?,
            transform: OptionalSuite::acquire(
                basic,
                sdk::kAITransformArtSuite,
                sdk::kAITransformArtSuiteVersion,
            )?,
            fonts: RefCell::new(HashMap::new()),
        })
    }
}

/// Runs `f` with the text suites; none when Illustrator lacks one.
fn with<R>(suites: &Suites, f: impl FnOnce(&TextSuites) -> R) -> Option<R> {
    TEXT.with_borrow_mut(|text| {
        text.get_or_insert_with(|| TextSuites::acquire(*suites))
            .as_ref()
            .map(f)
    })
}

/// Releases the text suites, as the plug-in shuts down.
pub fn release() {
    TEXT.with_borrow_mut(|text| *text = None);
}

/// The Paper.js class of the text frame `art`, as its index into the bridge's type names.
pub fn kind(suites: &Suites, art: sdk::AIArtHandle) -> Option<u8> {
    with(suites, |text| {
        let frame_suite = text.frame.suite;
        let mut kind = sdk::AITextType_kUnknownTextType;
        check(call!(frame_suite.GetType(art, &mut kind))).ok()?;
        match kind {
            sdk::AITextType_kPointTextType => Some(super::read::POINT_TEXT),
            sdk::AITextType_kInPathTextType => Some(super::read::AREA_TEXT),
            sdk::AITextType_kOnPathTextType => Some(super::read::PATH_TEXT),
            _ => None,
        }
    })
    .flatten()
}

/// The text frame `art` as Paper.js JSON's properties: its matrix, its text path, and its runs.
pub fn properties(
    suites: &Suites,
    art: sdk::AIArtHandle,
    kind: u8,
) -> Result<Map<String, Json>, sdk::ASErr> {
    with(suites, |text| text.properties(suites, art, kind)).unwrap_or(Err(crate::suites::MISSING))
}

/// The frames of the story the text frame `art` is in, in order, when it's linked with others.
pub fn linked_frames(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Result<Option<Vec<sdk::AIArtHandle>>, sdk::ASErr> {
    with(suites, |text| text.linked_frames(art)).unwrap_or(Err(crate::suites::MISSING))
}

/// The story of the text frame `art` as the properties Paper.js gives a story's items: its runs.
pub fn story(suites: &Suites, art: sdk::AIArtHandle) -> Result<Json, sdk::ASErr> {
    with(suites, |text| {
        let range_suite = text.range.suite;
        let range = text.story_range(art)?;
        let read = text.runs(range).and_then(|runs| {
            let paragraphs = text.paragraphs(range, &runs)?;
            Ok((runs, paragraphs))
        });
        release!(range_suite.Release(range));
        let (runs, paragraphs) = read?;
        let mut story = json!({ "runs": runs });
        if let Some(paragraphs) = paragraphs {
            story["paragraphs"] = Json::Array(paragraphs);
        }
        Ok(story)
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

impl TextSuites {
    fn linked_frames(
        &self,
        art: sdk::AIArtHandle,
    ) -> Result<Option<Vec<sdk::AIArtHandle>>, sdk::ASErr> {
        let (frame_suite, ate_frame, story_suite, frames_suite) = (
            self.frame.suite,
            self.ate_frame.suite,
            self.story.suite,
            self.frames.suite,
        );
        let mut linked = 0;
        check(call!(frame_suite.PartOfLinkedText(art, &mut linked)))?;
        if linked == 0 {
            return Ok(None);
        }
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let mut story = std::ptr::null_mut();
        let got = check(ate!(ate_frame.GetStory(frame, &mut story)));
        release!(ate_frame.Release(frame));
        got?;
        let mut iterator = std::ptr::null_mut();
        let got = check(ate!(
            story_suite.GetTextFramesIterator(story, &mut iterator)
        ));
        release!(story_suite.Release(story));
        got?;
        let mut arts = Vec::new();
        loop {
            let mut more = 0;
            if ate!(frames_suite.IsNotDone(iterator, &mut more)) != 0 || more == 0 {
                break;
            }
            let mut frame = std::ptr::null_mut();
            if ate!(frames_suite.Item(iterator, &mut frame)) == 0 {
                let mut art = std::ptr::null_mut();
                if call!(frame_suite.GetAITextFrame(frame, &mut art)) == 0 {
                    arts.push(art);
                }
                release!(ate_frame.Release(frame));
            }
            ate!(frames_suite.Next(iterator));
        }
        release!(frames_suite.Release(iterator));
        Ok(Some(arts))
    }

    fn properties(
        &self,
        suites: &Suites,
        art: sdk::AIArtHandle,
        kind: u8,
    ) -> Result<Map<String, Json>, sdk::ASErr> {
        let (frame_suite, ate_frame, range_suite) =
            (self.frame.suite, self.ate_frame.suite, self.range.suite);
        let mut props = Map::new();
        // Text keeps its matrix, as Paper.js's does; Paper.js's y is Illustrator's, negated:
        props.insert("applyMatrix".into(), json!(false));
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let mut m = sdk::ATETextDOM_FloatMatrix {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        };
        let got = ate!(ate_frame.GetMatrix(frame, &mut m));
        release!(ate_frame.Release(frame));
        check(got)?;
        props.insert("matrix".into(), json!([m.a, -m.b, -m.c, m.d, m.tx, -m.ty]));
        if kind == super::read::AREA_TEXT {
            self.read_layout(art, &mut props)?;
        }
        if kind != super::read::POINT_TEXT {
            let mut path = std::ptr::null_mut();
            check(call!(frame_suite.GetPathObject(art, &mut path)))?;
            let geometry = super::read::path_geometry(suites, path)?;
            if kind == super::read::PATH_TEXT {
                self.read_path_range(art, &geometry, &mut props)?;
            }
            props.insert("textPath".into(), json!(["Path", geometry]));
        }
        let mut range = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextRange(art, &mut range)))?;
        let runs = self.runs(range).and_then(|runs| {
            let paragraphs = self.paragraphs(range, &runs)?;
            Ok((runs, paragraphs))
        });
        release!(range_suite.Release(range));
        let (runs, paragraphs) = runs?;
        props.insert("runs".into(), Json::Array(runs));
        if let Some(paragraphs) = paragraphs {
            props.insert("paragraphs".into(), Json::Array(paragraphs));
        }
        Ok(props)
    }

    /// The paragraph styles of `range`, whose `runs` give its content: one for each paragraph,
    /// with the properties that aren't Paper.js's defaults; none when no paragraph has any.
    fn paragraphs(
        &self,
        range: sdk::ATE_TextRangeRef,
        runs: &[Json],
    ) -> Result<Option<Vec<Json>>, sdk::ASErr> {
        let (range_suite, paras) = (self.range.suite, self.paras.suite);
        let content: String = runs
            .iter()
            .filter_map(|run| run["content"].as_str())
            .collect();
        let mut start = 0;
        let mut paragraphs = Vec::new();
        for paragraph in content.split('\n') {
            let end = start + paragraph.encode_utf16().count() as i32;
            let mut part = std::ptr::null_mut();
            check(ate!(range_suite.Clone(range, &mut part)))?;
            let mut features = std::ptr::null_mut();
            // An empty paragraph's style is its line break's:
            let read = check(ate!(range_suite.SetRange(part, start, end.max(start + 1))))
                .and_then(|()| check(ate!(range_suite.GetUniqueParaFeatures(part, &mut features))))
                .map(|()| self.paragraph_properties(features));
            if !features.is_null() {
                release!(paras.Release(features));
            }
            release!(range_suite.Release(part));
            paragraphs.push(Json::Object(read?));
            start = end + 1;
        }
        Ok(paragraphs
            .iter()
            .any(|paragraph| paragraph.as_object().is_some_and(|props| !props.is_empty()))
            .then_some(paragraphs))
    }

    /// The paragraph properties of `features` that aren't Paper.js's defaults.
    fn paragraph_properties(&self, features: sdk::ATE_ParaFeaturesRef) -> Map<String, Json> {
        let paras = self.paras.suite;
        let mut props = Map::new();
        let (mut set, mut justification) = (0, 0);
        if ate!(paras.GetJustification(features, &mut set, &mut justification)) == 0 && set != 0 {
            let (main, last) = match justification {
                sdk::ATE_ParagraphJustification_kRightJustify => (Some("right"), None),
                sdk::ATE_ParagraphJustification_kCenterJustify => (Some("center"), None),
                sdk::ATE_ParagraphJustification_kFullJustifyLastLineLeft => (Some("justify"), None),
                sdk::ATE_ParagraphJustification_kFullJustifyLastLineRight => {
                    (Some("justify"), Some("right"))
                }
                sdk::ATE_ParagraphJustification_kFullJustifyLastLineCenter => {
                    (Some("justify"), Some("center"))
                }
                sdk::ATE_ParagraphJustification_kFullJustifyLastLineFull => {
                    (Some("justify"), Some("justify"))
                }
                _ => (None, None),
            };
            if let Some(main) = main {
                props.insert("justification".into(), json!(main));
            }
            if let Some(last) = last {
                props.insert("justificationLast".into(), json!(last));
            }
        }
        let mut number = |key: &str,
                          get: Option<
            unsafe extern "C" fn(
                sdk::ATE_ParaFeaturesRef,
                *mut sdk::ATE_ATEBool8,
                *mut f32,
            ) -> sdk::ATE_ATEErr,
        >| {
            let (mut set, mut value) = (0, 0.0);
            if let Some(get) = get
                // SAFETY: the suite comes from Illustrator, with buffers for what it returns.
                && unsafe { get(features, &mut set, &mut value) } == 0
                && set != 0
                && value != 0.0
            {
                props.insert(key.into(), json!(value));
            }
        };
        number("indentStart", paras.GetStartIndent);
        number("indentEnd", paras.GetEndIndent);
        number("indentFirstLine", paras.GetFirstLineIndent);
        number("spaceBefore", paras.GetSpaceBefore);
        number("spaceAfter", paras.GetSpaceAfter);
        let (mut set, mut hyphenate) = (0, 0);
        if ate!(paras.GetAutoHyphenate(features, &mut set, &mut hyphenate)) == 0
            && set != 0
            && hyphenate != 0
        {
            props.insert("hyphenation".into(), json!("auto"));
        }
        props
    }

    /// Where the text on a path `art` runs along its path of `geometry` (Paper.js's segments),
    /// as Paper.js's `startOffset` and `endOffset`, lengths along it, and the spacing of its
    /// letters; those that aren't Paper.js's defaults.
    fn read_path_range(
        &self,
        art: sdk::AIArtHandle,
        geometry: &Map<String, Json>,
        props: &mut Map<String, Json>,
    ) -> Result<(), sdk::ASErr> {
        let (frame_suite, ate_frame) = (self.frame.suite, self.ate_frame.suite);
        let (mut start, mut end) = (0.0, 0.0);
        check(call!(
            frame_suite.GetOnPathTextTRange(art, &mut start, &mut end)
        ))?;
        let curves = curves(geometry);
        // Illustrator's T: a curve's index and where on it, as a length from the path's start:
        let length_at = |t: f64| {
            let index = (t.floor().max(0.0) as usize).min(curves.len().saturating_sub(1));
            let before: f64 = curves[..index].iter().map(|curve| curve.arclen(1e-3)).sum();
            curves.get(index).map_or(before, |curve| {
                before
                    + curve
                        .subsegment(0.0..(t - index as f64).clamp(0.0, 1.0))
                        .arclen(1e-3)
            })
        };
        // Illustrator's default end is a hundredth of a curve short of the path's:
        if start > 1e-3 {
            props.insert("startOffset".into(), json!(length_at(start)));
        }
        if end < curves.len() as f64 - 0.02 {
            props.insert("endOffset".into(), json!(length_at(end)));
        }
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let mut spacing = 0.0;
        let got = ate!(ate_frame.GetSpacing(frame, &mut spacing));
        release!(ate_frame.Release(frame));
        check(got)?;
        if spacing != 0.0 {
            props.insert("spacing".into(), json!(spacing));
        }
        Ok(())
    }

    /// The layout of the area text `art`, those of its properties that aren't Paper.js's defaults.
    fn read_layout(
        &self,
        art: sdk::AIArtHandle,
        props: &mut Map<String, Json>,
    ) -> Result<(), sdk::ASErr> {
        let (frame_suite, ate_frame) = (self.frame.suite, self.ate_frame.suite);
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let (mut columns, mut rows, mut gutter, mut inset, mut align) =
            (1, 1, 18.0, 0.0, sdk::ATE_FrameAlignment_kTopAlignment);
        let read = check(ate!(ate_frame.GetColumnCount(frame, &mut columns)))
            .and_then(|()| check(ate!(ate_frame.GetRowCount(frame, &mut rows))))
            .and_then(|()| check(ate!(ate_frame.GetColumnGutter(frame, &mut gutter))))
            .and_then(|()| check(ate!(ate_frame.GetSpacing(frame, &mut inset))))
            .and_then(|()| check(ate!(ate_frame.GetFrameAlignment(frame, &mut align))));
        release!(ate_frame.Release(frame));
        read?;
        if columns != 1 {
            props.insert("columns".into(), json!(columns));
        }
        if rows != 1 {
            props.insert("rows".into(), json!(rows));
        }
        if (gutter - 18.0).abs() > f32::EPSILON {
            props.insert("gutter".into(), json!(gutter));
        }
        if inset != 0.0 {
            props.insert("inset".into(), json!(inset));
        }
        let align = match align {
            sdk::ATE_FrameAlignment_kCenterAlignment => Some("center"),
            sdk::ATE_FrameAlignment_kBottomAlignment => Some("bottom"),
            sdk::ATE_FrameAlignment_kJustifyAlignment => Some("justify"),
            _ => None,
        };
        if let Some(align) = align {
            props.insert("verticalAlign".into(), json!(align));
        }
        Ok(())
    }

    /// The runs of `range`, each its content and its character style.
    fn runs(&self, range: sdk::ATE_TextRangeRef) -> Result<Vec<Json>, sdk::ASErr> {
        let (range_suite, runs_suite) = (self.range.suite, self.runs.suite);
        let mut iterator = std::ptr::null_mut();
        check(ate!(range_suite.GetTextRunsIterator(range, &mut iterator)))?;
        let mut runs = Vec::new();
        let mut result = Ok(());
        loop {
            let mut more = 0;
            if ate!(runs_suite.IsNotDone(iterator, &mut more)) != 0 || more == 0 {
                break;
            }
            let mut run = std::ptr::null_mut();
            if let Err(error) = check(ate!(runs_suite.Item(iterator, &mut run))) {
                result = Err(error);
                break;
            }
            let json = self.run(run);
            release!(range_suite.Release(run));
            match json {
                Ok(json) => runs.push(json),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
            ate!(runs_suite.Next(iterator));
        }
        release!(runs_suite.Release(iterator));
        result.map(|()| runs)
    }

    /// A run's content and character style.
    fn run(&self, run: sdk::ATE_TextRangeRef) -> Result<Json, sdk::ASErr> {
        let (range_suite, chars) = (self.range.suite, self.chars.suite);
        let mut size = 0;
        check(ate!(range_suite.GetSize(run, &mut size)))?;
        let mut units = vec![0u16; usize::try_from(size).unwrap_or(0) + 1];
        let mut count = 0;
        check(ate!(range_suite.GetContents_AsUnicode(
            run,
            units.as_mut_ptr(),
            units.len() as i32,
            &mut count
        )))?;
        units.truncate(usize::try_from(count).unwrap_or(0));
        // Illustrator ends paragraphs with a carriage return, Paper.js with a line feed:
        let content = String::from_utf16_lossy(&units).replace('\r', "\n");
        let mut features = std::ptr::null_mut();
        check(ate!(range_suite.GetUniqueCharFeatures(run, &mut features)))?;
        let mut props = Map::new();
        props.insert("content".into(), json!(content));
        self.char_properties(features, &mut props);
        release!(chars.Release(features));
        Ok(Json::Object(props))
    }

    /// The character properties of `features` Paper.js has, the ones that are set.
    fn char_properties(&self, features: sdk::ATE_CharFeaturesRef, props: &mut Map<String, Json>) {
        let chars = self.chars.suite;
        let mut set = 0;
        let mut font = std::ptr::null_mut();
        if ate!(chars.GetFont(features, &mut set, &mut font)) == 0 && set != 0 && !font.is_null() {
            if let Some((family, weight, slant)) = self.font_face(font) {
                props.insert("fontFamily".into(), json!(family));
                props.insert(
                    "fontWeight".into(),
                    if weight == 400 {
                        json!("normal")
                    } else {
                        json!(weight)
                    },
                );
                props.insert("fontStyle".into(), json!(slant));
            }
            let font_suite = self.font.suite;
            release!(font_suite.Release(font));
        }
        let mut size = 0.0;
        if ate!(chars.GetFontSize(features, &mut set, &mut size)) == 0 && set != 0 {
            props.insert("fontSize".into(), json!(size));
        }
        let (mut auto, mut leading) = (0, 0.0);
        if ate!(chars.GetAutoLeading(features, &mut set, &mut auto)) == 0 && set != 0 && auto != 0 {
            props.insert("lineHeight".into(), json!("auto"));
        } else if ate!(chars.GetLeading(features, &mut set, &mut leading)) == 0 && set != 0 {
            props.insert("lineHeight".into(), json!(format!("{leading}px")));
        }
        let mut tracking = 0;
        if ate!(chars.GetTracking(features, &mut set, &mut tracking)) == 0 && set != 0 {
            props.insert("letterTracking".into(), json!(tracking));
        }
        let mut shift = 0.0;
        if ate!(chars.GetBaselineShift(features, &mut set, &mut shift)) == 0 && set != 0 {
            props.insert("baselineShift".into(), json!(shift));
        }
        let mut filled = 0;
        let fill = ate!(chars.GetFill(features, &mut set, &mut filled)) == 0 && set != 0;
        if fill {
            props.insert(
                "fillColor".into(),
                if filled != 0 {
                    self.paint(features, true)
                } else {
                    Json::Null
                },
            );
        }
        let mut stroked = 0;
        if ate!(chars.GetStroke(features, &mut set, &mut stroked)) == 0 && set != 0 {
            props.insert(
                "strokeColor".into(),
                if stroked != 0 {
                    self.paint(features, false)
                } else {
                    Json::Null
                },
            );
        }
        let mut width = 0.0;
        if ate!(chars.GetLineWidth(features, &mut set, &mut width)) == 0 && set != 0 {
            props.insert("strokeWidth".into(), json!(width));
        }
    }

    /// The fill or stroke colour of `features`.
    fn paint(&self, features: sdk::ATE_CharFeaturesRef, fill: bool) -> Json {
        let (chars, paint_suite, ai_paint) =
            (self.chars.suite, self.paint.suite, self.ai_paint.suite);
        let (mut set, mut paint) = (0, std::ptr::null_mut());
        let got = if fill {
            ate!(chars.GetFillColor(features, &mut set, &mut paint))
        } else {
            ate!(chars.GetStrokeColor(features, &mut set, &mut paint))
        };
        if got != 0 || set == 0 || paint.is_null() {
            return Json::Null;
        }
        // SAFETY: a zeroed colour, which the suite fills in.
        let mut color: sdk::AIColor = unsafe { std::mem::zeroed() };
        let converted = call!(ai_paint.GetAIColor(paint, &mut color));
        release!(paint_suite.Release(paint));
        if converted == 0 {
            super::read::color(&self.suites, &color)
        } else {
            Json::Null
        }
    }

    /// A font's family, its CSS weight and its slant, from its style's name.
    fn font_face(&self, font: sdk::ATE_FontRef) -> Option<(String, u16, &'static str)> {
        let ai_font = self.ai_font.suite;
        let mut key = std::ptr::null_mut();
        check(call!(ai_font.FontKeyFromFont(font, &mut key))).ok()?;
        let family = self.family(key)?;
        let style = self.style(key).unwrap_or_default();
        let (weight, slant) = face(&style);
        Some((family, weight, slant))
    }

    fn family(&self, key: sdk::AIFontKey) -> Option<String> {
        font_name(key, self.ai_font.suite.GetFontFamilyUIName?)
    }

    fn style(&self, key: sdk::AIFontKey) -> Option<String> {
        font_name(key, self.ai_font.suite.GetFontStyleUIName?)
    }
}

/// A font's name, as `get` gives it.
fn font_name(
    key: sdk::AIFontKey,
    get: unsafe extern "C" fn(sdk::AIFontKey, *mut std::ffi::c_char, i16) -> sdk::AIErr,
) -> Option<String> {
    let mut buffer = [0 as std::ffi::c_char; 256];
    // SAFETY: the suite's function, with a buffer of the length it's given.
    (unsafe { get(key, buffer.as_mut_ptr(), buffer.len() as i16) } == 0).then(|| {
        // SAFETY: the suite wrote a NUL-terminated name into the buffer.
        unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    })
}

/// New point text, placed by `order` and `prep` as `NewArt` places art.
pub fn new_point_text(
    suites: &Suites,
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    with(suites, |text| {
        let frame_suite = text.frame.suite;
        let mut art = std::ptr::null_mut();
        check(call!(frame_suite.NewPointText(
            order,
            prep,
            sdk::AITextOrientation_kHorizontalTextOrientation,
            sdk::AIRealPoint { h: 0.0, v: 0.0 },
            &mut art
        )))?;
        Ok(art)
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// New area text (`in_path`) or text on a path, in or along `path`, which becomes the frame's
/// path, and placed above where it was.
pub fn new_path_text(
    suites: &Suites,
    path: sdk::AIArtHandle,
    in_path: bool,
) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    with(suites, |text| {
        let frame_suite = text.frame.suite;
        let (order, orient) = (
            sdk::AIPaintOrder_kPlaceAbove as i16,
            sdk::AITextOrientation_kHorizontalTextOrientation,
        );
        let mut art = std::ptr::null_mut();
        check(if in_path {
            call!(frame_suite.NewInPathText(
                order,
                path,
                orient,
                path,
                std::ptr::null_mut(),
                0,
                &mut art
            ))
        } else {
            // An end before the start is the path's end:
            call!(frame_suite.NewOnPathText(
                order,
                path,
                orient,
                path,
                0.0,
                -1.0,
                std::ptr::null_mut(),
                0,
                &mut art
            ))
        })?;
        Ok(art)
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// The path of the area text or text on a path `art`.
pub fn path_object(suites: &Suites, art: sdk::AIArtHandle) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    with(suites, |text| {
        let frame_suite = text.frame.suite;
        let mut path = std::ptr::null_mut();
        check(call!(frame_suite.GetPathObject(art, &mut path)))?;
        Ok(path)
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// Links the text frame `next` after `base`, so its story flows on into it, unless it does.
pub fn link(
    suites: &Suites,
    base: sdk::AIArtHandle,
    next: sdk::AIArtHandle,
) -> Result<(), sdk::ASErr> {
    with(suites, |text| {
        if text.same_story(base, next)? {
            return Ok(());
        }
        let frame_suite = text.frame.suite;
        check(call!(frame_suite.Link(base, next)))
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// Writes where text on a path runs, from `start` to `end` (each a segment's index and where on the
/// curve after it, Illustrator's T), and the `spacing` of its letters.
pub fn write_path_range(
    suites: &Suites,
    art: sdk::AIArtHandle,
    start: f64,
    end: f64,
    spacing: f64,
) -> Result<(), sdk::ASErr> {
    with(suites, |text| {
        let (frame_suite, ate_frame) = (text.frame.suite, text.ate_frame.suite);
        check(call!(frame_suite.SetOnPathTextTRange(art, start, end)))?;
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let written = check(ate!(ate_frame.SetSpacing(frame, spacing as f32)));
        release!(ate_frame.Release(frame));
        written
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// Writes the layout of an area text's Paper.js `props`: its `columns`, `rows`, `gutter`,
/// `inset` and `verticalAlign`.
pub fn write_layout(
    suites: &Suites,
    art: sdk::AIArtHandle,
    props: &Json,
) -> Result<(), sdk::ASErr> {
    with(suites, |text| text.write_layout(art, props)).unwrap_or(Err(crate::suites::MISSING))
}

/// Writes `content` to the text frame `art`, with the character styles of its `runs`, each as
/// `TextRange.toJSON()` gives it: its `start`, its `end`, and the style properties it sets, and
/// the paragraph styles of its `paragraphs`, given alike. The content is its story's, which flows
/// through the frames linked with it.
pub fn write_content(
    suites: &Suites,
    art: sdk::AIArtHandle,
    content: &str,
    runs: &[Json],
    paragraphs: &[Json],
) -> Result<(), sdk::ASErr> {
    with(suites, |text| {
        text.write_content(art, content, runs, paragraphs)
    })
    .unwrap_or(Err(crate::suites::MISSING))
}

/// Moves the text frame `art` to Paper.js's `matrix`.
pub fn write_matrix(
    suites: &Suites,
    art: sdk::AIArtHandle,
    matrix: [f64; 6],
) -> Result<(), sdk::ASErr> {
    with(suites, |text| text.write_matrix(art, matrix)).unwrap_or(Err(crate::suites::MISSING))
}

impl TextSuites {
    fn write_content(
        &self,
        art: sdk::AIArtHandle,
        content: &str,
        runs: &[Json],
        paragraphs: &[Json],
    ) -> Result<(), sdk::ASErr> {
        let range_suite = self.range.suite;
        let range = self.story_range(art)?;
        // Paper.js ends paragraphs with a line feed, Illustrator with a carriage return, which
        // keeps the runs' offsets:
        let units: Vec<u16> = content
            .encode_utf16()
            .map(|unit| {
                if unit == u16::from(b'\n') {
                    u16::from(b'\r')
                } else {
                    unit
                }
            })
            .collect();
        let length = i32::try_from(units.len()).map_err(|_| sdk::kSPBadParameterError)?;
        // The new text goes in before the old one goes, as removing all of a story's text brings
        // Illustrator down:
        let mut old = 0;
        let mut text = std::ptr::null_mut();
        let written = check(ate!(range_suite.GetSize(range, &mut old)))
            .and_then(|()| {
                check(ate!(range_suite.InsertAfter_AsUnicode(
                    range,
                    units.as_ptr(),
                    length
                )))
            })
            .and_then(|()| check(ate!(range_suite.Clone(range, &mut text))))
            .and_then(|()| check(ate!(range_suite.SetRange(text, 0, old))))
            .and_then(|()| check(ate!(range_suite.Remove(text))))
            .and_then(|()| check(ate!(range_suite.SetRange(text, 0, length))))
            .and_then(|()| runs.iter().try_for_each(|run| self.write_run(text, run)))
            .and_then(|()| {
                paragraphs
                    .iter()
                    .try_for_each(|paragraph| self.write_paragraph(text, paragraph))
            });
        if !text.is_null() {
            release!(range_suite.Release(text));
        }
        release!(range_suite.Release(range));
        written
    }

    /// The whole text of the story of the frame `art`.
    fn story_range(&self, art: sdk::AIArtHandle) -> Result<sdk::ATE_TextRangeRef, sdk::ASErr> {
        let (frame_suite, ate_frame, story_suite) =
            (self.frame.suite, self.ate_frame.suite, self.story.suite);
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let mut story = std::ptr::null_mut();
        let got = check(ate!(ate_frame.GetStory(frame, &mut story)));
        release!(ate_frame.Release(frame));
        got?;
        let mut range = std::ptr::null_mut();
        let got = check(ate!(
            story_suite.GetTextRange_ForThisStory(story, &mut range)
        ));
        release!(story_suite.Release(story));
        got.map(|()| range)
    }

    /// Whether the frames `a` and `b` show the same story.
    fn same_story(&self, a: sdk::AIArtHandle, b: sdk::AIArtHandle) -> Result<bool, sdk::ASErr> {
        let (frame_suite, ate_frame, story_suite) =
            (self.frame.suite, self.ate_frame.suite, self.story.suite);
        let story = |art| -> Result<sdk::ATE_StoryRef, sdk::ASErr> {
            let mut frame = std::ptr::null_mut();
            check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
            let mut story = std::ptr::null_mut();
            let got = check(ate!(ate_frame.GetStory(frame, &mut story)));
            release!(ate_frame.Release(frame));
            got.map(|()| story)
        };
        let first = story(a)?;
        let same = story(b).and_then(|second| {
            let mut equal = 0;
            let got = check(ate!(story_suite.IsEqual(first, second, &mut equal)));
            release!(story_suite.Release(second));
            got.map(|()| equal != 0)
        });
        release!(story_suite.Release(first));
        same
    }

    /// Gives the paragraphs of `text` that `paragraph` covers its paragraph style.
    fn write_paragraph(
        &self,
        text: sdk::ATE_TextRangeRef,
        paragraph: &Json,
    ) -> Result<(), sdk::ASErr> {
        let (range_suite, paras) = (self.range.suite, self.paras.suite);
        let offset = |key: &str| paragraph[key].as_f64().map(|n| n as i32);
        let (Some(start), Some(end)) = (offset("start"), offset("end")) else {
            return Ok(());
        };
        let mut range = std::ptr::null_mut();
        check(ate!(range_suite.Clone(text, &mut range)))?;
        let mut features = std::ptr::null_mut();
        let written = check(ate!(range_suite.SetRange(range, start, end)))
            .and_then(|()| check(ate!(paras.Initialize(&mut features))))
            .and_then(|()| self.write_paragraph_properties(features, paragraph))
            .and_then(|()| check(ate!(range_suite.SetLocalParaFeatures(range, features))));
        if !features.is_null() {
            release!(paras.Release(features));
        }
        release!(range_suite.Release(range));
        written
    }

    /// Sets the paragraph properties of Paper.js's `props` in `features`, those it has. Paper.js's
    /// balanced line wrap has no counterpart in Illustrator, whose lines wrap normally.
    fn write_paragraph_properties(
        &self,
        features: sdk::ATE_ParaFeaturesRef,
        props: &Json,
    ) -> Result<(), sdk::ASErr> {
        let paras = self.paras.suite;
        let side = |value: &Json| match value.as_str() {
            Some("end" | "right") => sdk::ATE_ParagraphJustification_kRightJustify,
            Some("center") => sdk::ATE_ParagraphJustification_kCenterJustify,
            _ => sdk::ATE_ParagraphJustification_kLeftJustify,
        };
        if let Some(justification) = props["justification"].as_str() {
            let value = if justification == "justify" {
                match props["justificationLast"].as_str() {
                    Some("justify") => sdk::ATE_ParagraphJustification_kFullJustifyLastLineFull,
                    Some("center") => sdk::ATE_ParagraphJustification_kFullJustifyLastLineCenter,
                    Some("end" | "right") => {
                        sdk::ATE_ParagraphJustification_kFullJustifyLastLineRight
                    }
                    _ => sdk::ATE_ParagraphJustification_kFullJustifyLastLineLeft,
                }
            } else {
                side(&props["justification"])
            };
            check(ate!(paras.SetJustification(features, value)))?;
        }
        let number = |key: &str| props[key].as_f64().map(|n| n as f32);
        if let Some(indent) = number("indentStart") {
            check(ate!(paras.SetStartIndent(features, indent)))?;
        }
        if let Some(indent) = number("indentEnd") {
            check(ate!(paras.SetEndIndent(features, indent)))?;
        }
        if let Some(indent) = number("indentFirstLine") {
            check(ate!(paras.SetFirstLineIndent(features, indent)))?;
        }
        if let Some(space) = number("spaceBefore") {
            check(ate!(paras.SetSpaceBefore(features, space)))?;
        }
        if let Some(space) = number("spaceAfter") {
            check(ate!(paras.SetSpaceAfter(features, space)))?;
        }
        if let Some(hyphenation) = props["hyphenation"].as_str() {
            check(ate!(
                paras.SetAutoHyphenate(features, u8::from(hyphenation == "auto"))
            ))?;
        }
        Ok(())
    }

    fn write_layout(&self, art: sdk::AIArtHandle, props: &Json) -> Result<(), sdk::ASErr> {
        let (frame_suite, ate_frame) = (self.frame.suite, self.ate_frame.suite);
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let count = |key: &str| props[key].as_f64().map_or(1, |n| n.max(1.0) as i32);
        let gutter = props["gutter"].as_f64().unwrap_or(18.0) as f32;
        let align = match props["verticalAlign"].as_str() {
            Some("center" | "middle") => sdk::ATE_FrameAlignment_kCenterAlignment,
            Some("bottom") => sdk::ATE_FrameAlignment_kBottomAlignment,
            Some("justify") => sdk::ATE_FrameAlignment_kJustifyAlignment,
            _ => sdk::ATE_FrameAlignment_kTopAlignment,
        };
        let written = check(ate!(ate_frame.SetColumnCount(frame, count("columns"))))
            .and_then(|()| check(ate!(ate_frame.SetRowCount(frame, count("rows")))))
            .and_then(|()| check(ate!(ate_frame.SetColumnGutter(frame, gutter))))
            .and_then(|()| check(ate!(ate_frame.SetRowGutter(frame, gutter))))
            .and_then(|()| {
                let inset = props["inset"].as_f64().unwrap_or(0.0) as f32;
                check(ate!(ate_frame.SetSpacing(frame, inset)))
            })
            .and_then(|()| check(ate!(ate_frame.SetFrameAlignment(frame, align))));
        release!(ate_frame.Release(frame));
        written
    }

    /// Gives the part of `text` that `run` covers its character style.
    fn write_run(&self, text: sdk::ATE_TextRangeRef, run: &Json) -> Result<(), sdk::ASErr> {
        let (range_suite, chars) = (self.range.suite, self.chars.suite);
        let offset = |key: &str| run[key].as_f64().map(|n| n as i32);
        let (Some(start), Some(end)) = (offset("start"), offset("end")) else {
            return Ok(());
        };
        if start >= end {
            return Ok(());
        }
        let mut range = std::ptr::null_mut();
        check(ate!(range_suite.Clone(text, &mut range)))?;
        let mut features = std::ptr::null_mut();
        let written = check(ate!(range_suite.SetRange(range, start, end)))
            .and_then(|()| check(ate!(chars.Initialize(&mut features))))
            .and_then(|()| self.write_char_properties(features, run))
            .and_then(|()| check(ate!(range_suite.SetLocalCharFeatures(range, features))));
        if !features.is_null() {
            release!(chars.Release(features));
        }
        release!(range_suite.Release(range));
        written
    }

    /// Sets the character properties of Paper.js's `props` in `features`, those that it has:
    /// the others stay Illustrator's defaults.
    fn write_char_properties(
        &self,
        features: sdk::ATE_CharFeaturesRef,
        props: &Json,
    ) -> Result<(), sdk::ASErr> {
        let chars = self.chars.suite;
        if let Some(family) = props["fontFamily"].as_str() {
            let weight = match &props["fontWeight"] {
                Json::Number(weight) => weight.as_u64().map_or(400, |w| w as u16),
                Json::String(weight) if weight == "bold" => 700,
                _ => 400,
            };
            let slant = props["fontStyle"].as_str().unwrap_or("normal");
            // A font from its key is Illustrator's, not the caller's to release:
            if let Some(font) = self.find_font(family, weight, slant) {
                check(ate!(chars.SetFont(features, font)))?;
            }
        }
        let size = props["fontSize"].as_f64();
        if let Some(size) = size {
            check(ate!(chars.SetFontSize(features, size as f32)))?;
        }
        // CSS's line heights: `auto` or `normal`, a length in pixels, or a factor of the size:
        let leading = match &props["lineHeight"] {
            Json::String(height) if height == "auto" || height == "normal" => Some(None),
            Json::String(height) => height
                .strip_suffix("px")
                .and_then(|height| height.trim().parse::<f64>().ok())
                .map(Some),
            Json::Number(factor) => factor
                .as_f64()
                .map(|factor| Some(factor * size.unwrap_or(12.0))),
            _ => None,
        };
        if let Some(leading) = leading {
            check(ate!(
                chars.SetAutoLeading(features, leading.is_none() as u8)
            ))?;
            if let Some(leading) = leading {
                check(ate!(chars.SetLeading(features, leading as f32)))?;
            }
        }
        if let Some(tracking) = props["letterTracking"].as_f64() {
            check(ate!(chars.SetTracking(features, tracking.round() as i32)))?;
        }
        if let Some(shift) = props["baselineShift"].as_f64() {
            check(ate!(chars.SetBaselineShift(features, shift as f32)))?;
        }
        for fill in [true, false] {
            let key = if fill { "fillColor" } else { "strokeColor" };
            if props.get(key).is_some() {
                self.write_paint(
                    features,
                    fill,
                    super::write::color(&self.suites, &props[key]),
                )?;
            }
        }
        if let Some(width) = props["strokeWidth"].as_f64() {
            check(ate!(chars.SetLineWidth(features, width as f32)))?;
        }
        Ok(())
    }

    /// Fills or strokes `features` with `color`, or not without one.
    fn write_paint(
        &self,
        features: sdk::ATE_CharFeaturesRef,
        fill: bool,
        color: Option<sdk::AIColor>,
    ) -> Result<(), sdk::ASErr> {
        let (chars, paint_suite, ai_paint) =
            (self.chars.suite, self.paint.suite, self.ai_paint.suite);
        let painted = u8::from(color.is_some());
        check(if fill {
            ate!(chars.SetFill(features, painted))
        } else {
            ate!(chars.SetStroke(features, painted))
        })?;
        let Some(color) = color else {
            return Ok(());
        };
        let mut paint = std::ptr::null_mut();
        check(call!(
            ai_paint.CreateATEApplicationPaint(&color, &mut paint)
        ))?;
        let written = check(if fill {
            ate!(chars.SetFillColor(features, paint))
        } else {
            ate!(chars.SetStrokeColor(features, paint))
        });
        release!(paint_suite.Release(paint));
        written
    }

    /// The font of `family` whose style comes closest to `weight` and `slant`.
    fn find_font(&self, family: &str, weight: u16, slant: &str) -> Option<sdk::ATE_FontRef> {
        let id = (family.to_lowercase(), weight, slant.to_owned());
        let cached = self.fonts.borrow().get(&id).copied();
        let key = match cached {
            Some(key) => key,
            None => {
                let key = self.font_key(&id.0, weight, slant)?;
                self.fonts.borrow_mut().insert(id, key);
                key
            }
        };
        let ai_font = self.ai_font.suite;
        let mut font = std::ptr::null_mut();
        check(call!(ai_font.FontFromFontKey(key, &mut font))).ok()?;
        Some(font)
    }

    fn font_key(&self, family: &str, weight: u16, slant: &str) -> Option<sdk::AIFontKey> {
        let ai_font = self.ai_font.suite;
        let mut count = 0;
        check(call!(ai_font.CountTypefaces(&mut count))).ok()?;
        for index in 0..count {
            let mut typeface = std::ptr::null_mut();
            let mut styles = 0;
            if call!(ai_font.IndexTypefaceList(index, &mut typeface)) != 0
                || call!(ai_font.CountTypefaceStyles(typeface, &mut styles)) != 0
            {
                continue;
            }
            let style = |index| {
                let mut key = std::ptr::null_mut();
                (call!(ai_font.IndexTypefaceStyleList(typeface, index, &mut key)) == 0)
                    .then_some(key)
            };
            if !style(0)
                .and_then(|key| self.family(key))
                .is_some_and(|name| name.to_lowercase() == family)
            {
                continue;
            }
            // The closest weight, of the slant asked for first:
            return (0..styles).filter_map(style).min_by_key(|&key| {
                let (w, s) = face(&self.style(key).unwrap_or_default());
                (s != slant, w.abs_diff(weight))
            });
        }
        None
    }

    fn write_matrix(&self, art: sdk::AIArtHandle, matrix: [f64; 6]) -> Result<(), sdk::ASErr> {
        let (frame_suite, ate_frame, transform) =
            (self.frame.suite, self.ate_frame.suite, self.transform.suite);
        let mut frame = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextFrame(art, &mut frame)))?;
        let mut m = sdk::ATETextDOM_FloatMatrix::default();
        let got = ate!(ate_frame.GetMatrix(frame, &mut m));
        release!(ate_frame.Release(frame));
        check(got)?;
        // Paper.js's y is Illustrator's, negated:
        let [a, b, c, d, tx, ty] = matrix;
        let target = [a, -b, -c, d, tx, -ty];
        let current = [m.a, m.b, m.c, m.d, m.tx, m.ty].map(f64::from);
        let Some(inverse) = invert(current) else {
            return Err(sdk::kSPBadParameterError);
        };
        let [a, b, c, d, tx, ty] = concat(target, inverse);
        if [a - 1.0, b, c, d - 1.0, tx, ty]
            .iter()
            .all(|n| n.abs() < 1e-9)
        {
            return Ok(());
        }
        let mut by = sdk::AIRealMatrix { a, b, c, d, tx, ty };
        check(call!(transform.TransformArt(
            art,
            &mut by,
            1.0,
            sdk::AITransformArtOptions_kTransformObjects as i32
        )))
    }
}

/// `m` inverted, as `[a, b, c, d, tx, ty]` with `x' = a x + c y + tx`.
fn invert([a, b, c, d, tx, ty]: [f64; 6]) -> Option<[f64; 6]> {
    let det = a * d - b * c;
    (det.abs() > 1e-12).then(|| {
        [
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * ty - d * tx) / det,
            (b * tx - a * ty) / det,
        ]
    })
}

/// `q`, then `p`.
fn concat(p: [f64; 6], q: [f64; 6]) -> [f64; 6] {
    [
        p[0] * q[0] + p[2] * q[1],
        p[1] * q[0] + p[3] * q[1],
        p[0] * q[2] + p[2] * q[3],
        p[1] * q[2] + p[3] * q[3],
        p[0] * q[4] + p[2] * q[5] + p[4],
        p[1] * q[4] + p[3] * q[5] + p[5],
    ]
}

/// A style's CSS weight and slant, from its name: "Bold Italic" is 700 and italic.
fn face(style: &str) -> (u16, &'static str) {
    let style = style.to_lowercase().replace([' ', '-'], "");
    const WEIGHTS: [(&str, u16); 12] = [
        ("extralight", 200),
        ("ultralight", 200),
        ("semibold", 600),
        ("demibold", 600),
        ("extrabold", 800),
        ("ultrabold", 800),
        ("thin", 100),
        ("light", 300),
        ("medium", 500),
        ("bold", 700),
        ("black", 900),
        ("heavy", 900),
    ];
    let weight = WEIGHTS
        .iter()
        .find(|(name, _)| style.contains(name))
        .map_or(400, |(_, weight)| *weight);
    let slant = if style.contains("italic") {
        "italic"
    } else if style.contains("oblique") {
        "oblique"
    } else {
        "normal"
    };
    (weight, slant)
}

/// The curves of a path of Paper.js's `geometry` (`segments`, each a point or a point with its
/// handles, relative, and `closed`).
fn curves(geometry: &Map<String, Json>) -> Vec<CubicBez> {
    let point = |json: &Json| Some(Point::new(json.get(0)?.as_f64()?, json.get(1)?.as_f64()?));
    let segments: Vec<(Point, Vec2, Vec2)> = (geometry.get("segments").and_then(Json::as_array))
        .into_iter()
        .flatten()
        .filter_map(|segment| {
            if segment.get(0)?.is_number() {
                return Some((point(segment)?, Vec2::ZERO, Vec2::ZERO));
            }
            let handle = |index| {
                segment
                    .get(index)
                    .and_then(point)
                    .map_or(Vec2::ZERO, Point::to_vec2)
            };
            Some((point(segment.get(0)?)?, handle(1), handle(2)))
        })
        .collect();
    let closed = geometry.get("closed").and_then(Json::as_bool) == Some(true);
    let count = if closed {
        segments.len()
    } else {
        segments.len().saturating_sub(1)
    };
    (0..count)
        .map(|i| {
            let (p0, _, out) = segments[i];
            let (p1, handle_in, _) = segments[(i + 1) % segments.len()];
            CubicBez::new(p0, p0 + out, p1 + handle_in, p1)
        })
        .collect()
}
