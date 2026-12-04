//! The alpha of Paper.js's fill and stroke colours as the opacity of Illustrator's main fill and
//! stroke, whose colours have none: each can have an opacity of its own in the appearance, apart
//! from the item's, as `fill-opacity` and `stroke-opacity` are in SVG.

use illustrator_sdk as sdk;
use serde_json::{Map, Value as Json};

use crate::suites::{OptionalSuite, Suites, call, check};

/// The opacity of the main fill and stroke of `art`, 1 where it has none of its own.
pub fn read(suites: &Suites, art: sdk::AIArtHandle) -> [f64; 2] {
    let Some((blend, style)) = blend_and_style(suites, art) else {
        return [1.0; 2];
    };
    let blend = blend.suite;
    let opacity = |get: Option<
        unsafe extern "C" fn(sdk::AIArtStyleHandle, sdk::AIDictionaryRef) -> sdk::AIErr,
    >| {
        with_dictionary(suites, |dictionary| {
            let get = get.ok_or(crate::suites::MISSING)?;
            // SAFETY: the suite's function, with Illustrator's style and a dictionary of ours.
            check(unsafe { get(style, dictionary) })?;
            real(suites, dictionary)
        })
        .ok()
        .flatten()
        .unwrap_or(1.0)
    };
    [
        opacity(blend.GetFocalFillAttrs),
        opacity(blend.GetFocalStrokeAttrs),
    ]
}

/// Gives `art`'s main fill and stroke the opacity `[fill, stroke]`, where it differs.
pub fn write(suites: &Suites, art: sdk::AIArtHandle, opacity: [f64; 2]) -> Result<(), sdk::ASErr> {
    if read(suites, art) == opacity {
        return Ok(());
    }
    let (blend, mut style) = blend_and_style(suites, art).ok_or(crate::suites::MISSING)?;
    let blend = blend.suite;
    for (set, value) in [
        (blend.SetFocalFillAttrs, opacity[0]),
        (blend.SetFocalStrokeAttrs, opacity[1]),
    ] {
        let set = set.ok_or(crate::suites::MISSING)?;
        style = with_dictionary(suites, |dictionary| {
            set_real(suites, dictionary, value)?;
            let mut changed = std::ptr::null_mut();
            // SAFETY: the suite's function, with Illustrator's style and a dictionary of ours.
            check(unsafe { set(style, dictionary, &mut changed) })?;
            Ok(changed)
        })?;
    }
    let style_suite = suites.art_style;
    check(call!(style_suite.SetArtStyle(art, style)))
}

/// The alpha of Paper.js's colour `json`: the fourth of an RGB colour's values, the second of a
/// gray's; 1 for the others.
pub fn of(json: &Json) -> f64 {
    let Some(values) = json.as_array() else {
        return 1.0;
    };
    let values = match values.first() {
        Some(Json::String(kind)) if kind == "gray" => &values[1..],
        Some(Json::String(kind)) if kind == "rgb" => &values[1..],
        Some(Json::String(_)) => return 1.0,
        _ => values.as_slice(),
    };
    let index = if values.len() <= 2 { 1 } else { 3 };
    values.get(index).and_then(Json::as_f64).unwrap_or(1.0)
}

/// Adds the opacity of `art`'s main fill and stroke to the colours in `props`, as their alpha,
/// where they're RGB or gray.
pub fn add(suites: &Suites, art: sdk::AIArtHandle, props: &mut Map<String, Json>) {
    let opacity = read(suites, art);
    for (key, alpha) in ["fillColor", "strokeColor"].into_iter().zip(opacity) {
        if alpha < 1.0
            && let Some(Json::Array(values)) = props.get_mut(key)
        {
            let numbers = match values.first() {
                Some(Json::String(kind)) if kind == "gray" => values.len() - 1,
                Some(Json::String(_)) => continue,
                _ => values.len(),
            };
            if numbers == 1 || numbers == 3 {
                values.push(alpha.into());
            }
        }
    }
}

fn blend_and_style(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Option<(OptionalSuite<sdk::AIBlendStyleSuite>, sdk::AIArtStyleHandle)> {
    let blend = OptionalSuite::<sdk::AIBlendStyleSuite>::acquire(
        suites.basic,
        sdk::kAIBlendStyleSuite,
        sdk::kAIBlendStyleSuiteVersion,
    )?;
    let style_suite = suites.art_style;
    let mut style = std::ptr::null_mut();
    check(call!(style_suite.GetArtStyle(art, &mut style))).ok()?;
    (!style.is_null()).then_some((blend, style))
}

/// Runs `f` with a new dictionary, released after.
fn with_dictionary<R>(
    suites: &Suites,
    f: impl FnOnce(sdk::AIDictionaryRef) -> Result<R, sdk::ASErr>,
) -> Result<R, sdk::ASErr> {
    let dictionary_suite = suites.dictionary;
    let mut dictionary = std::ptr::null_mut();
    check(call!(dictionary_suite.CreateDictionary(&mut dictionary)))?;
    let result = f(dictionary);
    call!(dictionary_suite.Release(dictionary));
    result
}

fn key(suites: &Suites) -> Option<sdk::AIDictKey> {
    let dictionary_suite = suites.dictionary;
    // SAFETY: the suite's function, with the SDK's NUL-terminated key.
    dictionary_suite
        .Key
        .map(|key| unsafe { key(sdk::kAIBlendOpacityKey.as_ptr()) })
}

fn real(suites: &Suites, dictionary: sdk::AIDictionaryRef) -> Result<Option<f64>, sdk::ASErr> {
    let dictionary_suite = suites.dictionary;
    let key = key(suites).ok_or(crate::suites::MISSING)?;
    let mut value = 1.0;
    Ok(check(call!(
        dictionary_suite.GetRealEntry(dictionary, key, &mut value)
    ))
    .ok()
    .map(|()| value))
}

fn set_real(
    suites: &Suites,
    dictionary: sdk::AIDictionaryRef,
    value: f64,
) -> Result<(), sdk::ASErr> {
    let dictionary_suite = suites.dictionary;
    let key = key(suites).ok_or(crate::suites::MISSING)?;
    check(call!(dictionary_suite.SetRealEntry(dictionary, key, value)))
}
