//! Writes what scripts make into the document: for now, new paths, as Illustrator paths in the
//! current layer.

use illustrator_sdk as sdk;
use serde_json::Value as Json;

use crate::suites::{Suites, call, check};

/// A path a script made, from its Paper.js JSON (`item.exportJSON()`): segments as points and
/// absolute handles, in Paper.js's coordinates.
pub struct NewPath {
    segments: Vec<[[f64; 2]; 3]>,
    closed: bool,
    fill: Option<sdk::AIColor>,
    stroke: Option<sdk::AIColor>,
    stroke_width: f64,
}

impl NewPath {
    /// The path in `json`, `["Path", { segments, closed, fillColor, strokeColor, strokeWidth }]`.
    pub fn from_json(json: &Json) -> Option<Self> {
        let props = json.get(1)?;
        let segments = props["segments"]
            .as_array()?
            .iter()
            .map(segment)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            segments,
            closed: props["closed"].as_bool().unwrap_or(false),
            fill: color(&props["fillColor"]),
            stroke: color(&props["strokeColor"]),
            stroke_width: props["strokeWidth"].as_f64().unwrap_or(1.0),
        })
    }
}

/// A segment as Paper.js writes it: a point `[x, y]`, or `[point, handleIn, handleOut]` with
/// handles relative to the point.
fn segment(json: &Json) -> Option<[[f64; 2]; 3]> {
    let point = |json: &Json| Some([json.get(0)?.as_f64()?, json.get(1)?.as_f64()?]);
    match json.get(0)? {
        Json::Array(_) => {
            let p = point(&json[0])?;
            let (i, o) = (point(&json[1])?, point(&json[2])?);
            Some([p, [p[0] + i[0], p[1] + i[1]], [p[0] + o[0], p[1] + o[1]]])
        }
        _ => {
            let p = point(json)?;
            Some([p, p, p])
        }
    }
}

/// A colour as Paper.js writes it: RGB components, or its type and components (`["gray", 0.5]`).
fn color(json: &Json) -> Option<sdk::AIColor> {
    let values = json.as_array()?;
    let (kind, components) = match values.first()? {
        Json::String(kind) => (kind.as_str(), &values[1..]),
        _ => ("rgb", &values[..]),
    };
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

/// Creates `path` on top of the current layer, and returns its art.
pub fn create(suites: &Suites, path: &NewPath) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let (art_suite, path_suite, style_suite) = (suites.art, suites.path, suites.path_style);
    let mut art = std::ptr::null_mut();
    check(call!(art_suite.NewArt(
        sdk::AIArtType_kPathArt as i16,
        sdk::AIPaintOrder_kPlaceAboveAll as i16,
        std::ptr::null_mut(),
        &mut art,
    )))?;
    // Illustrator's y axis points up, Paper.js's down.
    let point = |[x, y]: [f64; 2]| sdk::AIRealPoint { h: x, v: -y };
    let segments: Vec<sdk::AIPathSegment> = path
        .segments
        .iter()
        .map(|&[p, i, o]| sdk::AIPathSegment {
            p: point(p),
            in_: point(i),
            out: point(o),
            corner: 0,
        })
        .collect();
    let count = i16::try_from(segments.len()).map_err(|_| sdk::kSPUnimplementedError)?;
    check(call!(path_suite.SetPathSegments(
        art,
        0,
        count,
        segments.as_ptr()
    )))?;
    check(call!(path_suite.SetPathClosed(art, path.closed as _)))?;

    let mut style = sdk::AIPathStyle::default();
    let mut has_advanced_fill = 0;
    check(call!(style_suite.GetPathStyle(
        art,
        &mut style,
        &mut has_advanced_fill
    )))?;
    style.fillPaint = path.fill.is_some() as _;
    if let Some(fill) = path.fill {
        style.fill.color = fill;
    }
    style.strokePaint = path.stroke.is_some() as _;
    if let Some(stroke) = path.stroke {
        style.stroke.color = stroke;
        style.stroke.width = path.stroke_width;
    }
    check(call!(style_suite.SetPathStyle(art, &style)))?;
    Ok(art)
}

/// Redraws the document once scripts changed it.
pub fn redraw(suites: &Suites) {
    let document = suites.document;
    call!(document.RedrawDocument());
}
