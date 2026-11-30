//! Text frames as Paper.js text items: point text is a `PointText`, area text an `AreaText` and
//! text on a path a `PathText`, with its matrix, its text path, and its runs with their character
//! styles, in the form of `exportJSON()`. Read through Illustrator's text engine, whose suites
//! the bridge acquires when it first meets text, so Illustrator without them still loads the
//! plug-in.

use std::cell::RefCell;

use illustrator_sdk as sdk;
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
    frame: OptionalSuite<sdk::AITextFrameSuite>,
    ate_frame: OptionalSuite<sdk::ATE_TextFrameSuite>,
    range: OptionalSuite<sdk::ATE_TextRangeSuite>,
    runs: OptionalSuite<sdk::ATE_TextRunsIteratorSuite>,
    chars: OptionalSuite<sdk::ATE_CharFeaturesSuite>,
    font: OptionalSuite<sdk::ATE_FontSuite>,
    paint: OptionalSuite<sdk::ATE_ApplicationPaintSuite>,
    ai_paint: OptionalSuite<sdk::AIATEPaintSuite>,
    ai_font: OptionalSuite<sdk::AIFontSuite>,
}

thread_local! {
    /// Acquired when first needed, kept until the plug-in shuts down ([`release`]).
    static TEXT: RefCell<Option<Option<TextSuites>>> = const { RefCell::new(None) };
}

impl TextSuites {
    fn acquire(basic: &'static sdk::SPBasicSuite) -> Option<Self> {
        Some(Self {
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
        })
    }
}

/// Runs `f` with the text suites; none when Illustrator lacks one.
fn with<R>(suites: &Suites, f: impl FnOnce(&TextSuites) -> R) -> Option<R> {
    TEXT.with_borrow_mut(|text| {
        text.get_or_insert_with(|| TextSuites::acquire(suites.basic))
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

impl TextSuites {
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
        if kind != super::read::POINT_TEXT {
            let mut path = std::ptr::null_mut();
            check(call!(frame_suite.GetPathObject(art, &mut path)))?;
            props.insert(
                "textPath".into(),
                json!(["Path", super::read::path_geometry(suites, path)?]),
            );
        }
        let mut range = std::ptr::null_mut();
        check(call!(frame_suite.GetATETextRange(art, &mut range)))?;
        let runs = self.runs(range);
        release!(range_suite.Release(range));
        props.insert("runs".into(), Json::Array(runs?));
        Ok(props)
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
            super::read::color(&color)
        } else {
            Json::Null
        }
    }

    /// A font's family, its CSS weight and its slant, from its style's name.
    fn font_face(&self, font: sdk::ATE_FontRef) -> Option<(String, u16, &'static str)> {
        let ai_font = self.ai_font.suite;
        let mut key = std::ptr::null_mut();
        check(call!(ai_font.FontKeyFromFont(font, &mut key))).ok()?;
        let name = |get: unsafe extern "C" fn(
            sdk::AIFontKey,
            *mut std::ffi::c_char,
            i16,
        ) -> sdk::AIErr| {
            let mut buffer = [0 as std::ffi::c_char; 256];
            // SAFETY: the suite's function, with a buffer of the length it's given.
            (unsafe { get(key, buffer.as_mut_ptr(), buffer.len() as i16) } == 0).then(|| {
                // SAFETY: the suite wrote a NUL-terminated name into the buffer.
                unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }
                    .to_string_lossy()
                    .into_owned()
            })
        };
        let family = name(ai_font.GetFontFamilyUIName?)?;
        let style = name(ai_font.GetFontStyleUIName?).unwrap_or_default();
        let (weight, slant) = face(&style);
        Some((family, weight, slant))
    }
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
