//! The document as Paper.js reads it through its host: the records of a container's children, as
//! columns, and each item's content as Paper.js JSON. Illustrator's y axis points up, Paper.js's
//! down: y is negated both ways.

use illustrator_sdk as sdk;
use serde_json::{Map, Value as Json, json};

use super::keys::Keys;
use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

/// The Paper.js classes of the records' `types`.
pub const TYPE_NAMES: [&str; 10] = [
    "Layer",
    "Group",
    "Path",
    "CompoundPath",
    "HostItem",
    "PointText",
    "AreaText",
    "PathText",
    "SymbolItem",
    "Raster",
];
const LAYER: u8 = 0;
const GROUP: u8 = 1;
pub const PATH: u8 = 2;
const COMPOUND_PATH: u8 = 3;
pub const POINT_TEXT: u8 = 5;
pub const AREA_TEXT: u8 = 6;
pub const PATH_TEXT: u8 = 7;
const SYMBOL_ITEM: u8 = 8;
const RASTER: u8 = 9;

/// Record flags for `project.invalidate()`: the item's own content changed, and a container's
/// child list.
pub const CONTENT_CHANGED: u16 = 16;
pub const CHILDREN_CHANGED: u16 = 32;

/// Whether art of `kind` has children.
pub fn is_container(kind: u8) -> bool {
    matches!(kind, LAYER | GROUP | COMPOUND_PATH)
}
const HOST_ITEM: u8 = 4;

/// Record flags, as Paper.js reads them.
mod flags {
    pub const SELECTED: u16 = 1;
    pub const VISIBLE: u16 = 2;
    pub const LOCKED: u16 = 4;
    pub const STROKE_SCALING: u16 = 8;
    pub const CLIP_MASK: u16 = 64;
    pub const GUIDE: u16 = 128;
}

/// The records of a container's children, bottom first.
#[derive(Default)]
pub struct Columns {
    pub keys: Vec<f64>,
    pub types: Vec<u8>,
    pub flags: Vec<u16>,
    /// Names by record index.
    pub names: Vec<(usize, String)>,
}

/// The art of the document's layers, bottom first.
pub fn layers(suites: &Suites) -> Result<Vec<sdk::AIArtHandle>, sdk::ASErr> {
    let (layer_suite, art_suite) = (suites.layer, suites.art);
    let mut count = 0;
    check(call!(layer_suite.CountLayers(&mut count)))?;
    let mut layers = Vec::new();
    // The first layer is the top one.
    for index in (0..count).rev() {
        let (mut layer, mut art) = (std::ptr::null_mut(), std::ptr::null_mut());
        check(call!(layer_suite.GetNthLayer(index, &mut layer)))?;
        check(call!(art_suite.GetFirstArtOfLayer(layer, &mut art)))?;
        layers.push(art);
    }
    Ok(layers)
}

/// The children of `art`, bottom first.
pub fn children(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Result<Vec<sdk::AIArtHandle>, sdk::ASErr> {
    let art_suite = suites.art;
    let mut children = Vec::new();
    let mut child = std::ptr::null_mut();
    check(call!(art_suite.GetArtFirstChild(art, &mut child)))?;
    while !child.is_null() {
        children.push(child);
        let mut next = std::ptr::null_mut();
        check(call!(art_suite.GetArtSibling(child, &mut next)))?;
        child = next;
    }
    // The first child is the top one.
    children.reverse();
    Ok(children)
}

/// The records of `arts`.
pub fn columns(
    suites: &Suites,
    keys: &mut Keys,
    arts: &[sdk::AIArtHandle],
) -> Result<Columns, sdk::ASErr> {
    let mut columns = Columns::default();
    for (index, &art) in arts.iter().enumerate() {
        columns.keys.push(keys.key(art)?);
        columns.types.push(kind(suites, art)?);
        columns.flags.push(record_flags(suites, art)?);
        let name = name(suites, art)?;
        if !name.is_empty() {
            columns.names.push((index, name));
        }
    }
    Ok(columns)
}

/// The Paper.js class of `art`, as an index into [`TYPE_NAMES`].
pub fn kind(suites: &Suites, art: sdk::AIArtHandle) -> Result<u8, sdk::ASErr> {
    let art_suite = suites.art;
    let mut kind = 0;
    check(call!(art_suite.GetArtType(art, &mut kind)))?;
    Ok(match i32::from(kind) {
        sdk::AIArtType_kGroupArt => {
            let mut is_layer = 0;
            check(call!(art_suite.IsArtLayerGroup(art, &mut is_layer)))?;
            if is_layer != 0 { LAYER } else { GROUP }
        }
        sdk::AIArtType_kPathArt => PATH,
        sdk::AIArtType_kCompoundPathArt => COMPOUND_PATH,
        sdk::AIArtType_kTextFrameArt => super::text::kind(suites, art).unwrap_or(HOST_ITEM),
        sdk::AIArtType_kSymbolArt => SYMBOL_ITEM,
        sdk::AIArtType_kRasterArt => RASTER,
        sdk::AIArtType_kPlacedArt if super::placed::is_image(suites, art) => RASTER,
        _ => HOST_ITEM,
    })
}

fn record_flags(suites: &Suites, art: sdk::AIArtHandle) -> Result<u16, sdk::ASErr> {
    let (art_suite, path_suite) = (suites.art, suites.path);
    let mut attributes = 0;
    let which = (sdk::AIArtUserAttr_kArtSelected
        | sdk::AIArtUserAttr_kArtHidden
        | sdk::AIArtUserAttr_kArtLocked
        | sdk::AIArtUserAttr_kArtIsClipMask) as i32;
    check(call!(art_suite.GetArtUserAttr(art, which, &mut attributes)))?;
    let has = |attribute: u32| attributes & attribute as i32 != 0;
    let mut flags = flags::STROKE_SCALING;
    for (attribute, flag) in [
        (sdk::AIArtUserAttr_kArtSelected, flags::SELECTED),
        (sdk::AIArtUserAttr_kArtLocked, flags::LOCKED),
        (sdk::AIArtUserAttr_kArtIsClipMask, flags::CLIP_MASK),
    ] {
        if has(attribute) {
            flags |= flag;
        }
    }
    if !has(sdk::AIArtUserAttr_kArtHidden) {
        flags |= flags::VISIBLE;
    }
    if kind(suites, art)? == PATH {
        let mut guide = 0;
        check(call!(path_suite.GetPathGuide(art, &mut guide)))?;
        if guide != 0 {
            flags |= flags::GUIDE;
        }
    }
    Ok(flags)
}

/// The name the user gave `art`, empty when it has its default one.
fn name(suites: &Suites, art: sdk::AIArtHandle) -> Result<String, sdk::ASErr> {
    let art_suite = suites.art;
    let mut name = UnicodeString::empty(suites.unicode_string);
    let mut is_default = 0;
    check(call!(art_suite.GetArtName(
        art,
        name.raw_mut(),
        &mut is_default
    )))?;
    Ok(if is_default != 0 {
        String::new()
    } else {
        name.text()
    })
}

/// The content of `art` as Paper.js JSON (`importJSON` form).
pub fn content(suites: &Suites, art: sdk::AIArtHandle) -> Result<Json, sdk::ASErr> {
    Ok(match kind(suites, art)? {
        LAYER => json!(["Layer", {}]),
        GROUP => json!(["Group", {}]),
        PATH => {
            let mut props = path_geometry(suites, art)?;
            style(suites, art, &mut props)?;
            super::alpha::add(suites, art, &mut props);
            json!(["Path", props])
        }
        COMPOUND_PATH => {
            let paths = children(suites, art)?;
            let mut props = Map::new();
            // The compound path's paint is its paths'.
            if let Some(&first) = paths.first() {
                style(suites, first, &mut props)?;
            }
            super::alpha::add(suites, art, &mut props);
            let children = paths
                .iter()
                .map(|&path| path_geometry(suites, path).map(|props| json!(["Path", props])))
                .collect::<Result<Vec<_>, _>>()?;
            props.insert("children".into(), Json::Array(children));
            json!(["CompoundPath", props])
        }
        kind @ (POINT_TEXT | AREA_TEXT | PATH_TEXT) => json!([
            TYPE_NAMES[usize::from(kind)],
            super::text::properties(suites, art, kind)?
        ]),
        SYMBOL_ITEM => json!(["SymbolItem", super::symbol::properties(suites, art)?]),
        RASTER => json!(["Raster", super::raster::properties(suites, art)?]),
        _ => json!(["HostItem", {}]),
    })
}

/// The content of `art` (`content()`) with its script effects, which an effect's input art leaves
/// out, as they apply to it after.
pub fn with_effects(suites: &Suites, art: sdk::AIArtHandle) -> Result<Json, sdk::ASErr> {
    let mut json = content(suites, art)?;
    let effects = crate::effects::art_effects(suites, art)?;
    if !effects.is_empty()
        && let Some(props) = json.get_mut(1).and_then(Json::as_object_mut)
    {
        props.insert("effects".into(), Json::Array(effects));
    }
    Ok(json)
}

/// `art` and what's in it as Paper.js JSON, as `importJSON()` reads it: groups with their
/// children; `None` for art Paper.js has no class for.
pub fn tree(suites: &Suites, art: sdk::AIArtHandle) -> Result<Option<Json>, sdk::ASErr> {
    Ok(match kind(suites, art)? {
        LAYER | GROUP => {
            let children = children(suites, art)?
                .into_iter()
                .filter_map(|child| tree(suites, child).transpose())
                .collect::<Result<Vec<_>, _>>()?;
            Some(json!(["Group", { "children": children }]))
        }
        PATH | COMPOUND_PATH => {
            let mut json = content(suites, art)?;
            if let Some(props) = json.get_mut(1).and_then(Json::as_object_mut) {
                let art_suite = suites.art;
                let mut attributes = 0;
                let mask = sdk::AIArtUserAttr_kArtIsClipMask as i32;
                check(call!(art_suite.GetArtUserAttr(art, mask, &mut attributes)))?;
                props.insert("clipMask".into(), Json::Bool(attributes != 0));
            }
            Some(json)
        }
        _ => None,
    })
}

/// A path's segments, as Paper.js writes them (handles relative), and whether it's closed.
pub fn path_geometry(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Result<Map<String, Json>, sdk::ASErr> {
    let path_suite = suites.path;
    let mut count = 0;
    check(call!(path_suite.GetPathSegmentCount(art, &mut count)))?;
    let mut segments = vec![sdk::AIPathSegment::default(); count.max(0) as usize];
    if count > 0 {
        check(call!(path_suite.GetPathSegments(
            art,
            0,
            count,
            segments.as_mut_ptr()
        )))?;
    }
    let mut closed = 0;
    check(call!(path_suite.GetPathClosed(art, &mut closed)))?;
    let segments = segments
        .iter()
        .map(|segment| {
            let p = segment.p;
            let relative = |q: sdk::AIRealPoint| json!([q.h - p.h, -(q.v - p.v)]);
            json!([[p.h, -p.v], relative(segment.in_), relative(segment.out)])
        })
        .collect();
    let mut props = Map::new();
    props.insert("segments".into(), Json::Array(segments));
    props.insert("closed".into(), Json::Bool(closed != 0));
    Ok(props)
}

/// The paint of the path `art`: fill and stroke, as Paper.js's style properties.
fn style(
    suites: &Suites,
    art: sdk::AIArtHandle,
    props: &mut Map<String, Json>,
) -> Result<(), sdk::ASErr> {
    let style_suite = suites.path_style;
    let mut style = sdk::AIPathStyle::default();
    let mut has_advanced_fill = 0;
    check(call!(style_suite.GetPathStyle(
        art,
        &mut style,
        &mut has_advanced_fill
    )))?;
    props.extend(style_props(suites, &style));
    Ok(())
}

/// The style new art takes, Illustrator's current one (the selection's, when there is one), as
/// Paper.js's style properties: those the selection doesn't share left out.
pub fn current_style(suites: &Suites) -> Result<Map<String, Json>, sdk::ASErr> {
    let style_suite = suites.path_style;
    let mut style = sdk::AIPathStyle::default();
    let mut map = sdk::AIPathStyleMap::default();
    let mut has_advanced_fill = 0;
    check(call!(style_suite.GetCurrentPathStyle(
        &mut style,
        &mut map,
        std::ptr::null_mut(),
        &mut has_advanced_fill
    )))?;
    let mut props = style_props(suites, &style);
    let stroke = &map.stroke;
    let known = [
        (
            "fillColor",
            is_shared(
                style.fillPaint,
                map.fillPaint,
                &style.fill.color,
                &map.fill.color,
            ),
        ),
        (
            "strokeColor",
            is_shared(
                style.strokePaint,
                map.strokePaint,
                &style.stroke.color,
                &map.stroke.color,
            ),
        ),
        ("strokeWidth", stroke.width),
        ("strokeCap", stroke.cap),
        ("strokeJoin", stroke.join),
        ("miterLimit", stroke.miterLimit),
        ("dashArray", stroke.dash.length),
        ("dashOffset", stroke.dash.offset),
        ("fillRule", map.evenodd),
    ];
    for (key, is_known) in known {
        if is_known == 0 {
            props.remove(key);
        }
    }
    Ok(props)
}

/// Whether the selection shares whether it's `painted`, as `painted_map` tells, and when it is,
/// every part of `color` that Paper.js reads, as `map` tells.
fn is_shared(
    painted: sdk::AIBoolean,
    painted_map: sdk::AIBoolean,
    color: &sdk::AIColor,
    map: &sdk::AIColorMap,
) -> sdk::AIBoolean {
    if painted_map == 0 || painted == 0 {
        return painted_map;
    }
    // SAFETY: the union's field is the one `color.kind` names, as `map`'s is.
    let parts = unsafe {
        let c = &map.c;
        match color.kind {
            sdk::AIColorTag_kGrayColor => vec![c.g.gray],
            sdk::AIColorTag_kThreeColor => vec![c.rgb.red, c.rgb.green, c.rgb.blue],
            sdk::AIColorTag_kFourColor => vec![c.f.cyan, c.f.magenta, c.f.yellow, c.f.black],
            sdk::AIColorTag_kGradient => {
                let b = c.b;
                vec![
                    b.gradient,
                    b.gradientOrigin,
                    b.gradientAngle,
                    b.gradientLength,
                    b.matrix,
                    b.hiliteAngle,
                    b.hiliteLength,
                ]
            }
            sdk::AIColorTag_kPattern => vec![c.p.pattern, c.p.transform],
            sdk::AIColorTag_kCustomColor => vec![c.c.color, c.c.tint],
            _ => vec![],
        }
    };
    sdk::AIBoolean::from(map.kind != 0 && parts.iter().all(|&part| part != 0))
}

/// The paint of `style` as Paper.js's style properties, the stroke's also without a stroke colour,
/// as Paper.js keeps them too.
pub fn style_props(suites: &Suites, style: &sdk::AIPathStyle) -> Map<String, Json> {
    let (fill, stroke) = (&style.fill, &style.stroke);
    let paint = |painted: sdk::AIBoolean, color| {
        if painted != 0 {
            self::color(suites, color)
        } else {
            Json::Null
        }
    };
    let cap = match stroke.cap {
        sdk::AILineCap_kAIRoundCap => "round",
        sdk::AILineCap_kAIProjectingCap => "square",
        _ => "butt",
    };
    let join = match stroke.join {
        sdk::AILineJoin_kAIRoundJoin => "round",
        sdk::AILineJoin_kAIBevelJoin => "bevel",
        _ => "miter",
    };
    let dashes = &stroke.dash.array[..stroke.dash.length.clamp(0, 6) as usize];
    [
        ("fillColor", paint(style.fillPaint, &fill.color)),
        ("strokeColor", paint(style.strokePaint, &stroke.color)),
        ("strokeWidth", json!(stroke.width)),
        ("strokeCap", json!(cap)),
        ("strokeJoin", json!(join)),
        ("miterLimit", json!(stroke.miterLimit)),
        ("dashArray", json!(dashes)),
        ("dashOffset", json!(stroke.dash.offset)),
        (
            "fillRule",
            json!(if style.evenodd != 0 {
                "evenodd"
            } else {
                "nonzero"
            }),
        ),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

/// A colour as Paper.js writes it: RGB components, `["gray", lightness]`, a gradient, a pattern, or
/// a tint of a global swatch. CMYK becomes RGB.
pub fn color(suites: &Suites, color: &sdk::AIColor) -> Json {
    // SAFETY: the union's field is the one `kind` names.
    unsafe {
        match color.kind {
            sdk::AIColorTag_kGrayColor => json!(["gray", 1.0 - color.c.g.gray]),
            sdk::AIColorTag_kThreeColor => {
                json!([color.c.rgb.red, color.c.rgb.green, color.c.rgb.blue])
            }
            sdk::AIColorTag_kFourColor => {
                let f = color.c.f;
                let channel = |c: f64| (1.0 - c) * (1.0 - f.black);
                json!([channel(f.cyan), channel(f.magenta), channel(f.yellow)])
            }
            sdk::AIColorTag_kGradient => gradient(suites, &color.c.b).unwrap_or(Json::Null),
            sdk::AIColorTag_kPattern => {
                super::pattern::color(suites, &color.c.p).unwrap_or(Json::Null)
            }
            sdk::AIColorTag_kCustomColor => {
                super::swatch::color(suites, &color.c.c).unwrap_or(Json::Null)
            }
            _ => Json::Null,
        }
    }
}

/// A gradient colour as Paper.js writes it: `["gradient", ["Gradient", stops, radial], origin,
/// destination, highlight]`, each stop its colour, with its opacity, and its offset, and the
/// points in Paper.js's coordinates.
fn gradient(suites: &Suites, style: &sdk::AIGradientStyle) -> Option<Json> {
    let gradient_suite = suites.gradient;
    let (mut kind, mut count) = (0, 0);
    check(call!(
        gradient_suite.GetGradientType(style.gradient, &mut kind)
    ))
    .ok()?;
    check(call!(
        gradient_suite.GetGradientStopCount(style.gradient, &mut count)
    ))
    .ok()?;
    let mut stops = Vec::new();
    for n in 0..count {
        let mut stop = sdk::AIGradientStop::default();
        check(call!(gradient_suite.GetNthGradientStop(
            style.gradient,
            n,
            &mut stop
        )))
        .ok()?;
        let mut stop_color = color(suites, &stop.color);
        if stop.opacity < 1.0
            && let Some(components) = stop_color.as_array_mut()
        {
            components.push(json!(stop.opacity));
        }
        stops.push(json!([stop_color, stop.rampPoint / 100.0]));
    }
    let radial = kind == sdk::kRadialGradient as i16;
    // Illustrator's origin, angle and length, and its highlight's, in the gradient's matrix:
    let at = |angle: f64, length: f64| {
        let radians = angle.to_radians();
        let o = style.gradientOrigin;
        (o.h + length * radians.cos(), o.v + length * radians.sin())
    };
    let m = &style.matrix;
    let point = |(x, y): (f64, f64)| json!([m.a * x + m.c * y + m.tx, -(m.b * x + m.d * y + m.ty)]);
    let origin = point(at(0.0, 0.0));
    let destination = point(at(style.gradientAngle, style.gradientLength));
    let mut json = vec![
        json!("gradient"),
        json!(["Gradient", stops, radial]),
        origin,
        destination,
    ];
    if radial && style.hiliteLength != 0.0 {
        json.push(point(at(
            style.hiliteAngle,
            style.hiliteLength * style.gradientLength,
        )));
    }
    Some(Json::Array(json))
}

/// The boxes of `art`, as Paper.js reads them: bounds, stroke bounds and handle bounds, each as
/// x, y, width, height.
pub fn bounds(suites: &Suites, art: sdk::AIArtHandle) -> Result<[f64; 12], sdk::ASErr> {
    let art_suite = suites.art;
    let mut boxes = [0.0; 12];
    let options = [
        sdk::AIArtBoundsOptions_kNoStrokeBounds,
        sdk::AIArtBoundsOptions_kVisibleBounds,
        sdk::AIArtBoundsOptions_kControlBounds,
    ];
    for (index, flags) in options.into_iter().enumerate() {
        let mut rect = sdk::AIRealRect::default();
        check(call!(art_suite.GetArtTransformBounds(
            art,
            std::ptr::null_mut(),
            flags as i32,
            &mut rect
        )))?;
        boxes[index * 4..index * 4 + 4].copy_from_slice(&[
            rect.left,
            -rect.top,
            rect.right - rect.left,
            rect.top - rect.bottom,
        ]);
    }
    Ok(boxes)
}

/// The art from the layer down to `art`'s parent.
pub fn ancestors(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Result<Vec<sdk::AIArtHandle>, sdk::ASErr> {
    let art_suite = suites.art;
    let mut ancestors = Vec::new();
    let mut current = art;
    loop {
        let mut parent = std::ptr::null_mut();
        check(call!(art_suite.GetArtParent(current, &mut parent)))?;
        if parent.is_null() {
            break;
        }
        ancestors.push(parent);
        current = parent;
    }
    ancestors.reverse();
    Ok(ancestors)
}
