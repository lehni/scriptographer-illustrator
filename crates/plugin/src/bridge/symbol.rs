//! Symbols as Paper.js's symbol definitions and items: a symbol of the document is a
//! `SymbolDefinition` whose key is `symbol/<name>` (an item's content refers to it as
//! `["@symbol/<name>"]`), its art in its own coordinates, around its registration point; an
//! instance is a `SymbolItem` with its matrix.

use illustrator_sdk as sdk;
use serde_json::{Map, Value as Json, json};

use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

const PREFIX: &str = "symbol/";

/// The instance `art` as Paper.js JSON's properties: its matrix and its definition's key.
pub fn properties(suites: &Suites, art: sdk::AIArtHandle) -> Result<Map<String, Json>, sdk::ASErr> {
    let symbol_suite = suites.symbol;
    let mut pattern = std::ptr::null_mut();
    check(call!(
        symbol_suite.GetSymbolPatternOfSymbolArt(art, &mut pattern)
    ))?;
    let mut m = sdk::AIRealMatrix::default();
    check(call!(symbol_suite.GetHardTransformOfSymbolArt(art, &mut m)))?;
    let mut props = Map::new();
    // An instance keeps its matrix, as Paper.js's do:
    props.insert("applyMatrix".into(), json!(false));
    props.insert(
        "matrix".into(),
        json!(flipped([m.a, m.b, m.c, m.d, m.tx, m.ty])),
    );
    props.insert(
        "definition".into(),
        json!([format!("@{}", key(suites, pattern)?)]),
    );
    Ok(props)
}

/// The definition `key` names, as Paper.js JSON: `["SymbolDefinition", item, { name,
/// dontCenter }]`, its art where it is around the registration point.
pub fn definition(suites: &Suites, key: &str) -> Result<Option<Json>, sdk::ASErr> {
    let Some(pattern) = pattern(suites, key) else {
        return Ok(None);
    };
    let symbol_suite = suites.symbol;
    let mut art = std::ptr::null_mut();
    check(call!(symbol_suite.GetSymbolPatternArt(pattern, &mut art)))?;
    let item = super::read::tree(suites, art)?.unwrap_or_else(|| json!(["Group", {}]));
    Ok(Some(
        json!(["SymbolDefinition", item, { "name": &key[PREFIX.len()..] }]),
    ))
}

/// The keys of the document's listed symbols.
pub fn definition_keys(suites: &Suites) -> Result<Vec<String>, sdk::ASErr> {
    let symbol_suite = suites.symbol;
    let mut count = 0;
    check(call!(symbol_suite.CountSymbolPatterns(&mut count, 0)))?;
    (0..count)
        .map(|n| {
            let mut pattern = std::ptr::null_mut();
            check(call!(symbol_suite.GetNthSymbolPattern(n, &mut pattern, 0)))?;
            key(suites, pattern)
        })
        .collect()
}

/// A new symbol of the art Paper.js's `item` JSON describes, named `name` or as Illustrator names
/// new ones; its key.
pub fn new_definition(
    suites: &Suites,
    item: &Json,
    name: Option<&str>,
) -> Result<String, scriptographer_runtime::Error> {
    // Its art goes in as a copy, made from art of its own, for a moment above all:
    let art = super::write::build(
        suites,
        item,
        sdk::AIPaintOrder_kPlaceAboveAll as i16,
        std::ptr::null_mut(),
    )?;
    let symbol_suite = suites.symbol;
    let mut pattern = std::ptr::null_mut();
    let made = check(call!(symbol_suite.NewSymbolPattern(
        &mut pattern,
        art,
        sdk::AISymbolRegistrationPoint_kSymbolCenterPoint,
        0,
        0
    )));
    let art_suite = suites.art;
    call!(art_suite.DisposeArt(art));
    made.map_err(|error| super::write::sdk_error(error, "making a symbol"))?;
    if let Some(name) = name {
        let name = UnicodeString::new(suites.unicode_string, name);
        call!(symbol_suite.SetSymbolPatternBaseName(pattern, name.raw() as *const _ as *mut _));
    }
    key(suites, pattern).map_err(|error| super::write::sdk_error(error, "naming a symbol"))
}

/// A new instance of the symbol `key` names, with Paper.js's `matrix`, placed by `order` and
/// `prep` as `NewArt` places art.
pub fn new_instance(
    suites: &Suites,
    key: &str,
    matrix: [f64; 6],
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let pattern = pattern(suites, key).ok_or(sdk::kSPBadParameterError)?;
    let [a, b, c, d, tx, ty] = flipped(matrix);
    let mut transform = sdk::AIRealMatrix { a, b, c, d, tx, ty };
    let symbol_suite = suites.symbol;
    let mut art = std::ptr::null_mut();
    check(call!(symbol_suite.NewInstanceWithTransform(
        pattern,
        &mut transform,
        order,
        prep,
        &mut art
    )))?;
    Ok(art)
}

/// Gives the instance `art` the symbol `key` names and Paper.js's `matrix`.
pub fn write_instance(
    suites: &Suites,
    art: sdk::AIArtHandle,
    key: &str,
    matrix: [f64; 6],
) -> Result<(), sdk::ASErr> {
    let symbol_suite = suites.symbol;
    let pattern = pattern(suites, key).ok_or(sdk::kSPBadParameterError)?;
    let mut current = std::ptr::null_mut();
    check(call!(
        symbol_suite.GetSymbolPatternOfSymbolArt(art, &mut current)
    ))?;
    if current != pattern {
        check(call!(
            symbol_suite.SetSymbolPatternOfSymbolArt(art, pattern)
        ))?;
    }
    let [a, b, c, d, tx, ty] = flipped(matrix);
    let mut transform = sdk::AIRealMatrix { a, b, c, d, tx, ty };
    check(call!(
        symbol_suite.SetHardTransformOfSymbolArt(art, &mut transform)
    ))
}

/// The symbol `key` names.
fn pattern(suites: &Suites, key: &str) -> Option<sdk::AIPatternHandle> {
    let name = key.strip_prefix(PREFIX)?;
    let name = UnicodeString::new(suites.unicode_string, name);
    let symbol_suite = suites.symbol;
    let mut pattern = std::ptr::null_mut();
    check(call!(
        symbol_suite.GetSymbolPatternByName(name.raw(), &mut pattern)
    ))
    .ok()?;
    (!pattern.is_null()).then_some(pattern)
}

/// The key of the symbol `pattern`.
fn key(suites: &Suites, pattern: sdk::AIPatternHandle) -> Result<String, sdk::ASErr> {
    let symbol_suite = suites.symbol;
    let mut name = UnicodeString::empty(suites.unicode_string);
    check(call!(
        symbol_suite.GetSymbolPatternName(pattern, name.raw_mut())
    ))?;
    Ok(format!("{PREFIX}{}", name.text()))
}

/// A matrix between Paper.js's coordinates and Illustrator's, whose y is negated, either way.
fn flipped([a, b, c, d, tx, ty]: [f64; 6]) -> [f64; 6] {
    [a, -b, -c, d, tx, -ty]
}
