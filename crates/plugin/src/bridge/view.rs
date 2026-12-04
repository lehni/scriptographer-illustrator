//! The scope's `view` and `project.activeLayer` as Illustrator's document window and current
//! layer: set from them before a script runs, and what the script changes of them goes back.

use illustrator_sdk as sdk;
use scriptographer_runtime::{
    Call, Engine, Error, Runtime, Scope, V8, Value, handle, method, object,
};

use super::{Bridge, Handle, sdk_error, with};
use crate::suites::{OptionalSuite, Suites, call, check};

/// The view and active layer as the scope has them when a run starts.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Synced {
    center: (f64, f64),
    zoom: f64,
    layer: Option<f64>,
}

/// Gives the scope's view the size, zoom and center of Illustrator's document window, and its
/// project the active layer Illustrator's current one is.
pub fn read(runtime: &mut Runtime<V8>, scope: &Scope<Handle>) -> Result<(), Error> {
    let Some(Window { center, zoom, size }) =
        with(runtime, |bridge| window(&bridge.suites)).flatten()
    else {
        return Ok(());
    };
    let layer = with(runtime, current_layer).flatten();
    let paper = runtime.paper().clone();
    let synced = runtime.engine().with_call(|call| {
        let view = object(call, scope.handle(), "view")?;
        let number = Value::Number;
        let size_class = object(call, &paper, "Size")?;
        let size = call.construct(&size_class, &[number(size.0), number(size.1)])?;
        call.set(&view, "viewSize", &size)?;
        call.set(&view, "zoom", &number(zoom))?;
        let point = object(call, &paper, "Point")?;
        let center = call.construct(&point, &[number(center.0), number(center.1)])?;
        call.set(&view, "center", &center)?;
        if let Some(key) = layer {
            let project = object(call, scope.handle(), "project")?;
            let layers = object(call, &project, "layers")?;
            let length = call.get(&layers, "length")?;
            for index in 0..call.to_number(&length)? as usize {
                let layer = handle(call.get(&layers, &index.to_string())?, "layer")?;
                if matches!(call.get(&layer, "_key")?, Value::Number(found) if found == key) {
                    method(call, &layer, "activate", &[])?;
                }
            }
        }
        state(call, scope)
    })?;
    with(runtime, |bridge| bridge.view = synced);
    Ok(())
}

/// Gives Illustrator's document window the zoom and center the script gave the scope's view, and
/// makes the layer it activated the current one, where they changed.
pub fn write(runtime: &mut Runtime<V8>, scope: &Scope<Handle>) -> Result<(), Error> {
    let now = runtime.engine().with_call(|call| state(call, scope))?;
    let Some(before) = with(runtime, |bridge| std::mem::replace(&mut bridge.view, now)) else {
        return Ok(());
    };
    if now == before {
        return Ok(());
    }
    with(runtime, |bridge| {
        let suites = bridge.suites;
        if (now.zoom, now.center) != (before.zoom, before.center)
            && let Some(view) = view_suite(&suites)
        {
            let view = view.suite;
            check(call!(
                view.SetDocumentViewZoom(std::ptr::null_mut(), now.zoom)
            ))
            .map_err(sdk_error("SetDocumentViewZoom"))?;
            let center = sdk::AIRealPoint {
                h: now.center.0,
                v: -now.center.1,
            };
            check(call!(
                view.SetDocumentViewCenter(std::ptr::null_mut(), &center)
            ))
            .map_err(sdk_error("SetDocumentViewCenter"))?;
        }
        if now.layer != before.layer
            && let Some(art) = now.layer.and_then(|key| bridge.current_keys()?.art(key))
        {
            let (art_suite, layer_suite) = (suites.art, suites.layer);
            let mut layer = std::ptr::null_mut();
            check(call!(art_suite.GetLayerOfArt(art, &mut layer)))
                .and_then(|()| check(call!(layer_suite.SetCurrentLayer(layer))))
                .map_err(sdk_error("SetCurrentLayer"))?;
        }
        Ok(())
    })
    .transpose()
    .map(|_| ())
}

/// The scope's view's center and zoom, and the key of its project's active layer.
fn state(call: &mut dyn Call<Handle>, scope: &Scope<Handle>) -> Result<Synced, Error> {
    let view = object(call, scope.handle(), "view")?;
    let center = object(call, &view, "center")?;
    let (x, y) = (call.get(&center, "x")?, call.get(&center, "y")?);
    let zoom = call.get(&view, "zoom")?;
    let project = object(call, scope.handle(), "project")?;
    let layer = match call.get(&project, "activeLayer")? {
        Value::Js(layer) => match call.get(&layer, "_key")? {
            Value::Number(key) => Some(key),
            _ => None,
        },
        _ => None,
    };
    Ok(Synced {
        center: (call.to_number(&x)?, call.to_number(&y)?),
        zoom: call.to_number(&zoom)?,
        layer,
    })
}

/// The center of Illustrator's document window in Paper.js's coordinates, its zoom, and its size
/// in the window's points.
fn window(suites: &Suites) -> Option<Window> {
    let view = view_suite(suites)?;
    let view = view.suite;
    let mut bounds = sdk::AIRealRect::default();
    let mut zoom = 1.0;
    check(call!(
        view.GetDocumentViewBounds(std::ptr::null_mut(), &mut bounds)
    ))
    .ok()?;
    check(call!(
        view.GetDocumentViewZoom(std::ptr::null_mut(), &mut zoom)
    ))
    .ok()?;
    let center = (
        (bounds.left + bounds.right) / 2.0,
        -(bounds.top + bounds.bottom) / 2.0,
    );
    let size = (
        (bounds.right - bounds.left).abs() * zoom,
        (bounds.top - bounds.bottom).abs() * zoom,
    );
    Some(Window { center, zoom, size })
}

/// Illustrator's document window: see [`window()`].
struct Window {
    center: (f64, f64),
    zoom: f64,
    size: (f64, f64),
}

/// The key of Illustrator's current layer, as the document's project has its layers.
fn current_layer(bridge: &mut Bridge) -> Option<f64> {
    let (art_suite, layer_suite) = (bridge.suites.art, bridge.suites.layer);
    let mut layer = std::ptr::null_mut();
    check(call!(layer_suite.GetCurrentLayer(&mut layer))).ok()?;
    let mut art = std::ptr::null_mut();
    check(call!(art_suite.GetFirstArtOfLayer(layer, &mut art))).ok()?;
    bridge.current_keys()?.key(art).ok()
}

fn view_suite(suites: &Suites) -> Option<OptionalSuite<sdk::AIDocumentViewSuite>> {
    OptionalSuite::acquire(
        suites.basic,
        sdk::kAIDocumentViewSuite,
        sdk::kAIDocumentViewSuiteVersion,
    )
}
