//! Placed images, which Illustrator links to their files, as Paper.js's linked rasters: their size
//! and matrix as raster art has them, the file's URL as `linked`, and their pixels as an embedded
//! copy has them. Placed PDF and Illustrator files are no images, and stay host items.

use illustrator_sdk as sdk;
use serde_json::{Map, Value as Json, json};

use crate::suites::{MISSING, OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

fn suite(suites: &Suites) -> Result<OptionalSuite<sdk::AIPlacedSuite>, sdk::ASErr> {
    OptionalSuite::acquire(
        suites.basic,
        sdk::kAIPlacedSuite,
        sdk::kAIPlacedSuiteVersion,
    )
    .ok_or(MISSING)
}

/// Whether `art` is placed art that shows an image.
pub fn is_image(suites: &Suites, art: sdk::AIArtHandle) -> bool {
    image_info(suites, art).is_ok()
}

/// The image's raster record: its size in pixels.
fn image_info(suites: &Suites, art: sdk::AIArtHandle) -> Result<sdk::AIRasterRecord, sdk::ASErr> {
    let placed = suite(suites)?;
    let placed = placed.suite;
    let (mut info, mut is_raster) = (sdk::AIRasterRecord::default(), 0);
    check(call!(placed.GetRasterInfo(art, &mut info, &mut is_raster)))?;
    if is_raster == 0 || info.bounds.right <= 0 || info.bounds.bottom <= 0 {
        return Err(sdk::kSPBadParameterError);
    }
    Ok(info)
}

/// The placed image `art` as Paper.js JSON's properties: its matrix, its size, and its file's URL.
pub fn properties(suites: &Suites, art: sdk::AIArtHandle) -> Result<Map<String, Json>, sdk::ASErr> {
    let info = image_info(suites, art)?;
    let (width, height) = (info.bounds.right, info.bounds.bottom);
    let matrix = raster_matrix(suites, art, width, height)?;
    let mut props = Map::new();
    props.insert("applyMatrix".into(), json!(false));
    props.insert(
        "matrix".into(),
        json!(super::raster::paper_matrix(matrix, width, height)),
    );
    props.insert("size".into(), json!(["Size", width, height]));
    props.insert("linked".into(), json!(url(suites, art)?));
    Ok(props)
}

/// The pixels of the placed image `art`, from an embedded copy of it.
pub fn pixels(suites: &Suites, art: sdk::AIArtHandle) -> Result<(u32, u32, Vec<u8>), sdk::ASErr> {
    let art_suite = suites.art;
    let mut copy = std::ptr::null_mut();
    check(call!(art_suite.DuplicateArt(
        art,
        sdk::AIPaintOrder_kPlaceAbove as i16,
        art,
        &mut copy
    )))?;
    let native = embedded(suites, copy);
    let pixels = native.and_then(|native| super::raster::pixels(suites, native));
    for art in [native.ok(), Some(copy)].into_iter().flatten() {
        if is_valid(suites, art) {
            call!(art_suite.DisposeArt(art));
        }
    }
    pixels
}

/// Gives the placed image `art` Paper.js's `matrix`.
pub fn write_matrix(
    suites: &Suites,
    art: sdk::AIArtHandle,
    matrix: [f64; 6],
) -> Result<(), sdk::ASErr> {
    let info = image_info(suites, art)?;
    let (width, height) = (info.bounds.right, info.bounds.bottom);
    let [a, b, c, d, tx, ty] = super::raster::raster_matrix(matrix, width, height);
    // Illustrator's placed matrix takes the image's points, not its pixels:
    let (sx, sy) = points_per_pixel(suites, art, width, height)?;
    let mut matrix = sdk::AIRealMatrix {
        a: a / sx,
        b: b / sx,
        c: c / sy,
        d: d / sy,
        tx,
        ty,
    };
    let placed = suite(suites)?;
    let placed = placed.suite;
    check(call!(placed.SetPlacedMatrix(art, &mut matrix)))
}

/// Embeds the placed image `art` as Illustrator's Embed does; the embedded art, which keeps the
/// placed art's UID, and so its key.
pub fn embed(suites: &Suites, art: sdk::AIArtHandle) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let native = embedded(suites, art)?;
    let (art_suite, uid_utils) = (suites.art, suites.uid_utils);
    if is_valid(suites, art) {
        check(call!(uid_utils.TransferArtUID(art, native)))?;
        check(call!(art_suite.DisposeArt(art)))?;
    }
    Ok(native)
}

/// Places the image file at `url`, linked, by `order` and `prep` as `NewArt` places art.
pub fn place(
    suites: &Suites,
    url: &str,
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let path = url
        .strip_prefix("file://")
        .ok_or(sdk::kSPBadParameterError)?;
    let file = FilePath::from(suites, &decode(path))?;
    let placed = suite(suites)?;
    let placed = placed.suite;
    let mut request = sdk::AIPlaceRequestData {
        // kVanillaPlace, linked (1):
        m_lPlaceMode: 0,
        m_pFilePath: &file.raw,
        m_filemethod: 1,
        ..Default::default()
    };
    check(call!(placed.ExecPlaceRequest(&mut request)))?;
    let art = request.m_hNewArt;
    if art.is_null() || !is_image(suites, art) {
        return Err(sdk::kSPBadParameterError);
    }
    let art_suite = suites.art;
    check(call!(art_suite.ReorderArt(art, order, prep)))?;
    Ok(art)
}

/// Whether `art` still exists: making art native can replace it.
fn is_valid(suites: &Suites, art: sdk::AIArtHandle) -> bool {
    let art_suite = suites.art;
    // SAFETY: the suite's function, which checks any handle.
    art_suite
        .ValidArt
        .is_some_and(|valid| unsafe { valid(art, 1) } != 0)
}

/// The embedded art of the placed art `art`, which Illustrator puts in its place.
fn embedded(suites: &Suites, art: sdk::AIArtHandle) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let placed = suite(suites)?;
    let placed = placed.suite;
    let mut native = std::ptr::null_mut();
    check(call!(placed.MakePlacedObjectNative(art, &mut native, 0)))?;
    if native.is_null() {
        return Err(sdk::kSPBadParameterError);
    }
    Ok(native)
}

/// Illustrator's matrix of the image's pixels, as raster art has it.
fn raster_matrix(
    suites: &Suites,
    art: sdk::AIArtHandle,
    width: i32,
    height: i32,
) -> Result<sdk::AIRealMatrix, sdk::ASErr> {
    let placed = suite(suites)?;
    let placed = placed.suite;
    let mut m = sdk::AIRealMatrix::default();
    check(call!(placed.GetPlacedMatrix(art, &mut m)))?;
    let (sx, sy) = points_per_pixel(suites, art, width, height)?;
    Ok(sdk::AIRealMatrix {
        a: m.a * sx,
        b: m.b * sx,
        c: m.c * sy,
        d: m.d * sy,
        ..m
    })
}

/// How many of the image's points a pixel is wide and high: 1 at 72 pixels an inch.
fn points_per_pixel(
    suites: &Suites,
    art: sdk::AIArtHandle,
    width: i32,
    height: i32,
) -> Result<(f64, f64), sdk::ASErr> {
    let placed = suite(suites)?;
    let placed = placed.suite;
    let mut size = sdk::AIRealPoint::default();
    let (mut view_bounds, mut image_bounds) = Default::default();
    let (mut view_matrix, mut image_matrix) = Default::default();
    check(call!(placed.GetPlacedDimensions(
        art,
        &mut size,
        &mut view_bounds,
        &mut view_matrix,
        &mut image_bounds,
        &mut image_matrix
    )))?;
    Ok((size.h / f64::from(width), size.v / f64::from(height)))
}

/// The `file://` URL of the file that `art` is linked to.
fn url(suites: &Suites, art: sdk::AIArtHandle) -> Result<String, sdk::ASErr> {
    let placed = suite(suites)?;
    let placed = placed.suite;
    let mut path = UnicodeString::empty(suites.unicode_string);
    check(call!(placed.GetPlacedFilePathFromArt(art, path.raw_mut())))?;
    let file = FilePath::from(suites, &path.text())?;
    let mut url = UnicodeString::empty(suites.unicode_string);
    let paths = file.suite;
    check(call!(paths.GetAsURL(&file.raw, 0, url.raw_mut())))?;
    Ok(url.text())
}

/// `path` with its percent escapes decoded, as `GetAsURL()` writes them.
fn decode(path: &str) -> String {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let escaped = (byte == b'%')
            .then(|| std::str::from_utf8(tail.get(..2)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(decoded) => {
                bytes.push(decoded);
                rest = &tail[2..];
            }
            None => {
                bytes.push(byte);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// `ai::FilePath`, which the suites take for files: a pointer to Illustrator's path, which its
/// suite creates and destroys.
struct FilePath {
    raw: sdk::ai_FilePath,
    suite: &'static sdk::AIFilePathSuite,
    _acquired: OptionalSuite<sdk::AIFilePathSuite>,
}

impl FilePath {
    /// The path of `text`, a file's path.
    fn from(suites: &Suites, text: &str) -> Result<Self, sdk::ASErr> {
        let acquired = OptionalSuite::<sdk::AIFilePathSuite>::acquire(
            suites.basic,
            sdk::kAIFilePathSuite,
            sdk::kAIFilePathSuiteVersion,
        )
        .ok_or(MISSING)?;
        let suite = acquired.suite;
        let mut raw = sdk::ai_FilePath::default();
        check(call!(suite.NewFilePath(&mut raw)))?;
        let mut path = Self {
            raw,
            suite,
            _acquired: acquired,
        };
        let text = UnicodeString::new(suites.unicode_string, text);
        check(call!(suite.Set(text.raw(), 0, 0, &mut path.raw)))?;
        Ok(path)
    }
}

impl Drop for FilePath {
    fn drop(&mut self) {
        let suite = self.suite;
        call!(suite.DeleteFilePath(&mut self.raw));
    }
}
