//! Paper.js's shapes as Illustrator's: rectangles, rounded or not, and ellipses, made by its
//! shape construction, as its own tools make them. Illustrator keeps no shape of a path that scripts
//! can read, so its shapes read as paths.

use illustrator_sdk as sdk;

use crate::suites::{OptionalSuite, Suites, call, check};

/// A shape as Paper.js has it: `rectangle` with the radii of its corners, `ellipse` or `circle`, of
/// `size`, centered in its own coordinates.
pub struct Shape {
    pub kind: String,
    pub size: (f64, f64),
    pub radius: (f64, f64),
}

/// New art of `shape`, placed by `matrix` (Paper.js's) and by `order` and `prep` as `NewArt`
/// places art.
pub fn new(
    suites: &Suites,
    shape: &Shape,
    matrix: [f64; 6],
    order: i16,
    prep: sdk::AIArtHandle,
) -> Result<sdk::AIArtHandle, sdk::ASErr> {
    let construction = OptionalSuite::<sdk::AIShapeConstructionSuite>::acquire(
        suites.basic,
        sdk::kAIShapeConstructionSuite,
        sdk::kAIShapeConstructionSuiteVersion,
    )
    .ok_or(crate::suites::MISSING)?;
    let construction = construction.suite;
    let (width, height) = shape.size;
    let (rx, ry) = shape.radius;
    let mut art = std::ptr::null_mut();
    check(match shape.kind.as_str() {
        "rectangle" if rx > 0.0 || ry > 0.0 => {
            call!(construction.NewCenteredRoundedRect(0.0, 0.0, height, width, rx, ry, 0, &mut art))
        }
        "rectangle" => call!(construction.NewCenteredRect(0.0, 0.0, height, width, 0, &mut art)),
        _ => call!(construction.NewInscribedCenteredOval(0.0, 0.0, height, width, 0, &mut art)),
    })?;
    // Illustrator's y axis points up, Paper.js's down:
    let [a, b, c, d, tx, ty] = matrix;
    super::write::transform(suites, art, [a, -b, -c, d, tx, -ty])?;
    let art_suite = suites.art;
    check(call!(art_suite.ReorderArt(art, order, prep)))?;
    Ok(art)
}
