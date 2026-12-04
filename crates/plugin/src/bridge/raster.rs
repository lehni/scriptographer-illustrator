//! Raster art as Paper.js's `Raster`: its pixels, which Paper.js asks for once a script reads or
//! draws on them (`getImage()`), and its matrix, from the image's centre as Paper.js's rasters
//! have it. Pixels go both ways as straight RGBA, whatever colour space the art has. Placed images
//! read as linked rasters, see `placed`.

use illustrator_sdk as sdk;
use serde_json::{Map, Value as Json, json};

use crate::suites::{OptionalSuite, Suites, call, check};

/// The raster suite, which another plug-in provides once Illustrator has started.
fn suite(suites: &Suites) -> Result<OptionalSuite<sdk::AIRasterSuite>, sdk::ASErr> {
    OptionalSuite::acquire(
        suites.basic,
        sdk::kAIRasterSuite,
        sdk::kAIRasterSuiteVersion,
    )
    .ok_or(crate::suites::MISSING)
}

/// The raster art `art` as Paper.js JSON's properties: its matrix and its size.
pub fn properties(suites: &Suites, art: sdk::AIArtHandle) -> Result<Map<String, Json>, sdk::ASErr> {
    if is_placed(suites, art) {
        return super::placed::properties(suites, art);
    }
    let (info, matrix) = info(suites, art)?;
    let (width, height) = (info.bounds.right, info.bounds.bottom);
    let mut props = Map::new();
    props.insert("applyMatrix".into(), json!(false));
    props.insert("matrix".into(), json!(paper_matrix(matrix, width, height)));
    props.insert("size".into(), json!(["Size", width, height]));
    Ok(props)
}

/// The pixels of the raster art `art`: its width, its height, and straight RGBA.
pub fn pixels(suites: &Suites, art: sdk::AIArtHandle) -> Result<(u32, u32, Vec<u8>), sdk::ASErr> {
    if is_placed(suites, art) {
        return super::placed::pixels(suites, art);
    }
    let (info, _) = info(suites, art)?;
    let (width, height) = (info.bounds.right.max(0), info.bounds.bottom.max(0));
    let has_alpha = sdk::ai_RasterColorSpace_kColorSpaceHasAlpha as i32;
    let alpha = i32::from(info.colorSpace) & has_alpha != 0;
    let space = i32::from(info.colorSpace) & !has_alpha;
    // One byte a channel, each pixel's together; 1-bit images come as bytes too:
    let channels = match space {
        x if x == sdk::ai_RasterColorSpace_kGrayColorSpace as i32 => 1,
        x if x == sdk::ai_RasterColorSpace_kCMYKColorSpace as i32 => 4,
        _ => 3,
    } + usize::from(alpha);
    if info.bitsPerPixel > 8 && i32::from(info.bitsPerPixel) != channels as i32 * 8 {
        // 16 bits a channel isn't read yet:
        return Err(sdk::kSPUnimplementedError);
    }
    let mut data = vec![0u8; width as usize * height as usize * channels];
    let slice = sdk::AISlice {
        top: 0,
        left: 0,
        bottom: height,
        right: width,
        front: 0,
        back: channels as i32,
    };
    let mut tile = sdk::AITile {
        data: data.as_mut_ptr().cast(),
        bounds: slice,
        rowBytes: width * channels as i32,
        colBytes: channels as i32,
        planeBytes: 0,
        ..Default::default()
    };
    for (i, interleave) in tile.channelInterleave.iter_mut().enumerate().take(channels) {
        *interleave = i as i16;
    }
    let (mut from, mut to) = (slice, slice);
    let raster = suite(suites)?;
    let raster_suite = raster.suite;
    check(call!(
        raster_suite.GetRasterTile(art, &mut from, &mut tile, &mut to)
    ))?;
    // The alpha comes after the colour:
    let rgba = data
        .chunks_exact(channels)
        .flat_map(|pixel| {
            let a = if alpha { pixel[channels - 1] } else { 255 };
            let c = pixel;
            let [r, g, b] = match space {
                x if x == sdk::ai_RasterColorSpace_kGrayColorSpace as i32 => [c[0]; 3],
                x if x == sdk::ai_RasterColorSpace_kCMYKColorSpace as i32 => {
                    let k = 255 - u16::from(c[3]);
                    [0, 1, 2].map(|i| ((255 - u16::from(c[i])) * k / 255) as u8)
                }
                _ => [c[0], c[1], c[2]],
            };
            [r, g, b, a]
        })
        .collect();
    Ok((width as u32, height as u32, rgba))
}

/// Gives the raster art `art` `width` × `height` pixels of straight RGBA, and Paper.js's
/// `matrix`.
pub fn write(
    suites: &Suites,
    art: sdk::AIArtHandle,
    width: u32,
    height: u32,
    rgba: Option<&[u8]>,
    matrix: [f64; 6],
) -> Result<(), sdk::ASErr> {
    // A placed image's pixels are its file's, which Paper.js doesn't change while linked:
    if is_placed(suites, art) {
        return super::placed::write_matrix(suites, art, matrix);
    }
    let raster = suite(suites)?;
    let raster_suite = raster.suite;
    let (width, height) = (width as i32, height as i32);
    if let Some(rgba) = rgba {
        let mut info = sdk::AIRasterRecord {
            flags: 0,
            bounds: sdk::AIRect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            byteWidth: width * 4,
            colorSpace: sdk::ai_RasterColorSpace_kAlphaRGBColorSpace as i16,
            bitsPerPixel: 32,
            originalColorSpace: -1,
        };
        check(call!(raster_suite.SetRasterInfo(art, &mut info)))?;
        let mut data = rgba.to_vec();
        let slice = sdk::AISlice {
            top: 0,
            left: 0,
            bottom: height,
            right: width,
            front: 0,
            back: 4,
        };
        let mut tile = sdk::AITile {
            data: data.as_mut_ptr().cast(),
            bounds: slice,
            rowBytes: width * 4,
            colBytes: 4,
            planeBytes: 0,
            ..Default::default()
        };
        tile.channelInterleave[..4].copy_from_slice(&[0, 1, 2, 3]);
        let (mut from, mut to) = (slice, slice);
        check(call!(
            raster_suite.SetRasterTile(art, &mut from, &mut tile, &mut to)
        ))?;
    }
    let [a, b, c, d, tx, ty] = raster_matrix(matrix, width, height);
    let mut m = sdk::AIRealMatrix { a, b, c, d, tx, ty };
    check(call!(raster_suite.SetRasterMatrix(art, &mut m)))
}

/// Whether `art` is placed art, not raster art.
fn is_placed(suites: &Suites, art: sdk::AIArtHandle) -> bool {
    let art_suite = suites.art;
    let mut kind = 0;
    check(call!(art_suite.GetArtType(art, &mut kind))).is_ok()
        && i32::from(kind) == sdk::AIArtType_kPlacedArt
}

fn info(
    suites: &Suites,
    art: sdk::AIArtHandle,
) -> Result<(sdk::AIRasterRecord, sdk::AIRealMatrix), sdk::ASErr> {
    let raster = suite(suites)?;
    let raster_suite = raster.suite;
    let mut info = sdk::AIRasterRecord::default();
    check(call!(raster_suite.GetRasterInfo(art, &mut info)))?;
    let mut matrix = sdk::AIRealMatrix::default();
    check(call!(raster_suite.GetRasterMatrix(art, &mut matrix)))?;
    Ok((info, matrix))
}

/// Paper.js's matrix of a raster of Illustrator's `matrix`. Illustrator's takes an image pixel
/// `(x, y)`, y down from its top left, as `(x, -y)` to the artwork, whose y is up; Paper.js's
/// takes it from the image's centre to its own coordinates, whose y is down.
pub(super) fn paper_matrix(m: sdk::AIRealMatrix, width: i32, height: i32) -> [f64; 6] {
    let (w, h) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let [a, b, c, d] = [m.a, -m.b, -m.c, m.d];
    [a, b, c, d, m.tx + a * w + c * h, -m.ty + b * w + d * h]
}

/// Illustrator's matrix of a raster of Paper.js's `matrix`, as `paper_matrix` undoes it.
pub(super) fn raster_matrix([a, b, c, d, tx, ty]: [f64; 6], width: i32, height: i32) -> [f64; 6] {
    let (w, h) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    [a, -b, -c, d, tx - a * w - c * h, -ty + b * w + d * h]
}
