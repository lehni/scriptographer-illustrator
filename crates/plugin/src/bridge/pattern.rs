//! Patterns as Paper.js's pattern definitions: a pattern of the document is a `PatternDefinition`
//! whose key is `pattern/<name>` (a pattern colour refers to it as `["@pattern/<name>"]`), its art
//! in its own coordinates without the unpainted rectangle at its back, which is its tile. Paper.js
//! places that art by the colour's matrix alone, as Illustrator does by the pattern style's.
//! Illustrator repeats its tile in a grid, clipped, and keeps how the Pattern Options panel tiles
//! art only for that panel: a pattern reads as the grid of its tile, which its art lies in.

use illustrator_sdk as sdk;
use serde_json::{Value as Json, json};

use crate::suites::{OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

pub const PREFIX: &str = "pattern/";

/// The definition `key` names, as Paper.js JSON: `["PatternDefinition", item, { size, name }]`.
pub fn definition(suites: &Suites, key: &str) -> Result<Option<Json>, sdk::ASErr> {
    let Some(pattern) = pattern(suites, key) else {
        return Ok(None);
    };
    let pattern_suite = suites.pattern;
    let mut art = std::ptr::null_mut();
    check(call!(pattern_suite.GetPatternArt(pattern, &mut art)))?;
    let mut children = super::read::children(suites, art)?;
    // Illustrator keeps the tile as an unpainted rectangle at the back of the art, and adds its
    // own behind the one a script's pattern brings:
    while let Some(&back) = children.first()
        && is_unpainted(suites, back)?
    {
        children.remove(0);
    }
    // The tile is in Illustrator's own coordinates:
    let mut tile = sdk::AIRealRect::default();
    check(call!(
        pattern_suite.GetPatternTileBounds(pattern, &mut tile)
    ))?;
    let (h, v) = origin(suites);
    let children = children
        .into_iter()
        .filter_map(|child| super::read::tree(suites, child).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    // Where the grid starts only matters for art that reaches beyond its tile, which Illustrator
    // clips and Paper.js doesn't, and which the Pattern Options panel doesn't make: it starts at
    // 0, 0, as Paper.js's does. Illustrator draws the art mirrored, in its own coordinates, which
    // it reads in moved by the ruler origin; this undoes both, as `new_definition()` and
    // `pattern_color()` do them:
    let mirror = [1.0, 0.0, 0.0, -1.0, h, -v];
    Ok(Some(json!([
        "PatternDefinition",
        ["Group", { "children": children, "applyMatrix": false, "matrix": mirror }],
        { "size": [tile.right - tile.left, tile.bottom - tile.top], "name": &key[PREFIX.len()..] }
    ])))
}

/// The keys of the document's patterns.
pub fn definition_keys(suites: &Suites) -> Result<Vec<String>, sdk::ASErr> {
    let pattern_suite = suites.pattern;
    let mut count = 0;
    check(call!(pattern_suite.CountPatterns(&mut count)))?;
    (0..count)
        .map(|n| {
            let mut pattern = std::ptr::null_mut();
            check(call!(pattern_suite.GetNthPattern(n, &mut pattern)))?;
            key(suites, pattern)
        })
        .collect()
}

/// A pattern colour as Paper.js writes it: `["pattern", ["@pattern/<name>"], matrix]`.
pub fn color(suites: &Suites, style: &sdk::AIPatternStyle) -> Option<Json> {
    let key = key(suites, style.pattern).ok()?;
    let sdk::AIRealMatrix { a, b, c, d, tx, ty } = style.transform;
    // Illustrator's matrix works in its own coordinates (AIHardSoft.h), Paper.js's moved by the
    // ruler origin:
    let (h, v) = origin(suites);
    let matrix = [a, b, c, d, a * h + c * v + tx - h, b * h + d * v + ty - v];
    Some(json!(["pattern", [format!("@{key}")], matrix]))
}

/// A colour of the pattern `key` names, placed by Paper.js's `matrix`, as `color()` reads it.
pub fn pattern_color(
    suites: &Suites,
    key: &str,
    [a, b, c, d, tx, ty]: [f64; 6],
) -> Option<sdk::AIColor> {
    let (h, v) = origin(suites);
    let (tx, ty) = (tx + h - (a * h + c * v), ty + v - (b * h + d * v));
    let mut color = sdk::AIColor {
        kind: sdk::AIColorTag_kPattern,
        ..Default::default()
    };
    color.c.p = sdk::AIPatternStyle {
        pattern: pattern(suites, key)?,
        scale: sdk::AIRealPoint { h: 100.0, v: 100.0 },
        transform: sdk::AIRealMatrix { a, b, c, d, tx, ty },
        ..Default::default()
    };
    Some(color)
}

/// A new pattern that repeats `cell` (x, y, width, height) with the tiles Paper.js's `tiles` JSON
/// describes, named `name` or "New Pattern", numbered where the document has one of that name; its
/// key.
pub fn new_definition(
    suites: &Suites,
    tiles: &[Json],
    [x, y, width, height]: [f64; 4],
    name: Option<&str>,
) -> Result<String, scriptographer_runtime::Error> {
    use super::write::{build, sdk_error};
    // Its art goes in as a copy, made from a group of its own, for a moment above all, with the
    // unpainted rectangle of its cell at the back:
    let cell = json!(["Path", {
        "segments": [[x, y], [x + width, y], [x + width, y + height], [x, y + height]],
        "closed": true,
        "fillColor": null,
        "strokeColor": null
    }]);
    let group = build(
        suites,
        &json!(["Group", { "children": std::iter::once(&cell).chain(tiles).collect::<Vec<_>>() }]),
        sdk::AIPaintOrder_kPlaceAboveAll as i16,
        std::ptr::null_mut(),
    )?;
    // Illustrator makes the bounds of the art its tile, also where clipped, so tiles that reach
    // beyond the cell, as shifted ones always do, would need cutting, as its Pattern Options panel
    // does:
    let art_suite = suites.art;
    let mut bounds = sdk::AIRealRect::default();
    let measured = check(call!(art_suite.GetArtBounds(group, &mut bounds)));
    let beyond = |a: f64, b: f64| a - b > 1e-6;
    if measured.is_err()
        || beyond(x, bounds.left)
        || beyond(bounds.right, x + width)
        || beyond(bounds.top, -y)
        || beyond(-(y + height), bounds.bottom)
    {
        call!(art_suite.DisposeArt(group));
        return Err(scriptographer_runtime::Error::Type(
            "Illustrator patterns don't have art reaching beyond their tiles yet".into(),
        ));
    }
    // Illustrator draws pattern art mirrored, so it goes in mirrored:
    let made = mirror(suites, group).and_then(|()| {
        let pattern_suite = suites.pattern;
        let mut pattern = std::ptr::null_mut();
        check(call!(pattern_suite.NewPattern(&mut pattern)))?;
        check(call!(pattern_suite.SetPatternArt(pattern, group)))?;
        Ok(pattern)
    });
    call!(art_suite.DisposeArt(group));
    let pattern = made.map_err(|error| sdk_error(error, "making a pattern"))?;
    let pattern_suite = suites.pattern;
    let mut name = UnicodeString::new(suites.unicode_string, name.unwrap_or("New Pattern"));
    check(call!(pattern_suite.NewPatternName(name.raw_mut())))
        .and_then(|()| check(call!(pattern_suite.SetPatternName(pattern, name.raw()))))
        .map_err(|error| sdk_error(error, "naming a pattern"))?;
    add_swatch(suites, pattern).map_err(|error| sdk_error(error, "adding a swatch"))?;
    key(suites, pattern).map_err(|error| sdk_error(error, "naming a pattern"))
}

/// Lists `pattern` in the document's swatches, as Illustrator's own new patterns are; the swatch
/// takes the pattern's name.
fn add_swatch(suites: &Suites, pattern: sdk::AIPatternHandle) -> Result<(), sdk::ASErr> {
    let swatches = OptionalSuite::<sdk::AISwatchListSuite>::acquire(
        suites.basic,
        sdk::kAISwatchListSuite,
        sdk::kAISwatchListSuiteVersion,
    )
    .ok_or(crate::suites::MISSING)?;
    let swatches = swatches.suite;
    // SAFETY: the suite's function, which takes null for the current document's swatches.
    let swatch = swatches
        .InsertNthSwatch
        .map_or(std::ptr::null_mut(), |insert| unsafe {
            insert(std::ptr::null_mut(), -1)
        });
    if swatch.is_null() {
        return Err(sdk::kBadParameterErr as sdk::ASErr);
    }
    let mut color = sdk::AIColor {
        kind: sdk::AIColorTag_kPattern,
        ..Default::default()
    };
    color.c.p = sdk::AIPatternStyle {
        pattern,
        scale: sdk::AIRealPoint { h: 100.0, v: 100.0 },
        transform: sdk::AIRealMatrix {
            a: 1.0,
            d: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    check(call!(swatches.SetAIColor(swatch, &mut color)))
}

/// Where Illustrator's own coordinates have the ruler origin.
fn origin(suites: &Suites) -> (f64, f64) {
    let hard_soft = suites.hard_soft;
    let mut origin = sdk::AIRealPoint::default();
    call!(hard_soft.AIRealPointHarden(&mut sdk::AIRealPoint::default(), &mut origin));
    (origin.h, origin.v)
}

/// Mirrors `art` vertically, with its paint.
fn mirror(suites: &Suites, art: sdk::AIArtHandle) -> Result<(), sdk::ASErr> {
    let transform = OptionalSuite::<sdk::AITransformArtSuite>::acquire(
        suites.basic,
        sdk::kAITransformArtSuite,
        sdk::kAITransformArtSuiteVersion,
    )
    .ok_or(crate::suites::MISSING)?;
    let transform = transform.suite;
    let mut mirror = sdk::AIRealMatrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: -1.0,
        tx: 0.0,
        ty: 0.0,
    };
    let options = sdk::AITransformArtOptions_kTransformObjects
        | sdk::AITransformArtOptions_kTransformChildren
        | sdk::AITransformArtOptions_kTransformEntireArtStyle;
    check(call!(transform.TransformArt(
        art,
        &mut mirror,
        1.0,
        options as i32
    )))
}

/// Whether `art` is a path without fill and stroke.
fn is_unpainted(suites: &Suites, art: sdk::AIArtHandle) -> Result<bool, sdk::ASErr> {
    if super::read::kind(suites, art)? != super::read::PATH {
        return Ok(false);
    }
    let style_suite = suites.path_style;
    let mut style = sdk::AIPathStyle::default();
    let mut has_advanced_fill = 0;
    check(call!(style_suite.GetPathStyle(
        art,
        &mut style,
        &mut has_advanced_fill
    )))?;
    Ok(style.fillPaint == 0 && style.strokePaint == 0)
}

/// The pattern `key` names.
fn pattern(suites: &Suites, key: &str) -> Option<sdk::AIPatternHandle> {
    let name = key.strip_prefix(PREFIX)?;
    let name = UnicodeString::new(suites.unicode_string, name);
    let pattern_suite = suites.pattern;
    let mut pattern = std::ptr::null_mut();
    check(call!(
        pattern_suite.GetPatternByName(name.raw(), &mut pattern)
    ))
    .ok()?;
    (!pattern.is_null()).then_some(pattern)
}

/// The key of `pattern`.
fn key(suites: &Suites, pattern: sdk::AIPatternHandle) -> Result<String, sdk::ASErr> {
    let pattern_suite = suites.pattern;
    let mut name = UnicodeString::empty(suites.unicode_string);
    check(call!(pattern_suite.GetPatternName(pattern, name.raw_mut())))?;
    Ok(format!("{PREFIX}{}", name.text()))
}
