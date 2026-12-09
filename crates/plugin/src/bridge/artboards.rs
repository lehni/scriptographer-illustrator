//! The natives of scriptographer-core's artboards (`setupArtboards()`): the artboards of the
//! documents' projects, keyed by the UUIDs Illustrator keeps for them, which stay the same as
//! others are added or removed.

use illustrator_sdk as sdk;
use scriptographer_runtime::{Call, Error, HostFunction, V8, Value};
use serde_json::json;

use super::documents::document_arg;
use super::{Handle, make_current, sdk_error, with_bridge};
use crate::suites::{MISSING, OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

pub fn natives(engine: &mut V8) -> Result<Vec<(&'static str, Handle)>, Error> {
    let natives: [(&'static str, HostFunction<Handle>); 6] = [
        ("get", get),
        ("getActive", get_active),
        ("setActive", set_active),
        ("set", set),
        ("add", add),
        ("remove", remove),
    ];
    natives
        .into_iter()
        .map(|(name, function)| {
            Ok((
                name,
                scriptographer_runtime::Engine::function(engine, name, function)?,
            ))
        })
        .collect()
}

/// Runs `f` with the artboards of the project's document in `args`, made current, as the SDK
/// reads only that.
fn with_artboards<R>(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
    f: impl FnOnce(&mut Artboards) -> Result<R, sdk::ASErr>,
) -> Result<R, Error> {
    let Some(document) = document_arg(call, args)? else {
        return Err(Error::Script("not a document of the app".into()));
    };
    with_bridge(call, |bridge| {
        make_current(&bridge.suites, document);
        f(&mut Artboards::get(&bridge.suites)?)
    })?
    .map_err(sdk_error("AIArtboardSuite"))
}

fn text_arg(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
    index: usize,
) -> Result<String, Error> {
    call.to_string(args.get(index).unwrap_or(&Value::Undefined))
}

fn json_arg(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
    index: usize,
) -> Result<serde_json::Value, Error> {
    serde_json::from_str(&text_arg(call, args, index)?)
        .map_err(|error| Error::Script(format!("invalid artboard: {error}")))
}

/// `get(project)`: the artboards as JSON `[{ id, name, bounds, locked }]`.
fn get(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let entries = with_artboards(call, args, |artboards| {
        (0..artboards.count()?)
            .map(|index| {
                let properties = artboards.properties(index)?;
                Ok(json!({
                    "id": properties.id()?,
                    "name": properties.name()?,
                    "bounds": properties.bounds()?,
                    "locked": properties.is_locked()?,
                }))
            })
            .collect::<Result<Vec<_>, sdk::ASErr>>()
    })?;
    Ok(Value::String(json!(entries).to_string()))
}

fn get_active(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let id = with_artboards(call, args, |artboards| {
        let artboard_suite = artboards.suite.suite;
        let mut index = 0;
        check(call!(artboard_suite.GetActive(&artboards.list, &mut index)))?;
        artboards.properties(index)?.id()
    })?;
    Ok(Value::String(id))
}

fn set_active(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let id = text_arg(call, args, 1)?;
    with_artboards(call, args, |artboards| {
        let index = artboards.index_of(&id)?;
        let artboard_suite = artboards.suite.suite;
        check(call!(artboard_suite.SetActive(&mut artboards.list, index)))
    })?;
    Ok(Value::Undefined)
}

/// `set(project, id, json)`: sets the artboard's `name` or `bounds`.
fn set(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let id = text_arg(call, args, 1)?;
    let values = json_arg(call, args, 2)?;
    with_artboards(call, args, |artboards| {
        let index = artboards.index_of(&id)?;
        let mut properties = artboards.properties(index)?;
        properties.assign(&values)?;
        let artboard_suite = artboards.suite.suite;
        check(call!(artboard_suite.Update(
            &mut artboards.list,
            index,
            &properties.raw
        )))
    })?;
    Ok(Value::Undefined)
}

/// `add(project, json)`: adds an artboard of `{ name, bounds }` last, and returns its id.
fn add(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let values = json_arg(call, args, 1)?;
    let id = with_artboards(call, args, |artboards| {
        let mut properties = Properties::new(artboards)?;
        properties.assign(&values)?;
        let artboard_suite = artboards.suite.suite;
        let mut index = 0;
        check(call!(artboard_suite.AddNew(
            &mut artboards.list,
            &mut properties.raw,
            &mut index
        )))?;
        // Illustrator gives a new artboard its default name, which a name of the script's
        // replaces after:
        let mut added = artboards.properties(index)?;
        if values["name"].as_str().is_some_and(|name| !name.is_empty()) {
            added.assign(&values)?;
            check(call!(artboard_suite.Update(
                &mut artboards.list,
                index,
                &added.raw
            )))?;
        }
        added.id()
    })?;
    Ok(Value::String(id))
}

fn remove(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let id = text_arg(call, args, 1)?;
    with_artboards(call, args, |artboards| {
        let index = artboards.index_of(&id)?;
        let artboard_suite = artboards.suite.suite;
        check(call!(artboard_suite.Delete(&mut artboards.list, index)))
    })?;
    Ok(Value::Undefined)
}

/// The current document's artboard list, released when dropped.
struct Artboards {
    suite: OptionalSuite<sdk::AIArtboardSuite>,
    unicode_string: &'static sdk::AIUnicodeStringSuite,
    list: sdk::ai_ArtboardList,
}

impl Artboards {
    fn get(suites: &Suites) -> Result<Self, sdk::ASErr> {
        let suite = OptionalSuite::<sdk::AIArtboardSuite>::acquire(
            suites.basic,
            sdk::kAIArtboardSuite,
            sdk::kAIArtboardSuiteVersion,
        )
        .ok_or(MISSING)?;
        let artboard_suite = suite.suite;
        let mut list = sdk::ai_ArtboardList {
            fImpl: std::ptr::null_mut(),
        };
        check(call!(artboard_suite.GetArtboardList(&mut list)))?;
        Ok(Self {
            suite,
            unicode_string: suites.unicode_string,
            list,
        })
    }

    fn count(&self) -> Result<sdk::ai_ArtboardID, sdk::ASErr> {
        let artboard_suite = self.suite.suite;
        let mut count = 0;
        check(call!(artboard_suite.GetCount(&self.list, &mut count)))?;
        Ok(count)
    }

    fn properties(&mut self, index: sdk::ai_ArtboardID) -> Result<Properties, sdk::ASErr> {
        let mut properties = Properties::new(self)?;
        let artboard_suite = self.suite.suite;
        check(call!(artboard_suite.GetArtboardProperties(
            &mut self.list,
            index,
            &mut properties.raw
        )))?;
        Ok(properties)
    }

    /// The index of the artboard of `id`, which core only asks for while it exists.
    fn index_of(&mut self, id: &str) -> Result<sdk::ai_ArtboardID, sdk::ASErr> {
        for index in 0..self.count()? {
            if self.properties(index)?.id()? == id {
                return Ok(index);
            }
        }
        Err(sdk::kBadParameterErr)
    }
}

impl Drop for Artboards {
    fn drop(&mut self) {
        let artboard_suite = self.suite.suite;
        call!(artboard_suite.ReleaseArtboardList(&mut self.list));
    }
}

/// An artboard's properties, disposed of when dropped.
struct Properties {
    suite: &'static sdk::AIArtboardSuite,
    unicode_string: &'static sdk::AIUnicodeStringSuite,
    raw: sdk::ai_ArtboardProperties,
}

impl Properties {
    fn new(artboards: &Artboards) -> Result<Self, sdk::ASErr> {
        let artboard_suite = artboards.suite.suite;
        let mut raw = sdk::ai_ArtboardProperties {
            fImpl: std::ptr::null_mut(),
        };
        check(call!(artboard_suite.Init(&mut raw)))?;
        Ok(Self {
            suite: artboard_suite,
            unicode_string: artboards.unicode_string,
            raw,
        })
    }

    fn id(&self) -> Result<String, sdk::ASErr> {
        let artboard_suite = self.suite;
        let mut id = UnicodeString::empty(self.unicode_string);
        check(call!(
            artboard_suite.GetUUIDAsString(&self.raw, id.raw_mut())
        ))?;
        Ok(id.text())
    }

    fn name(&self) -> Result<String, sdk::ASErr> {
        let artboard_suite = self.suite;
        let mut name = UnicodeString::empty(self.unicode_string);
        check(call!(artboard_suite.GetName(&self.raw, name.raw_mut())))?;
        Ok(name.text())
    }

    fn is_locked(&self) -> Result<bool, sdk::ASErr> {
        let artboard_suite = self.suite;
        let mut locked = 0;
        check(call!(artboard_suite.GetLocked(&self.raw, &mut locked)))?;
        Ok(locked != 0)
    }

    /// The bounds in Paper.js's coordinates, whose y is down, as `{ x, y, width, height }`.
    fn bounds(&self) -> Result<serde_json::Value, sdk::ASErr> {
        let artboard_suite = self.suite;
        let mut rect = sdk::AIRealRect::default();
        check(call!(artboard_suite.GetPosition(&self.raw, &mut rect)))?;
        Ok(json!({
            "x": rect.left,
            "y": -rect.top,
            "width": rect.right - rect.left,
            "height": rect.top - rect.bottom,
        }))
    }

    /// Sets the `name` and `bounds` in `values`, the ones it has.
    fn assign(&mut self, values: &serde_json::Value) -> Result<(), sdk::ASErr> {
        let artboard_suite = self.suite;
        if let Some(name) = values["name"].as_str() {
            let name = UnicodeString::new(self.unicode_string, name);
            check(call!(artboard_suite.SetName(&mut self.raw, name.raw())))?;
        }
        let bounds = &values["bounds"];
        if let [Some(x), Some(y), Some(width), Some(height)] =
            ["x", "y", "width", "height"].map(|key| bounds[key].as_f64())
        {
            let rect = sdk::AIRealRect {
                left: x,
                top: -y,
                right: x + width,
                bottom: -(y + height),
            };
            check(call!(artboard_suite.SetPosition(&mut self.raw, &rect)))?;
        }
        Ok(())
    }
}

impl Drop for Properties {
    fn drop(&mut self) {
        let artboard_suite = self.suite;
        call!(artboard_suite.Dispose(&mut self.raw));
    }
}
