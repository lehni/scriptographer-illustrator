//! The project's changes written to the document after a script ran (`takeChanges()`): new items
//! become art at their place, changed ones update their art, removed ones remove it.

use illustrator_sdk as sdk;
use scriptographer_runtime::{Call, Error, Value, handle, method, truthy};
use serde_json::Value as Json;

use super::{Bridge, Handle, with_bridge};
use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

/// Paper.js's `ChangeFlag`s the write-back reads.
mod change {
    pub const INSERTION: u32 = 0x4;
    pub const GEOMETRY: u32 = 0x8;
    pub const MATRIX: u32 = 0x10;
    pub const SEGMENTS: u32 = 0x20;
    pub const STROKE: u32 = 0x40;
    pub const STYLE: u32 = 0x80;
    pub const ATTRIBUTE: u32 = 0x100;
    pub const CONTENT: u32 = 0x200;
    pub const PIXELS: u32 = 0x400;
}

/// Writes `changes`, which a project logged, to the current document. Whether there were any.
pub fn write_changes(call: &mut dyn Call<Handle>, changes: &Handle) -> Result<bool, Error> {
    let length = call.get(changes, "length")?;
    let mut changed = false;
    for index in 0..call.to_number(&length)? as usize {
        let entry = handle(call.get(changes, &index.to_string())?, "change")?;
        let Value::Js(item) = call.get(&entry, "item")? else {
            if let Value::Js(definition) = call.get(&entry, "definition")? {
                match call.get(&definition, "key")? {
                    // A swatch of the document's that the script changed:
                    Value::String(key) if key.starts_with(super::swatch::PREFIX) => {
                        let props = swatch_props(call, &definition)?;
                        with_bridge(call, |bridge| {
                            super::swatch::update_definition(&bridge.suites, &key, &props)
                        })??;
                    }
                    // A new definition, which the items after it may use:
                    _ => {
                        write_definition(call, &definition)?;
                    }
                }
                changed = true;
            }
            continue;
        };
        let flags = call.get(&entry, "flags")?;
        let flags = call.to_number(&flags)? as u32;
        let reordered = truthy(&call.get(&entry, "reordered")?);
        write_item(call, &item, flags, reordered)?;
        changed = true;
    }
    if changed {
        with_bridge(call, |bridge| undo_text(&bridge.suites))?;
    }
    Ok(changed)
}

fn write_item(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    flags: u32,
    reordered: bool,
) -> Result<(), Error> {
    // A text item's text path is part of its frame:
    if let Value::Js(parent) = call.get(item, "parent")? {
        let class = call.get(&parent, "className")?;
        if matches!(call.to_string(&class)?.as_str(), "AreaText" | "PathText") {
            if let Some(key) = key_of(call, &parent)?
                && let Some(art) = art_of(call, key)?
            {
                write_text(call, &parent, art, false, true)?;
            }
            return Ok(());
        }
    }
    let is_inserted = truthy(&method(call, item, "isInserted", &[])?);
    let key = key_of(call, item)?;
    let art = match key {
        Some(key) => art_of(call, key)?,
        None => None,
    };
    match (is_inserted, key, art) {
        // Only what the script removed loses its art: an item can also leave the project when the
        // document is read again while another tool replaces its art, and then the art stays.
        (false, _, Some(art)) if flags & change::INSERTION != 0 => with_bridge(call, |bridge| {
            let art_suite = bridge.suites.art;
            sdk_result(call!(art_suite.DisposeArt(art)), "removing art")
        })??,
        (true, None, _) => create(call, item).map(|_| ())?,
        (true, Some(_), Some(art)) => update(call, item, art, flags, reordered)?,
        // Removed before it was written, its art is gone (the user deleted it meanwhile), or it
        // left the project without the script removing it:
        _ => {}
    }
    Ok(())
}

/// The art of `item`, made at its place when it has none yet, with its children. `None` for
/// items the bridge doesn't write yet.
fn create(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Option<sdk::AIArtHandle>, Error> {
    if let Some(key) = key_of(call, item)? {
        return art_of(call, key);
    }
    let class = call.get(item, "className")?;
    let class = call.to_string(&class)?;
    if ![
        "Layer",
        "Group",
        "Path",
        "CompoundPath",
        "PointText",
        "AreaText",
        "PathText",
        "SymbolItem",
        "Raster",
        "Shape",
    ]
    .contains(&class.as_str())
    {
        return Ok(None);
    }
    let Some((order, prep)) = placement(call, item)? else {
        return Ok(None);
    };
    // Placing it may have made its parent, and the parent its children, this one too:
    if let Some(key) = key_of(call, item)? {
        return art_of(call, key);
    }
    let art = if class == "AreaText" || class == "PathText" {
        new_path_text(call, item, class == "AreaText", order, prep)?
    } else if class == "Shape" {
        let shape = shape(call, item)?;
        let matrix = matrix(call, item)?;
        with_bridge(call, |bridge| {
            super::shape::new(&bridge.suites, &shape, matrix, order, prep)
                .map_err(|error| sdk_error(error, "making a shape"))
        })??
    } else if let ("Raster", Value::String(url)) = (class.as_str(), call.get(item, "linked")?) {
        with_bridge(call, |bridge| {
            super::placed::place(&bridge.suites, &url, order, prep)
                .map_err(|error| sdk_error(error, "placing a linked image"))
        })??
    } else if class == "SymbolItem" {
        let (key, matrix) = instance(call, item)?;
        with_bridge(call, |bridge| {
            super::symbol::new_instance(&bridge.suites, &key, matrix, order, prep)
                .map_err(|error| sdk_error(error, "placing a symbol"))
        })??
    } else {
        with_bridge(call, |bridge| new_art(&bridge.suites, &class, order, prep))??
    };
    let key = with_bridge(call, |bridge| {
        bridge
            .current_keys()
            .ok_or(sdk::kSPBadParameterError)
            .and_then(|keys| keys.key(art))
    })?
    .map_err(|error| sdk_error(error, "keying art"))?;
    call.set(item, "key", &Value::Number(key))?;
    match class.as_str() {
        "Path" => write_path(call, item, art, true, true)?,
        "PointText" => write_text(call, item, art, true, true)?,
        // Their text path is written with them:
        "AreaText" | "PathText" => write_text(call, item, art, true, false)?,
        "Raster" => write_raster(call, item, art, true)?,
        // Made at its size and place, it takes only its paint:
        "Shape" => write_shape(call, item, art, false, true)?,
        "Group" | "Layer" | "CompoundPath" => {
            for child in children(call, item)? {
                create(call, &child)?;
            }
            if class == "CompoundPath" {
                write_compound_style(call, item, art)?;
            }
        }
        _ => {}
    }
    // Its name, visibility, effects and the like, which no other change of it may write:
    write_attributes(call, item, art)?;
    write_effects(call, item, art)?;
    Ok(Some(art))
}

/// Where `item` goes: above its previous sibling's art, below its next one's, or at the bottom
/// of its parent's, which is made first when it has none.
fn placement(
    call: &mut dyn Call<Handle>,
    item: &Handle,
) -> Result<Option<(i16, sdk::AIArtHandle)>, Error> {
    for (sibling, order) in [
        ("previousSibling", sdk::AIPaintOrder_kPlaceAbove),
        ("nextSibling", sdk::AIPaintOrder_kPlaceBelow),
    ] {
        if let Value::Js(sibling) = call.get(item, sibling)?
            && let Some(key) = key_of(call, &sibling)?
            && let Some(art) = art_of(call, key)?
        {
            return Ok(Some((order as i16, art)));
        }
    }
    match call.get(item, "parent")? {
        Value::Js(parent) => {
            Ok(create(call, &parent)?
                .map(|art| (sdk::AIPaintOrder_kPlaceInsideOnBottom as i16, art)))
        }
        // A layer of the project:
        _ => Ok(Some((
            sdk::AIPaintOrder_kPlaceAboveAll as i16,
            std::ptr::null_mut(),
        ))),
    }
}

fn new_art(
    suites: &Suites,
    class: &str,
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, Error> {
    let (art_suite, layer_suite) = (suites.art, suites.layer);
    let mut art = std::ptr::null_mut();
    if class == "Layer" {
        let mut prep_layer = std::ptr::null_mut();
        if !prep.is_null() {
            sdk_result(
                call!(art_suite.GetLayerOfArt(prep, &mut prep_layer)),
                "finding a layer",
            )?;
        }
        let mut layer = std::ptr::null_mut();
        sdk_result(
            call!(layer_suite.InsertLayer(prep_layer, order, &mut layer)),
            "making a layer",
        )?;
        sdk_result(
            call!(art_suite.GetFirstArtOfLayer(layer, &mut art)),
            "finding a layer's art",
        )?;
    } else if class == "PointText" {
        art = super::text::new_point_text(suites, order, prep)
            .map_err(|error| sdk_error(error, "making text"))?;
    } else {
        let kind = match class {
            "Group" => sdk::AIArtType_kGroupArt,
            "CompoundPath" => sdk::AIArtType_kCompoundPathArt,
            "Raster" => sdk::AIArtType_kRasterArt,
            _ => sdk::AIArtType_kPathArt,
        };
        sdk_result(
            call!(art_suite.NewArt(kind as i16, order, prep, &mut art)),
            "making art",
        )?;
    }
    Ok(art)
}

/// New area text (`in_path`) or text on a path for the text item `item`, in or along a new path
/// of its text path.
fn new_path_text(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    in_path: bool,
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, Error> {
    let json = text_path(call, item)?;
    with_bridge(call, |bridge| {
        let suites = &bridge.suites;
        let path = new_art(suites, "Path", order, prep)?;
        write_path_props(suites, path, &json[1], true, false)?;
        super::text::new_path_text(suites, path, in_path)
            .map_err(|error| sdk_error(error, "making text"))
    })?
}

/// The text path of the text item `item` as Paper.js JSON, in the document's coordinates: Paper.js
/// keeps the item's matrix apart, Illustrator's path has it applied.
fn text_path(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Json, Error> {
    let path = handle(call.get(item, "textPath")?, "textPath")?;
    let copy = handle(
        method(call, &path, "clone", &[Value::Bool(false)])?,
        "textPath",
    )?;
    let matrix = call.get(item, "matrix")?;
    method(call, &copy, "transform", &[matrix])?;
    export(call, &copy)
}

/// The key of the symbol item `item`'s definition, which it makes when it has none yet, and its
/// matrix.
fn instance(call: &mut dyn Call<Handle>, item: &Handle) -> Result<(String, [f64; 6]), Error> {
    let definition = handle(call.get(item, "definition")?, "definition")?;
    let key = match call.get(&definition, "key")? {
        Value::String(key) => key,
        _ => write_definition(call, &definition)?,
    };
    let values = handle(call.get(item, "matrix")?, "matrix")?;
    let values = handle(call.get(&values, "values")?, "values")?;
    let mut m = [0.0; 6];
    for (index, value) in m.iter_mut().enumerate() {
        let number = call.get(&values, &index.to_string())?;
        *value = call.to_number(&number)?;
    }
    Ok((key, m))
}

/// Writes the raster `item` to `art`: its matrix, and with `pixels`, its pixels. A raster
/// whose image is still loading, or that has none, keeps what it has.
fn write_raster(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
    pixels: bool,
) -> Result<(), Error> {
    let size = (call.get(item, "width")?, call.get(item, "height")?);
    let (width, height) = (
        call.to_number(&size.0)? as u32,
        call.to_number(&size.1)? as u32,
    );
    if width == 0 || height == 0 || !truthy(&call.get(item, "loaded")?) {
        return Ok(());
    }
    let rgba = if pixels {
        let data = handle(method(call, item, "getImageData", &[])?, "getImageData()")?;
        let bytes = handle(call.get(&data, "data")?, "data")?;
        Some(call.bytes(&bytes)?)
    } else {
        None
    };
    let values = handle(call.get(item, "matrix")?, "matrix")?;
    let values = handle(call.get(&values, "values")?, "values")?;
    let mut m = [0.0; 6];
    for (index, value) in m.iter_mut().enumerate() {
        let number = call.get(&values, &index.to_string())?;
        *value = call.to_number(&number)?;
    }
    with_bridge(call, |bridge| {
        super::raster::write(&bridge.suites, art, width, height, rgba.as_deref(), m)
            .map_err(|error| sdk_error(error, "writing pixels"))
    })?
}

/// Makes the symbol, pattern or swatch definition `definition` one of the document, unless it is
/// one; its key.
pub(super) fn write_definition(
    call: &mut dyn Call<Handle>,
    definition: &Handle,
) -> Result<String, Error> {
    if let Value::String(key) = call.get(definition, "key")? {
        return Ok(key);
    }
    let class = call.get(definition, "className")?;
    let class = call.to_string(&class)?;
    let name = match call.get(definition, "name")? {
        Value::String(name) if !name.is_empty() => Some(name),
        _ => None,
    };
    let key = match class.as_str() {
        "SwatchDefinition" => {
            let props = swatch_props(call, definition)?;
            with_bridge(call, |bridge| {
                super::swatch::new_definition(&bridge.suites, &props, name.as_deref())
            })??
        }
        "SymbolDefinition" => {
            let definition_item = handle(call.get(definition, "item")?, "item")?;
            let json = export(call, &definition_item)?;
            with_bridge(call, |bridge| {
                super::symbol::new_definition(&bridge.suites, &json, name.as_deref())
            })??
        }
        "PatternDefinition" => {
            let definition_item = handle(call.get(definition, "item")?, "item")?;
            // Illustrator repeats one cell, so it gets the cell as Paper.js's SVG export makes it:
            // the tiles that reach into it, in the order they're drawn:
            let repeat = method(call, definition, "_getRepeat", &[])?;
            if !truthy(&repeat) {
                return Err(Error::Type(
                    "Patterns without a tile size aren't written".into(),
                ));
            }
            let bounds = call.get(&handle(repeat, "repeat")?, "bounds")?;
            let offsets = method(
                call,
                definition,
                "_getOffsets",
                std::slice::from_ref(&bounds),
            )?;
            let offsets = handle(offsets, "_getOffsets()")?;
            let length = call.get(&offsets, "length")?;
            let tiles = (0..call.to_number(&length)? as usize)
                .map(|index| {
                    let offset = call.get(&offsets, &index.to_string())?;
                    let tile = method(call, &definition_item, "clone", &[Value::Bool(false)])?;
                    let tile = handle(tile, "clone()")?;
                    method(call, &tile, "translate", &[offset])?;
                    export(call, &tile)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let cell = numbers(
                call,
                &handle(bounds, "bounds")?,
                ["x", "y", "width", "height"],
            )?;
            with_bridge(call, |bridge| {
                super::pattern::new_definition(&bridge.suites, &tiles, cell, name.as_deref())
            })??
        }
        _ => return Err(Error::Type(format!("{class}s aren't written yet"))),
    };
    call.set(definition, "key", &Value::String(key.clone()))?;
    Ok(key)
}

/// The swatch definition's colour or gradient as Paper.js JSON, and whether it's global and a spot
/// colour.
fn swatch_props(
    call: &mut dyn Call<Handle>,
    definition: &Handle,
) -> Result<super::swatch::Props, Error> {
    let mut json = |name: &str| -> Result<Json, Error> {
        match call.get(definition, name)? {
            value @ Value::Js(_) => export_value(call, value),
            _ => Ok(Json::Null),
        }
    };
    let (color, gradient) = (json("color")?, json("gradient")?);
    Ok(super::swatch::Props {
        color,
        gradient,
        global: truthy(&call.get(definition, "global")?),
        spot: truthy(&call.get(definition, "spot")?),
    })
}

/// The numbers of `object`'s properties `keys`.
fn numbers<const N: usize>(
    call: &mut dyn Call<Handle>,
    object: &Handle,
    keys: [&str; N],
) -> Result<[f64; N], Error> {
    let mut numbers = [0.0; N];
    for (number, key) in numbers.iter_mut().zip(keys) {
        let value = call.get(object, key)?;
        *number = call.to_number(&value)?;
    }
    Ok(numbers)
}

/// Updates the art of `item` for what `flags` say changed.
fn update(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
    flags: u32,
    reordered: bool,
) -> Result<(), Error> {
    let class = call.get(item, "className")?;
    let class = call.to_string(&class)?;
    let geometry =
        flags & (change::SEGMENTS | change::GEOMETRY | change::CONTENT | change::MATRIX) != 0;
    let style = flags & (change::STYLE | change::STROKE) != 0;
    match class.as_str() {
        "Path" if geometry || style => {
            // A compound path's paths take its paint:
            let in_compound = match call.get(item, "parent")? {
                Value::Js(parent) => {
                    let class = call.get(&parent, "className")?;
                    call.to_string(&class)? == "CompoundPath"
                }
                _ => false,
            };
            write_path(call, item, art, geometry, style && !in_compound)?;
        }
        "CompoundPath" if style => write_compound_style(call, item, art)?,
        "Raster" if geometry || flags & change::PIXELS != 0 => {
            write_raster(call, item, art, flags & change::PIXELS != 0)?;
        }
        "SymbolItem" if geometry => {
            let (key, matrix) = instance(call, item)?;
            with_bridge(call, |bridge| {
                super::symbol::write_instance(&bridge.suites, art, &key, matrix)
                    .map_err(|error| sdk_error(error, "moving a symbol"))
            })??;
        }
        "HostItem" if flags & change::MATRIX != 0 => write_host_item(call, item, art)?,
        "Shape" if geometry || style => write_shape(call, item, art, geometry, style)?,
        "PointText" | "AreaText" | "PathText" => write_text(
            call,
            item,
            art,
            flags & (change::CONTENT | change::STYLE | change::STROKE) != 0,
            if class == "PointText" {
                flags & change::MATRIX != 0
            } else {
                geometry
            },
        )?,
        _ => {}
    }
    if flags & change::ATTRIBUTE != 0 {
        write_attributes(call, item, art)?;
    }
    if flags & change::ATTRIBUTE != 0 {
        write_effects(call, item, art)?;
    }
    if (flags & change::INSERTION != 0 || reordered)
        && class != "Layer"
        && let Some((order, prep)) = placement(call, item)?
        && prep != art
    {
        with_bridge(call, |bridge| {
            let art_suite = bridge.suites.art;
            sdk_result(call!(art_suite.ReorderArt(art, order, prep)), "moving art")
        })??;
    }
    Ok(())
}

/// Writes the segments of the path `item` to `art`, and its paint when `with_style`.
fn write_path(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
    with_geometry: bool,
    with_style: bool,
) -> Result<(), Error> {
    let json = export(call, item)?;
    with_bridge(call, |bridge| {
        write_path_props(&bridge.suites, art, &json[1], with_geometry, with_style)
    })?
}

/// Writes the paint of the compound path `item` to the paths of its `art`.
fn write_compound_style(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let json = export(call, item)?;
    with_bridge(call, |bridge| {
        write_compound_props(&bridge.suites, art, &json[1])
    })?
}

/// Writes the segments of a path's Paper.js `props` to `art`, and its paint when `with_style`.
fn write_path_props(
    suites: &Suites,
    art: sdk::AIArtHandle,
    props: &Json,
    with_geometry: bool,
    with_style: bool,
) -> Result<(), Error> {
    if with_geometry {
        write_segments(suites, art, props)?;
    }
    if with_style {
        write_style(suites, art, props)?;
        write_alpha(suites, art, props)?;
    }
    Ok(())
}

/// Writes the alpha of the colours in Paper.js's `props` as the opacity of `art`'s main fill and
/// stroke.
fn write_alpha(suites: &Suites, art: sdk::AIArtHandle, props: &Json) -> Result<(), Error> {
    let opacity = ["fillColor", "strokeColor"].map(|key| super::alpha::of(&props[key]));
    super::alpha::write(suites, art, opacity).map_err(|error| sdk_error(error, "writing opacity"))
}

fn write_segments(suites: &Suites, art: sdk::AIArtHandle, props: &Json) -> Result<(), Error> {
    let path_suite = suites.path;
    let segments = props["segments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let segments: Vec<sdk::AIPathSegment> = segments.iter().filter_map(segment).collect();
    let count = i16::try_from(segments.len())
        .map_err(|_| Error::Script("the path has too many segments".into()))?;
    sdk_result(
        call!(path_suite.SetPathSegmentCount(art, count)),
        "writing segments",
    )?;
    if count > 0 {
        sdk_result(
            call!(path_suite.SetPathSegments(art, 0, count, segments.as_ptr())),
            "writing segments",
        )?;
    }
    let closed = props["closed"].as_bool().unwrap_or(false);
    sdk_result(
        call!(path_suite.SetPathClosed(art, closed as _)),
        "closing a path",
    )
}

/// Writes the paint of a compound path's Paper.js `props` to the paths of its `art`.
fn write_compound_props(suites: &Suites, art: sdk::AIArtHandle, props: &Json) -> Result<(), Error> {
    let paths = super::read::children(suites, art)
        .map_err(|error| sdk_error(error, "reading a compound path"))?;
    for path in paths {
        write_style(suites, path, props)?;
    }
    write_alpha(suites, art, props)
}

/// New art from Paper.js JSON (a path, a compound path, or a group of them), placed by `order`
/// and `prep` as `NewArt` places it: what a live effect drew.
pub fn build(
    suites: &Suites,
    json: &Json,
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, Error> {
    let class = json.get(0).and_then(Json::as_str).unwrap_or_default();
    let props = json.get(1).unwrap_or(&Json::Null);
    let kind = match class {
        "Path" => "Path",
        "CompoundPath" => "CompoundPath",
        "Group" | "Layer" => "Group",
        _ => {
            return Err(Error::Type(format!(
                "an effect's art is a path, a compound path or a group, not {class:?}"
            )));
        }
    };
    let art = new_art(suites, kind, order, prep)?;
    if kind == "Path" {
        write_path_props(suites, art, props, true, true)?;
    } else {
        // Paper.js's groups are clipped by the child that is a clipping mask, Illustrator's need
        // to be clipped before a child can be one:
        let children = props["children"].as_array().into_iter().flatten();
        if kind == "Group" && children.clone().any(|child| child[1]["clipMask"] == true) {
            let group_suite = suites.group;
            sdk_result(
                call!(group_suite.SetGroupClipped(art, 1)),
                "clipping a group",
            )?;
        }
        // Bottom first, each on top of the ones before it:
        for child in children {
            build(
                suites,
                child,
                sdk::AIPaintOrder_kPlaceInsideOnTop as i16,
                art,
            )?;
        }
        if kind == "CompoundPath" {
            write_compound_props(suites, art, props)?;
        }
    }
    if props["clipMask"] == true {
        let art_suite = suites.art;
        let mask = sdk::AIArtUserAttr_kArtIsClipMask as i32;
        sdk_result(
            call!(art_suite.SetArtUserAttr(art, mask, mask)),
            "making a clipping mask",
        )?;
    }
    Ok(art)
}

/// A segment as Paper.js writes it: a point, or `[point, handleIn, handleOut]` with handles
/// relative to the point, as Illustrator's, its y negated and its handles absolute.
fn segment(json: &Json) -> Option<sdk::AIPathSegment> {
    let point = |json: &Json| Some((json.get(0)?.as_f64()?, json.get(1)?.as_f64()?));
    let (p, i, o) = match json.get(0)? {
        Json::Array(_) => (point(&json[0])?, point(&json[1])?, point(&json[2])?),
        _ => (point(json)?, (0.0, 0.0), (0.0, 0.0)),
    };
    let at = |(x, y): (f64, f64)| sdk::AIRealPoint {
        h: p.0 + x,
        v: -(p.1 + y),
    };
    Some(sdk::AIPathSegment {
        p: at((0.0, 0.0)),
        in_: at(i),
        out: at(o),
        corner: 0,
    })
}

/// Writes the text item `item` to its frame `art`. With `content`, its story's text and styles,
/// which the first of the items linked in it writes, the others linked after the one before them,
/// and an area's layout; with `geometry`, its matrix, or the path its text flows in or along.
fn write_text(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
    content: bool,
    geometry: bool,
) -> Result<(), Error> {
    let class = call.get(item, "className")?;
    let class = call.to_string(&class)?;
    if content {
        match call.get(item, "previousTextItem")? {
            Value::Js(previous) => {
                if let Some(base) = create(call, &previous)? {
                    with_bridge(call, |bridge| {
                        super::text::link(&bridge.suites, base, art)
                            .map_err(|error| sdk_error(error, "linking text"))
                    })??;
                }
            }
            _ => write_story(call, item, art)?,
        }
        if class == "AreaText" {
            let json = export(call, item)?;
            with_bridge(call, |bridge| {
                super::text::write_layout(&bridge.suites, art, &json[1])
                    .map_err(|error| sdk_error(error, "writing the text's area"))
            })??;
        }
    }
    if class == "PathText" && (content || geometry) {
        write_path_range(call, item, art)?;
    }
    if geometry && class == "PointText" {
        let values = call.get(item, "matrix")?;
        let values = handle(call.get(&handle(values, "matrix")?, "values")?, "values")?;
        let mut m = [0.0; 6];
        for (index, value) in m.iter_mut().enumerate() {
            let number = call.get(&values, &index.to_string())?;
            *value = call.to_number(&number)?;
        }
        with_bridge(call, |bridge| {
            super::text::write_matrix(&bridge.suites, art, m)
                .map_err(|error| sdk_error(error, "moving text"))
        })??;
    } else if geometry {
        let json = text_path(call, item)?;
        with_bridge(call, |bridge| {
            let path = super::text::path_object(&bridge.suites, art)
                .map_err(|error| sdk_error(error, "finding the text's path"))?;
            write_path_props(&bridge.suites, path, &json[1], true, false)
        })??;
    }
    Ok(())
}

/// Writes where the text on a path `item` runs along its path, from its `startOffset` to its
/// `endOffset`, lengths along it, as Illustrator's T: a segment's index and where on the curve
/// after it; and the spacing of its letters.
fn write_path_range(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let path = handle(call.get(item, "textPath")?, "textPath")?;
    let curves = handle(call.get(&path, "curves")?, "curves")?;
    let count = call.get(&curves, "length")?;
    let count = call.to_number(&count)?;
    let at = |call: &mut dyn Call<Handle>, offset: &Value<Handle>| -> Result<Option<f64>, Error> {
        if matches!(offset, Value::Null | Value::Undefined) {
            return Ok(None);
        }
        let Value::Js(location) =
            method(call, &path, "getLocationAt", std::slice::from_ref(offset))?
        else {
            return Ok(None);
        };
        let index = call.get(&location, "index")?;
        let time = call.get(&location, "time")?;
        Ok(Some(call.to_number(&index)? + call.to_number(&time)?))
    };
    let start = call.get(item, "startOffset")?;
    let start = at(call, &start)?.unwrap_or(0.0);
    let end = call.get(item, "endOffset")?;
    let end = at(call, &end)?.unwrap_or(count);
    let spacing = call.get(item, "spacing")?;
    let spacing = call.to_number(&spacing)?;
    with_bridge(call, |bridge| {
        super::text::write_path_range(&bridge.suites, art, start, end, spacing)
            .map_err(|error| sdk_error(error, "writing where text runs"))
    })?
}

/// Writes the story of the text item `item` to its frame `art`: its content, the character styles
/// of its runs and the paragraph styles of its paragraphs.
fn write_story(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let story = handle(call.get(item, "story")?, "story")?;
    let text = call.get(&story, "content")?;
    let text = call.to_string(&text)?;
    // The style properties the text engine writes, of characters and of paragraphs:
    const RUN_KEYS: [&str; 10] = [
        "fontFamily",
        "fontWeight",
        "fontStyle",
        "fontSize",
        "lineHeight",
        "letterTracking",
        "baselineShift",
        "fillColor",
        "strokeColor",
        "strokeWidth",
    ];
    const PARAGRAPH_KEYS: [&str; 8] = [
        "justification",
        "justificationLast",
        "indentStart",
        "indentEnd",
        "indentFirstLine",
        "spaceBefore",
        "spaceAfter",
        "hyphenation",
    ];
    let mut ranges = [Vec::new(), Vec::new()];
    for ((key, keys), list) in [("runs", &RUN_KEYS[..]), ("paragraphs", &PARAGRAPH_KEYS[..])]
        .into_iter()
        .zip(&mut ranges)
    {
        let items = handle(call.get(&story, key)?, key)?;
        let length = call.get(&items, "length")?;
        for index in 0..call.to_number(&length)? as usize {
            let range = handle(call.get(&items, &index.to_string())?, key)?;
            // `TextRange.toJSON()`: its start, its end, and the style properties it sets.
            let json = handle(method(call, &range, "toJSON", &[])?, key)?;
            let mut props = serde_json::Map::new();
            for key in ["start", "end"].iter().chain(keys) {
                let value = call.get(&json, key)?;
                if !matches!(value, Value::Undefined) {
                    props.insert((*key).into(), plain(call, &value)?);
                }
            }
            list.push(Json::Object(props));
        }
    }
    let [runs, paragraphs] = ranges;
    with_bridge(call, |bridge| {
        super::text::write_content(&bridge.suites, art, &text, &runs, &paragraphs)
            .map_err(|error| sdk_error(error, "writing text"))
    })?
}

/// A primitive or an array of them, as serialized styles are, as JSON.
fn plain(call: &mut dyn Call<Handle>, value: &Value<Handle>) -> Result<Json, Error> {
    Ok(match value {
        Value::Number(number) => {
            serde_json::Number::from_f64(*number).map_or(Json::Null, Json::Number)
        }
        Value::String(string) => Json::String(string.clone()),
        Value::Bool(bool) => Json::Bool(*bool),
        Value::Js(array) => {
            let length = call.get(array, "length")?;
            let mut items = Vec::new();
            for index in 0..call.to_number(&length)? as usize {
                let item = call.get(array, &index.to_string())?;
                items.push(plain(call, &item)?);
            }
            Json::Array(items)
        }
        _ => Json::Null,
    })
}

/// Writes Paper.js's style properties in `props` to the path `art`.
fn write_style(suites: &Suites, art: sdk::AIArtHandle, props: &Json) -> Result<(), Error> {
    let style_suite = suites.path_style;
    let mut style = sdk::AIPathStyle::default();
    let mut has_advanced_fill = 0;
    sdk_result(
        call!(style_suite.GetPathStyle(art, &mut style, &mut has_advanced_fill)),
        "reading a style",
    )?;
    let before = super::read::style_props(suites, &style);
    let mut map = sdk::AIPathStyleMap::default();
    for key in STYLE_KEYS {
        set_style(suites, &mut style, &mut map, key, &props[key]);
    }
    // Only a change: setting it gives the art a new style, whose effects draw again. The
    // gradients made for an unchanged style go again:
    if super::read::style_props(suites, &style) == before {
        let gradient_suite = suites.gradient;
        for ai_color in [&style.fill.color, &style.stroke.color] {
            if ai_color.kind == sdk::AIColorTag_kGradient {
                // The union's field is the one `kind` names; `call!` reads it unsafely.
                call!(gradient_suite.DeleteGradient(ai_color.c.b.gradient));
            }
        }
        return Ok(());
    }
    sdk_result(
        call!(style_suite.SetPathStyle(art, &style)),
        "writing a style",
    )
}

/// Writes the style properties in `props` that the script changed in `project.currentStyle` to
/// Illustrator's current style, which also paints the selected art, as the Swatches panel does.
pub fn write_current_style(
    suites: &Suites,
    props: &serde_json::Map<String, Json>,
) -> Result<(), Error> {
    let style_suite = suites.path_style;
    let mut style = sdk::AIPathStyle::default();
    let mut map = sdk::AIPathStyleMap::default();
    let mut has_advanced_fill = 0;
    sdk_result(
        call!(style_suite.GetCurrentPathStyle(
            &mut style,
            &mut map,
            std::ptr::null_mut(),
            &mut has_advanced_fill
        )),
        "reading the current style",
    )?;
    // Only what it sets counts: the rest stays as the selection has it.
    map = sdk::AIPathStyleMap::default();
    for (key, value) in props {
        set_style(suites, &mut style, &mut map, key, value);
    }
    sdk_result(
        call!(style_suite.SetCurrentPathStyle(&mut style, &mut map, std::ptr::null())),
        "writing the current style",
    )
}

/// The style properties Paper.js and Illustrator's paths share.
pub const STYLE_KEYS: [&str; 9] = [
    "fillColor",
    "strokeColor",
    "strokeWidth",
    "strokeCap",
    "strokeJoin",
    "miterLimit",
    "dashArray",
    "dashOffset",
    "fillRule",
];

/// Sets Paper.js's style property `key` to `value` in `style`, Paper.js's default for null, and
/// marks it in `map` as set.
fn set_style(
    suites: &Suites,
    style: &mut sdk::AIPathStyle,
    map: &mut sdk::AIPathStyleMap,
    key: &str,
    value: &Json,
) {
    let (stroke, stroke_map) = (&mut style.stroke, &mut map.stroke);
    match key {
        "fillColor" => {
            let fill = color(suites, value);
            style.fillPaint = fill.is_some() as _;
            map.fillPaint = 1;
            if let Some(fill) = fill {
                style.fill.color = fill;
                map.fill.color = color_map(&fill);
            }
        }
        "strokeColor" => {
            let color = color(suites, value);
            style.strokePaint = color.is_some() as _;
            map.strokePaint = 1;
            if let Some(color) = color {
                stroke.color = color;
                stroke_map.color = color_map(&color);
            }
        }
        "strokeWidth" => {
            stroke.width = value.as_f64().unwrap_or(1.0);
            stroke_map.width = 1;
        }
        "strokeCap" => {
            stroke.cap = match value.as_str() {
                Some("round") => sdk::AILineCap_kAIRoundCap,
                Some("square") => sdk::AILineCap_kAIProjectingCap,
                _ => sdk::AILineCap_kAIButtCap,
            };
            stroke_map.cap = 1;
        }
        "strokeJoin" => {
            stroke.join = match value.as_str() {
                Some("round") => sdk::AILineJoin_kAIRoundJoin,
                Some("bevel") => sdk::AILineJoin_kAIBevelJoin,
                _ => sdk::AILineJoin_kAIMiterJoin,
            };
            stroke_map.join = 1;
        }
        "miterLimit" => {
            stroke.miterLimit = value.as_f64().unwrap_or(10.0);
            stroke_map.miterLimit = 1;
        }
        "dashArray" => {
            let dashes: Vec<f32> = value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_f64)
                .map(|dash| dash as f32)
                .take(6)
                .collect();
            let dash = &mut stroke.dash;
            dash.length = dashes.len() as i16;
            dash.array = [0.0; 6];
            dash.array[..dashes.len()].copy_from_slice(&dashes);
            stroke_map.dash.length = 1;
            stroke_map.dash.array = [1; 6];
        }
        "dashOffset" => {
            stroke.dash.offset = value.as_f64().unwrap_or(0.0) as f32;
            stroke_map.dash.offset = 1;
        }
        "fillRule" => {
            style.evenodd = sdk::AIBoolean::from(value == "evenodd");
            map.evenodd = 1;
        }
        _ => {}
    }
}

/// The map that marks all of `color`'s fields as set.
fn color_map(color: &sdk::AIColor) -> sdk::AIColorMap {
    let mut map = sdk::AIColorMap {
        kind: 1,
        ..Default::default()
    };
    match color.kind {
        sdk::AIColorTag_kThreeColor => {
            map.c.rgb = sdk::AIThreeColorStyleMap {
                red: 1,
                green: 1,
                blue: 1,
            };
        }
        sdk::AIColorTag_kGrayColor => map.c.g = sdk::AIGrayColorStyleMap { gray: 1 },
        sdk::AIColorTag_kCustomColor => {
            map.c.c = sdk::AICustomColorStyleMap { color: 1, tint: 1 };
        }
        sdk::AIColorTag_kPattern => {
            map.c.p = sdk::AIPatternStyleMap {
                pattern: 1,
                shiftDist: 1,
                shiftAngle: 1,
                scale: 1,
                rotate: 1,
                reflect: 1,
                reflectAngle: 1,
                shearAngle: 1,
                shearAxis: 1,
                transform: 1,
            };
        }
        sdk::AIColorTag_kGradient => {
            map.c.b = sdk::AIGradientStyleMap {
                gradient: 1,
                gradientOrigin: 1,
                gradientAngle: 1,
                gradientLength: 1,
                matrix: 1,
                hiliteAngle: 1,
                hiliteLength: 1,
            };
        }
        _ => {}
    }
    map
}

/// A colour as Paper.js writes it: RGB components, or its type and components (`["gray", 0.5]`),
/// a gradient, which becomes a new gradient of the document's, a pattern of the document's, or a
/// global swatch's tint.
pub(super) fn color(suites: &Suites, json: &Json) -> Option<sdk::AIColor> {
    let mut values = json.as_array()?.as_slice();
    // Outside a dictionary, Paper.js names the class first:
    if values.first().and_then(Json::as_str) == Some("Color") {
        values = &values[1..];
    }
    // Paper.js leaves out the type of grays and RGB colours, which their lengths tell, with or
    // without alpha:
    let (kind, components) = match values.first()? {
        Json::String(kind) => (kind.as_str(), &values[1..]),
        _ if values.len() <= 2 => ("gray", values),
        _ => ("rgb", values),
    };
    match kind {
        "gradient" => return gradient(suites, components),
        "pattern" => return pattern(suites, components),
        "swatch" => return super::swatch::swatch_color(suites, components),
        _ => {}
    }
    let number = |index: usize| components.get(index).and_then(Json::as_f64);
    let mut color = sdk::AIColor::default();
    match kind {
        "rgb" => {
            color.kind = sdk::AIColorTag_kThreeColor;
            color.c.rgb = sdk::AIThreeColorStyle {
                red: number(0)?,
                green: number(1)?,
                blue: number(2)?,
            };
        }
        "gray" => {
            // Paper.js's gray is its lightness, Illustrator's the ink.
            color.kind = sdk::AIColorTag_kGrayColor;
            color.c.g = sdk::AIGrayColorStyle {
                gray: 1.0 - number(0)?,
            };
        }
        _ => return None,
    }
    Some(color)
}

/// A pattern colour from Paper.js's `[["@pattern/<name>"], matrix]`, for a pattern with a key.
fn pattern(suites: &Suites, values: &[Json]) -> Option<sdk::AIColor> {
    let key = values.first()?.get(0)?.as_str()?.strip_prefix('@')?;
    let mut matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    if let Some(values) = values.get(1).and_then(Json::as_array) {
        // Outside a dictionary, Paper.js names the class first:
        let values = values.iter().filter_map(Json::as_f64).collect::<Vec<_>>();
        matrix = values.try_into().ok()?;
    }
    super::pattern::pattern_color(suites, key, matrix)
}

/// A gradient colour from Paper.js's `[["Gradient", stops, radial], origin, destination,
/// highlight]`, each stop its colour, with its opacity, and its offset.
fn gradient(suites: &Suites, values: &[Json]) -> Option<sdk::AIColor> {
    let mut definition = values.first()?.as_array()?.as_slice();
    if definition.first().and_then(Json::as_str) == Some("Gradient") {
        definition = &definition[1..];
    }
    let stops = definition.first()?.as_array()?;
    let radial = definition.get(1).and_then(Json::as_bool) == Some(true);
    // Paper.js's y is Illustrator's, negated:
    let point = |index: usize| -> Option<(f64, f64)> {
        let point = values.get(index)?.as_array()?;
        Some((point.first()?.as_f64()?, -point.get(1)?.as_f64()?))
    };
    let last = stops.len().saturating_sub(1).max(1);
    let stops: Vec<_> = stops
        .iter()
        .enumerate()
        .map(|(n, stop)| {
            let stop_color = stop.get(0).unwrap_or(stop);
            let offset = stop.get(1).and_then(Json::as_f64);
            GradientStop {
                offset: offset.unwrap_or(n as f64 / last as f64),
                color: color(suites, stop_color).unwrap_or_default(),
                opacity: stop_color.get(3).and_then(Json::as_f64).unwrap_or(1.0),
            }
        })
        .collect();
    gradient_color(
        suites,
        radial,
        &stops,
        GradientPoints {
            origin: point(1)?,
            destination: point(2)?,
            highlight: point(3),
        },
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    )
}

/// A stop of a gradient: its offset from 0 to 1, its colour and its opacity.
pub struct GradientStop {
    pub offset: f64,
    pub color: sdk::AIColor,
    pub opacity: f64,
}

/// Where a gradient goes: from its origin to its destination (a radial one's centre and a point on
/// its circle), with a radial one's highlight.
pub struct GradientPoints {
    pub origin: (f64, f64),
    pub destination: (f64, f64),
    pub highlight: Option<(f64, f64)>,
}

/// A colour of a new gradient of the document's, linear or `radial`, with `stops`, at `points`
/// in the space that `matrix` (`[a, b, c, d, tx, ty]`) takes to the artwork's.
pub fn gradient_color(
    suites: &Suites,
    radial: bool,
    stops: &[GradientStop],
    points: GradientPoints,
    [a, b, c, d, tx, ty]: [f64; 6],
) -> Option<sdk::AIColor> {
    let GradientPoints {
        origin,
        destination,
        highlight,
    } = points;
    let polar = |(x, y): (f64, f64)| {
        let (dx, dy) = (x - origin.0, y - origin.1);
        (dy.atan2(dx).to_degrees(), dx.hypot(dy))
    };
    let (angle, length) = polar(destination);
    let gradient_suite = suites.gradient;
    let mut handle = std::ptr::null_mut();
    check(call!(gradient_suite.NewGradient(&mut handle))).ok()?;
    let kind = if radial {
        sdk::kRadialGradient
    } else {
        sdk::kLinearGradient
    };
    call!(gradient_suite.SetGradientType(handle, kind as i16));
    // A new gradient has two stops, which the first ones replace:
    for (n, stop) in stops.iter().enumerate() {
        let mut ai_stop = sdk::AIGradientStop {
            midPoint: 50.0,
            rampPoint: stop.offset * 100.0,
            color: stop.color,
            opacity: stop.opacity,
        };
        if n < 2 {
            call!(gradient_suite.SetNthGradientStop(handle, n as i16, &mut ai_stop));
        } else {
            call!(gradient_suite.InsertGradientStop(handle, n as i16, &mut ai_stop));
        }
    }
    let (hilite_angle, hilite_length) = match highlight {
        Some(highlight) if radial && length > 0.0 => {
            let (angle, distance) = polar(highlight);
            (angle, distance / length)
        }
        _ => (0.0, 0.0),
    };
    let mut ai_color = sdk::AIColor {
        kind: sdk::AIColorTag_kGradient,
        ..Default::default()
    };
    ai_color.c.b = sdk::AIGradientStyle {
        gradient: handle,
        gradientOrigin: sdk::AIRealPoint {
            h: origin.0,
            v: origin.1,
        },
        gradientAngle: angle,
        gradientLength: length,
        matrix: sdk::AIRealMatrix { a, b, c, d, tx, ty },
        hiliteAngle: hilite_angle,
        hiliteLength: hilite_length,
    };
    Some(ai_color)
}

/// Paper.js's shape `item`: its type, size and the radii of its corners.
fn shape(call: &mut dyn Call<Handle>, item: &Handle) -> Result<super::shape::Shape, Error> {
    let kind = call.get(item, "type")?;
    let kind = call.to_string(&kind)?;
    let size = handle(call.get(item, "size")?, "size")?;
    let [width, height] = numbers(call, &size, ["width", "height"])?;
    let radius = match call.get(item, "radius")? {
        Value::Number(radius) => (radius, radius),
        Value::Js(radius) => {
            let [x, y] = numbers(call, &radius, ["width", "height"])?;
            (x, y)
        }
        _ => (0.0, 0.0),
    };
    Ok(super::shape::Shape {
        kind,
        size: (width, height),
        radius,
    })
}

/// The values of `item`'s matrix.
fn matrix(call: &mut dyn Call<Handle>, item: &Handle) -> Result<[f64; 6], Error> {
    let matrix = handle(call.get(item, "matrix")?, "matrix")?;
    let values = handle(call.get(&matrix, "values")?, "values")?;
    numbers(call, &values, ["0", "1", "2", "3", "4", "5"])
}

/// Writes the shape `item` to its art: its geometry, as the path it is, and its paint.
fn write_shape(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
    geometry: bool,
    style: bool,
) -> Result<(), Error> {
    let json = export(call, item)?;
    let path = if geometry {
        let path = handle(
            method(call, item, "toPath", &[Value::Bool(false)])?,
            "toPath()",
        )?;
        Some(export(call, &path)?)
    } else {
        None
    };
    with_bridge(call, |bridge| {
        let suites = &bridge.suites;
        if let Some(path) = &path {
            write_segments(suites, art, &path[1])?;
        }
        if style {
            write_style(suites, art, &json[1])?;
            write_alpha(suites, art, &json[1])?;
        }
        Ok(())
    })?
}

/// Moves Illustrator's art of the host item `item`, an object Paper.js has no class for, by its
/// matrix, then has the project read the item again: its matrix is the identity again, as items
/// that apply their matrix have, so the next move starts from here.
fn write_host_item(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let matrix = matrix(call, item)?;
    if matrix == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
        return Ok(());
    }
    let columns = with_bridge(call, |bridge| {
        let suites = bridge.suites;
        // Illustrator's y axis points up, Paper.js's down:
        let [a, b, c, d, tx, ty] = matrix;
        transform(&suites, art, [a, -b, -c, d, tx, -ty])
            .map_err(|error| sdk_error(error, "moving art"))?;
        let keys = bridge
            .current_keys()
            .ok_or_else(|| Error::Script("no document".into()))?;
        let mut columns = super::read::columns(&suites, keys, &[art])
            .map_err(|error| sdk_error(error, "reading moved art"))?;
        for flags in &mut columns.flags {
            *flags |= super::read::CONTENT_CHANGED;
        }
        Ok::<_, Error>(columns)
    })??;
    let project = handle(call.get(item, "project")?, "project")?;
    let columns = super::columns_object(call, &columns)?;
    method(call, &project, "invalidate", &[Value::Js(columns)])?;
    Ok(())
}

/// Transforms `art` by `matrix`, in Illustrator's coordinates, with its paint.
pub(super) fn transform(
    suites: &Suites,
    art: sdk::AIArtHandle,
    matrix: [f64; 6],
) -> Result<(), sdk::ASErr> {
    let transform = crate::suites::OptionalSuite::<sdk::AITransformArtSuite>::acquire(
        suites.basic,
        sdk::kAITransformArtSuite,
        sdk::kAITransformArtSuiteVersion,
    )
    .ok_or(crate::suites::MISSING)?;
    let transform = transform.suite;
    let [a, b, c, d, tx, ty] = matrix;
    let mut matrix = sdk::AIRealMatrix { a, b, c, d, tx, ty };
    let options = sdk::AITransformArtOptions_kTransformObjects
        | sdk::AITransformArtOptions_kTransformChildren
        | sdk::AITransformArtOptions_kTransformEntireArtStyle;
    check(call!(transform.TransformArt(
        art,
        &mut matrix,
        1.0,
        options as i32
    )))
}

/// Writes whether `item` is visible, locked and selected, a guide and a clipping mask, and its
/// name.
fn write_attributes(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let visible = truthy(&call.get(item, "visible")?);
    let locked = truthy(&call.get(item, "locked")?);
    let selected = truthy(&call.get(item, "selected")?);
    let guide = truthy(&call.get(item, "guide")?);
    let clip_mask = truthy(&call.get(item, "clipMask")?);
    let class = call.get(item, "className")?;
    let is_path = call.to_string(&class)? == "Path";
    let name = match call.get(item, "name")? {
        Value::String(name) => name,
        _ => String::new(),
    };
    // Paper.js's text wrap is Illustrator's: the text of the area text below it flows around it.
    let wrap = match call.get(item, "textWrap")? {
        Value::Js(wrap) => {
            let offset = call.get(&wrap, "offset")?;
            let invert = call.get(&wrap, "invert")?;
            Some((call.to_number(&offset)?, truthy(&invert)))
        }
        _ => None,
    };
    with_bridge(call, |bridge| {
        let art_suite = bridge.suites.art;
        let mut attributes = 0;
        if wrap.is_some() {
            attributes |= sdk::AIArtUserAttr_kArtIsTextWrap;
        }
        if !visible {
            attributes |= sdk::AIArtUserAttr_kArtHidden;
        }
        if locked {
            attributes |= sdk::AIArtUserAttr_kArtLocked;
        }
        if selected {
            attributes |= sdk::AIArtUserAttr_kArtSelected;
        }
        let mut which = sdk::AIArtUserAttr_kArtHidden
            | sdk::AIArtUserAttr_kArtLocked
            | sdk::AIArtUserAttr_kArtSelected;
        // Illustrator wraps text around compound paths, not their paths:
        let compound = sdk::AIArtUserAttr_kArtPartOfCompound as i32;
        let mut part_of_compound = 0;
        sdk_result(
            call!(art_suite.GetArtUserAttr(art, compound, &mut part_of_compound)),
            "reading attributes",
        )?;
        if part_of_compound == 0 {
            which |= sdk::AIArtUserAttr_kArtIsTextWrap;
        }
        sdk_result(
            call!(art_suite.SetArtUserAttr(art, which as i32, attributes as i32)),
            "writing attributes",
        )?;
        // Only paths are guides in Illustrator:
        if is_path {
            let path_suite = bridge.suites.path;
            sdk_result(
                call!(path_suite.SetPathGuide(art, u8::from(guide))),
                "writing a guide",
            )?;
        }
        write_clip_mask(&bridge.suites, art, clip_mask)?;
        if let Some((offset, invert)) = wrap {
            sdk_result(
                call!(art_suite.SetArtTextWrapProperty(art, offset, u8::from(invert))),
                "writing the text wrap",
            )?;
        }
        let name = UnicodeString::new(bridge.suites.unicode_string, &name);
        sdk_result(call!(art_suite.SetArtName(art, name.raw())), "naming art")
    })?
}

/// Makes `art` its group's clipping mask, or not. Paper.js's groups are clipped by their child that
/// is one, Illustrator's need to be clipped for a child to be one, and to stop being so when none is.
fn write_clip_mask(suites: &Suites, art: sdk::AIArtHandle, clip_mask: bool) -> Result<(), Error> {
    let (art_suite, group_suite) = (suites.art, suites.group);
    let mask = sdk::AIArtUserAttr_kArtIsClipMask as i32;
    let mut attributes = 0;
    sdk_result(
        call!(art_suite.GetArtUserAttr(art, mask, &mut attributes)),
        "reading attributes",
    )?;
    if (attributes != 0) == clip_mask {
        return Ok(());
    }
    let mut parent = std::ptr::null_mut();
    sdk_result(
        call!(art_suite.GetArtParent(art, &mut parent)),
        "reading the parent",
    )?;
    if clip_mask {
        sdk_result(
            call!(group_suite.SetGroupClipped(parent, 1)),
            "clipping a group",
        )?;
        return sdk_result(
            call!(art_suite.SetArtUserAttr(art, mask, mask)),
            "making a clipping mask",
        );
    }
    sdk_result(
        call!(art_suite.SetArtUserAttr(art, mask, 0)),
        "releasing a clipping mask",
    )?;
    // The group stays clipped while another child is a mask:
    let mut child = std::ptr::null_mut();
    call!(art_suite.GetArtFirstChild(parent, &mut child));
    while !child.is_null() {
        let mut attributes = 0;
        call!(art_suite.GetArtUserAttr(child, mask, &mut attributes));
        if attributes != 0 {
            return Ok(());
        }
        let mut next = std::ptr::null_mut();
        call!(art_suite.GetArtSibling(child, &mut next));
        child = next;
    }
    sdk_result(
        call!(group_suite.SetGroupClipped(parent, 0)),
        "unclipping a group",
    )
}

/// Gives `art` the effects of `item`, when they differ: setting them makes Illustrator draw them
/// again, which runs the scripts' effects, once the script's run is over
/// (`Bridge::pending_effects`).
fn write_effects(
    call: &mut dyn Call<Handle>,
    item: &Handle,
    art: sdk::AIArtHandle,
) -> Result<(), Error> {
    let effects = effects(call, item)?;
    with_bridge(call, |bridge| {
        if crate::effects::art_effects(&bridge.suites, art)
            .map_err(|error| sdk_error(error, "reading effects"))?
            != effects
        {
            bridge.pending_effects.push((art, effects));
        }
        Ok(())
    })?
}

/// The item's effects as Paper.js JSON.
fn effects(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Vec<Json>, Error> {
    let Value::Js(list) = call.get(item, "effects")? else {
        return Ok(Vec::new());
    };
    let length = match call.get(&list, "length")? {
        Value::Number(length) => length as usize,
        _ => 0,
    };
    let mut effects = Vec::new();
    for index in 0..length {
        let effect @ Value::Js(_) = call.get(&list, &index.to_string())? else {
            continue;
        };
        let json = export_value(call, effect)?;
        // At the root, Paper.js names its class first:
        effects.push(match json {
            Json::Array(mut parts) if parts.len() == 2 => parts.swap_remove(1),
            json => json,
        });
    }
    Ok(effects)
}

/// Names the undo step the write-back made.
fn undo_text(suites: &Suites) {
    let undo = suites.undo;
    let (undo_text, redo_text) = (
        UnicodeString::new(suites.unicode_string, "Undo Script"),
        UnicodeString::new(suites.unicode_string, "Redo Script"),
    );
    call!(undo.SetUndoTextUS(undo_text.raw(), redo_text.raw()));
}

fn key_of(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Option<f64>, Error> {
    Ok(match call.get(item, "key")? {
        Value::Number(key) => Some(key),
        _ => None,
    })
}

fn art_of(call: &mut dyn Call<Handle>, key: f64) -> Result<Option<sdk::AIArtHandle>, Error> {
    with_bridge(call, |bridge: &mut Bridge| {
        bridge.current_keys().and_then(|keys| keys.art(key))
    })
}

fn children(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Vec<Handle>, Error> {
    let children = handle(call.get(item, "children")?, "children")?;
    let length = call.get(&children, "length")?;
    (0..call.to_number(&length)? as usize)
        .map(|index| handle(call.get(&children, &index.to_string())?, "child"))
        .collect()
}

/// The item as Paper.js JSON (`exportJSON()`), with what it shares (gradients, symbols) in place
/// of the references to it.
fn export(call: &mut dyn Call<Handle>, item: &Handle) -> Result<Json, Error> {
    let json = method(call, item, "exportJSON", &[])?;
    exported(call, &json)
}

/// A Paper.js value as JSON, as `exportJSON()` writes it, with what's shared in place of the
/// references to it.
pub fn export_value(call: &mut dyn Call<Handle>, value: Value<Handle>) -> Result<Json, Error> {
    let paper = with_bridge(call, |bridge| bridge.paper.clone())?
        .ok_or_else(|| Error::Script("the bridge has no Paper.js".into()))?;
    let json = method(call, &paper, "exportJSON", &[value])?;
    exported(call, &json)
}

/// Paper.js's JSON string `json` (`exportJSON()`'s) as JSON, with what's shared (gradients,
/// symbols) in place of the references to it.
pub fn exported(call: &mut dyn Call<Handle>, json: &Value<Handle>) -> Result<Json, Error> {
    let json: Json = serde_json::from_str(&call.to_string(json)?)
        .map_err(|error| Error::Script(error.to_string()))?;
    // Paper.js puts what's shared in a dictionary first: `[["dictionary", {...}], item]`.
    match json.as_array().map(Vec::as_slice) {
        Some([Json::Array(dictionary), item])
            if dictionary.first().and_then(Json::as_str) == Some("dictionary") =>
        {
            let entries = dictionary.get(1).cloned().unwrap_or_default();
            // A shared value exported itself is its class and its entry: `["Gradient", "#3"]`.
            let item = match item.as_array().map(Vec::as_slice) {
                Some([Json::String(_), Json::String(reference)]) if reference.starts_with('#') => {
                    &entries[reference.as_str()]
                }
                _ => item,
            };
            Ok(inlined(item, &entries))
        }
        _ => Ok(json),
    }
}

/// `json` with its references to the `dictionary`'s entries (`["#3"]`) replaced by them.
fn inlined(json: &Json, dictionary: &Json) -> Json {
    match json {
        Json::Array(items) => match items.as_slice() {
            [Json::String(reference)] if reference.starts_with('#') => {
                inlined(&dictionary[reference.as_str()], dictionary)
            }
            _ => Json::Array(items.iter().map(|item| inlined(item, dictionary)).collect()),
        },
        Json::Object(map) => Json::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), inlined(value, dictionary)))
                .collect(),
        ),
        _ => json.clone(),
    }
}

fn sdk_result(error: sdk::ASErr, doing: &str) -> Result<(), Error> {
    check(error).map_err(|error| sdk_error(error, doing))
}

pub(super) fn sdk_error(error: sdk::ASErr, doing: &str) -> Error {
    Error::Script(format!(
        "{doing} failed: {}",
        crate::suites::error_name(error)
    ))
}
