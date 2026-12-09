//! Swatches as Paper.js's swatch definitions: a solid or gradient swatch of the document is a
//! `SwatchDefinition` keyed `swatch/<name>`. Illustrator's global process and spot colours are its
//! custom colours, which art refers to as Paper.js's colours refer to global swatches
//! (`["swatch", ["@swatch/<name>"], tint]`). Its other swatches aren't global: art painted with
//! them holds their colour, and gradient swatches are always such. Pattern swatches are the
//! patterns' (`pattern.rs`); the tints of custom colours that are swatches of their own aren't
//! listed.

use std::ptr::null_mut;

use illustrator_sdk as sdk;
use scriptographer_runtime::{Call, Error, HostFunction, V8, Value};
use serde_json::{Value as Json, json};

use super::documents::document_arg;
use super::{Handle, make_current, sdk_error, with_bridge};
use crate::suites::{MISSING, OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

pub const PREFIX: &str = "swatch/";

// The flags of `AICustomColorFlags` (AIColor.h), which the bindings don't cover:
const SPOT: i16 = 0x0001;
const REGISTRATION: i16 = 0x0002;

/// The suites of swatches and custom colours, which the plug-in acquires as it needs them.
struct SwatchSuites {
    unicode_string: &'static sdk::AIUnicodeStringSuite,
    list: OptionalSuite<sdk::AISwatchListSuite>,
    group: OptionalSuite<sdk::AISwatchGroupSuite>,
    custom: OptionalSuite<sdk::AICustomColorSuite>,
}

impl SwatchSuites {
    fn acquire(suites: &Suites) -> Result<Self, sdk::ASErr> {
        let basic = suites.basic;
        Ok(Self {
            unicode_string: suites.unicode_string,
            list: OptionalSuite::acquire(
                basic,
                sdk::kAISwatchListSuite,
                sdk::kAISwatchListSuiteVersion,
            )
            .ok_or(MISSING)?,
            group: OptionalSuite::acquire(
                basic,
                sdk::kAISwatchGroupSuite,
                sdk::kAISwatchGroupSuiteVersion,
            )
            .ok_or(MISSING)?,
            custom: OptionalSuite::acquire(
                basic,
                sdk::kAICustomColorSuite,
                sdk::kAICustomColorSuiteVersion,
            )
            .ok_or(MISSING)?,
        })
    }
}

/// A swatch of the current document, with its colour and key.
struct Swatch {
    swatch: sdk::AISwatchRef,
    color: sdk::AIColor,
    key: String,
}

/// The current document's swatches that are definitions, in the Swatches panel's order.
fn swatches(suites: &Suites, s: &SwatchSuites) -> Result<Vec<Swatch>, sdk::ASErr> {
    let list = s.list.suite;
    // SAFETY (here and below): the suite's functions, which take null for the current document's
    // swatches.
    let count = list.CountSwatches.map_or(0, |f| unsafe { f(null_mut()) });
    let mut swatches = Vec::new();
    for n in 0..count {
        let swatch = list
            .GetNthSwatch
            .map_or(null_mut(), |f| unsafe { f(null_mut(), n) });
        if swatch.is_null() {
            continue;
        }
        let mut color = sdk::AIColor::default();
        check(call!(list.GetAIColor(swatch, &mut color)))?;
        // SAFETY: the union's field is the one `kind` names.
        let key = match color.kind {
            sdk::AIColorTag_kPattern => {
                Some(super::pattern::key(suites, unsafe { color.c.p.pattern })?)
            }
            sdk::AIColorTag_kCustomColor => {
                let style = unsafe { color.c.c };
                (style.tint == 0.0)
                    .then(|| custom_key(s, style.color))
                    .transpose()?
            }
            sdk::AIColorTag_kGrayColor
            | sdk::AIColorTag_kFourColor
            | sdk::AIColorTag_kThreeColor
            | sdk::AIColorTag_kGradient => {
                let mut name = UnicodeString::empty(suites.unicode_string);
                check(call!(list.GetSwatchName(swatch, name.raw_mut())))?;
                Some(format!("{PREFIX}{}", name.text()))
            }
            _ => None,
        };
        if let Some(key) = key {
            swatches.push(Swatch { swatch, color, key });
        }
    }
    Ok(swatches)
}

/// The swatch of `key`.
fn find(suites: &Suites, s: &SwatchSuites, key: &str) -> Result<Swatch, Error> {
    swatches(suites, s)
        .map_err(sdk_error("reading the swatches"))?
        .into_iter()
        .find(|swatch| swatch.key == key)
        .ok_or_else(|| Error::Type(format!("Unknown swatch: '{key}'.")))
}

/// The key of the custom colour `color`, by its name.
fn custom_key(s: &SwatchSuites, color: sdk::AICustomColorHandle) -> Result<String, sdk::ASErr> {
    let custom = s.custom.suite;
    let mut name = UnicodeString::empty(s.unicode_string);
    check(call!(custom.GetCustomColorName(color, name.raw_mut())))?;
    Ok(format!("{PREFIX}{}", name.text()))
}

/// The custom colour of `key`, which art refers to.
fn custom_color(suites: &Suites, s: &SwatchSuites, key: &str) -> Option<sdk::AICustomColorHandle> {
    let name = UnicodeString::new(suites.unicode_string, key.strip_prefix(PREFIX)?);
    let custom = s.custom.suite;
    let mut color = null_mut();
    check(call!(custom.GetCustomColorByName(name.raw(), &mut color))).ok()?;
    (!color.is_null()).then_some(color)
}

/// The keys of the document's swatches, also of its pattern swatches, in the Swatches panel's
/// order.
pub fn keys(suites: &Suites) -> Result<Vec<String>, sdk::ASErr> {
    let s = SwatchSuites::acquire(suites)?;
    Ok(swatches(suites, &s)?
        .into_iter()
        .map(|swatch| swatch.key)
        .collect())
}

/// The keys of the document's solid and gradient swatches.
pub fn definition_keys(suites: &Suites) -> Result<Vec<String>, sdk::ASErr> {
    let mut keys = keys(suites)?;
    keys.retain(|key| key.starts_with(PREFIX));
    Ok(keys)
}

/// The definition `key` names, as Paper.js JSON: `["SwatchDefinition", { color, name, … }]`. A
/// custom colour that art uses is one also where it's no swatch.
pub fn definition(suites: &Suites, key: &str) -> Result<Option<Json>, sdk::ASErr> {
    let s = SwatchSuites::acquire(suites)?;
    let name = &key[PREFIX.len()..];
    let props = match custom_color(suites, &s, key) {
        Some(color) => {
            let custom = s.custom.suite;
            let mut definition = sdk::AICustomColor::default();
            check(call!(custom.GetCustomColor(color, &mut definition)))?;
            let mut process = sdk::AIColor::default();
            check(call!(custom.ConvertToNonGlobal(color, 0.0, &mut process)))?;
            let mut props = json!({ "color": super::read::color(suites, &process), "name": name });
            if definition.flag & SPOT != 0 {
                props["spot"] = json!(true);
            }
            props
        }
        None => match swatches(suites, &s)?
            .into_iter()
            .find(|swatch| swatch.key == key)
        {
            Some(Swatch { color, .. }) => {
                let read = super::read::color(suites, &color);
                if color.kind == sdk::AIColorTag_kGradient {
                    json!({ "gradient": read[1], "name": name, "global": false })
                } else {
                    json!({ "color": read, "name": name, "global": false })
                }
            }
            None => return Ok(None),
        },
    };
    Ok(Some(json!(["SwatchDefinition", props])))
}

/// A colour of a global swatch as Paper.js writes it: `["swatch", ["@swatch/<name>"], tint]`,
/// Paper.js's tint 1 for the full colour, Illustrator's 0.
pub fn color(suites: &Suites, style: &sdk::AICustomColorStyle) -> Option<Json> {
    let s = SwatchSuites::acquire(suites).ok()?;
    let key = custom_key(&s, style.color).ok()?;
    let reference = json!([format!("@{key}")]);
    Some(if style.tint == 0.0 {
        json!(["swatch", reference])
    } else {
        json!(["swatch", reference, 1.0 - style.tint])
    })
}

/// A colour from Paper.js's `[["@swatch/<name>"], tint]`, which refers to a custom colour.
pub fn swatch_color(suites: &Suites, values: &[Json]) -> Option<sdk::AIColor> {
    let key = values.first()?.get(0)?.as_str()?.strip_prefix('@')?;
    let tint = values.get(1).and_then(Json::as_f64).unwrap_or(1.0);
    let s = SwatchSuites::acquire(suites).ok()?;
    let mut color = sdk::AIColor {
        kind: sdk::AIColorTag_kCustomColor,
        ..Default::default()
    };
    color.c.c = sdk::AICustomColorStyle {
        color: custom_color(suites, &s, key)?,
        tint: 1.0 - tint,
    };
    Some(color)
}

/// The swatch's properties as the write-back reads them of a `SwatchDefinition`: its colour as
/// Paper.js writes it, or its gradient, whether it's global and a spot colour.
pub struct Props {
    pub color: Json,
    pub gradient: Json,
    pub global: bool,
    pub spot: bool,
}

impl Props {
    /// The colour of the swatch as the document's art takes it, a process colour or a gradient.
    fn process(&self, suites: &Suites) -> Result<sdk::AIColor, Error> {
        if self.gradient.is_null() {
            super::write::color(suites, &self.color)
        } else {
            super::write::color(suites, &json!(["gradient", self.gradient, [0, 0], [1, 0]]))
        }
        .ok_or_else(|| Error::Type("Invalid swatch color.".into()))
    }

    /// Whether the swatch is a custom colour: Illustrator's gradient swatches are never global.
    fn is_custom(&self) -> bool {
        self.global && self.gradient.is_null()
    }
}

/// A new custom colour of `color`, a process colour, named `name`.
fn new_custom(
    s: &SwatchSuites,
    color: &sdk::AIColor,
    name: &UnicodeString,
    spot: bool,
) -> Result<sdk::AICustomColorHandle, Error> {
    let mut definition = custom_definition(color, spot)?;
    let custom = s.custom.suite;
    let mut handle = null_mut();
    check(call!(custom.NewCustomColor(
        &mut definition,
        name.raw(),
        &mut handle
    )))
    .map_err(sdk_error("making a custom color"))?;
    Ok(handle)
}

/// A colour that refers to the custom colour `handle`, at its full tint.
fn custom_paint(handle: sdk::AICustomColorHandle) -> sdk::AIColor {
    let mut color = sdk::AIColor {
        kind: sdk::AIColorTag_kCustomColor,
        ..Default::default()
    };
    color.c.c = sdk::AICustomColorStyle {
        color: handle,
        tint: 0.0,
    };
    color
}

/// A name for a new swatch, `name` numbered where the document has a swatch, a pattern or a
/// custom colour of that name.
fn unique_name(suites: &Suites, s: &SwatchSuites, name: &str) -> Result<String, Error> {
    let names: Vec<String> = swatches(suites, s)
        .map_err(sdk_error("reading the swatches"))?
        .into_iter()
        .map(|swatch| {
            let key = swatch.key;
            let name = key.split_once('/').map_or(key.as_str(), |(_, name)| name);
            name.to_owned()
        })
        .collect();
    let is_taken = |name: &str| {
        names.iter().any(|taken| taken == name)
            || custom_color(suites, s, &format!("{PREFIX}{name}")).is_some()
    };
    Ok((1..)
        .map(|n| match n {
            1 => name.to_owned(),
            n => format!("{name} {n}"),
        })
        .find(|name| !is_taken(name))
        .unwrap_or_default())
}

/// A new swatch of `props`, named `name` or "New Color Swatch", numbered where the document has
/// one of that name, last in the Swatches panel; its key.
pub fn new_definition(suites: &Suites, props: &Props, name: Option<&str>) -> Result<String, Error> {
    let s = SwatchSuites::acquire(suites).map_err(sdk_error("acquiring the swatch suites"))?;
    let process = props.process(suites)?;
    let name = unique_name(suites, &s, name.unwrap_or("New Color Swatch"))?;
    let text = UnicodeString::new(suites.unicode_string, &name);
    let mut color = if props.is_custom() {
        custom_paint(new_custom(&s, &process, &text, props.spot)?)
    } else {
        process
    };
    let list = s.list.suite;
    let swatch = list
        .InsertNthSwatch
        .map_or(null_mut(), |f| unsafe { f(null_mut(), -1) });
    if swatch.is_null() {
        return Err(Error::Type("Unable to add a swatch.".into()));
    }
    check(call!(list.SetAIColor(swatch, &mut color)))
        .and_then(|()| check(call!(list.SetSwatchName(swatch, text.raw()))))
        .map_err(sdk_error("adding a swatch"))?;
    Ok(format!("{PREFIX}{name}"))
}

/// Writes `props` to the swatch of `key`, whose colours refer to it where it's global.
pub fn update_definition(suites: &Suites, key: &str, props: &Props) -> Result<(), Error> {
    let s = SwatchSuites::acquire(suites).map_err(sdk_error("acquiring the swatch suites"))?;
    let swatch = find(suites, &s, key)?;
    let mut process = props.process(suites)?;
    let name = UnicodeString::new(suites.unicode_string, &key[PREFIX.len()..]);
    let list = s.list.suite;
    if swatch.color.kind == sdk::AIColorTag_kCustomColor {
        // SAFETY: the union's field is the one `kind` names.
        let handle = unsafe { swatch.color.c.c.color };
        let custom = s.custom.suite;
        if is_registration(&s, handle)? {
            return Err(Error::Type(format!(
                "Unable to change '{}': it is read-only.",
                name.text()
            )));
        }
        if props.is_custom() {
            // The custom colour changes in place, with the art that uses it:
            let mut definition = custom_definition(&process, props.spot)?;
            check(call!(custom.SetCustomColor(handle, &mut definition)))
                .map_err(sdk_error("changing a custom color"))
        } else {
            // Illustrator deletes the swatch with the custom colour, and gives the art that uses it
            // the process colour; the swatch comes back in its place:
            let (group, index) = locate(&s, swatch.swatch)?;
            check(call!(custom.DeleteCustomColor(handle)))
                .map_err(sdk_error("deleting a custom color"))?;
            let groups = s.group.suite;
            let swatch = groups
                .InsertNthSwatch
                .map_or(null_mut(), |f| unsafe { f(group, &mut process, index) });
            if swatch.is_null() {
                return Err(Error::Type("Unable to add a swatch.".into()));
            }
            check(call!(list.SetSwatchName(swatch, name.raw())))
                .map_err(sdk_error("naming a swatch"))
        }
    } else {
        let mut color = if props.is_custom() {
            custom_paint(new_custom(&s, &process, &name, props.spot)?)
        } else {
            process
        };
        // A gradient swatch takes the name of its new gradient, which gradients don't share: the
        // old one, which art may still use, makes way:
        if swatch.color.kind == sdk::AIColorTag_kGradient {
            let gradients = suites.gradient;
            // SAFETY: the union's field is the one `kind` names.
            let old = unsafe { swatch.color.c.b.gradient };
            let mut other = UnicodeString::new(suites.unicode_string, &name.text());
            check(call!(gradients.NewGradientName(other.raw_mut())))
                .and_then(|()| check(call!(gradients.SetGradientName(old, other.raw()))))
                .map_err(sdk_error("naming a gradient"))?;
        }
        check(call!(list.SetAIColor(swatch.swatch, &mut color)))
            .map_err(sdk_error("changing a swatch"))?;
        let mut current = UnicodeString::empty(suites.unicode_string);
        check(call!(list.GetSwatchName(swatch.swatch, current.raw_mut())))
            .map_err(sdk_error("naming a swatch"))?;
        if current.text() != name.text() {
            check(call!(list.SetSwatchName(swatch.swatch, name.raw())))
                .map_err(sdk_error("naming a swatch"))?;
        }
        Ok(())
    }
}

/// The definition of a custom colour of `color`, a process colour.
fn custom_definition(color: &sdk::AIColor, spot: bool) -> Result<sdk::AICustomColor, Error> {
    let mut custom = sdk::AICustomColor {
        flag: if spot { SPOT } else { 0 },
        ..Default::default()
    };
    // SAFETY: the union's field is the one `kind` names.
    unsafe {
        match color.kind {
            sdk::AIColorTag_kThreeColor => {
                custom.kind = sdk::AICustomColorTag_kCustomThreeColor;
                custom.c.rgb = color.c.rgb;
            }
            sdk::AIColorTag_kFourColor => {
                custom.kind = sdk::AICustomColorTag_kCustomFourColor;
                custom.c.f = color.c.f;
            }
            sdk::AIColorTag_kGrayColor => {
                let value = 1.0 - color.c.g.gray;
                custom.kind = sdk::AICustomColorTag_kCustomThreeColor;
                custom.c.rgb = sdk::AIThreeColorStyle {
                    red: value,
                    green: value,
                    blue: value,
                };
            }
            _ => return Err(Error::Type("Invalid swatch color.".into())),
        }
    }
    Ok(custom)
}

/// The group of `swatch`, and its index in it.
fn locate(
    s: &SwatchSuites,
    swatch: sdk::AISwatchRef,
) -> Result<(sdk::AISwatchGroupRef, i32), Error> {
    let groups = s.group.suite;
    let (mut group, mut group_index, mut index) = (null_mut(), 0, 0);
    check(call!(groups.LocateSwatch(
        null_mut(),
        swatch,
        &mut group,
        &mut group_index,
        &mut index
    )))
    .map_err(sdk_error("locating a swatch"))?;
    Ok((group, index))
}

/// Whether the custom colour `handle` is the registration colour, which scripts can't change.
fn is_registration(s: &SwatchSuites, handle: sdk::AICustomColorHandle) -> Result<bool, Error> {
    let custom = s.custom.suite;
    let mut definition = sdk::AICustomColor::default();
    check(call!(custom.GetCustomColor(handle, &mut definition)))
        .map_err(sdk_error("reading a custom color"))?;
    Ok(definition.flag & REGISTRATION != 0)
}

/// The name of the group of the swatch of `key`, `None` outside one.
fn group(suites: &Suites, key: &str) -> Result<Option<String>, Error> {
    let s = SwatchSuites::acquire(suites).map_err(sdk_error("acquiring the swatch suites"))?;
    let swatch = find(suites, &s, key)?;
    let groups = s.group.suite;
    let (mut group, mut group_index, mut index) = (null_mut(), 0, 0);
    check(call!(groups.LocateSwatch(
        null_mut(),
        swatch.swatch,
        &mut group,
        &mut group_index,
        &mut index
    )))
    .map_err(sdk_error("locating a swatch"))?;
    // The first group is the panel's own, which has no name:
    if group_index > 0 {
        let mut name = UnicodeString::empty(suites.unicode_string);
        check(call!(groups.GetSwatchGroupName(group, name.raw_mut())))
            .map_err(sdk_error("reading a swatch group"))?;
        Ok(Some(name.text()))
    } else {
        Ok(None)
    }
}

/// Moves the swatch of `key` into the group named `name`, made where the document has none.
fn set_group(suites: &Suites, key: &str, name: &str) -> Result<(), Error> {
    let s = SwatchSuites::acquire(suites).map_err(sdk_error("acquiring the swatch suites"))?;
    let swatch = find(suites, &s, key)?;
    let (from, index) = locate(&s, swatch.swatch)?;
    let groups = s.group.suite;
    let name = UnicodeString::new(suites.unicode_string, name);
    let mut group = groups
        .GetSwatchGroupByName
        .map_or(null_mut(), |f| unsafe { f(null_mut(), name.raw()) });
    if group.is_null() {
        check(call!(groups.NewSwatchGroup(
            null_mut(),
            sdk::AISwatchGroupKind_kAISGKindGeneric,
            -1,
            &mut group
        )))
        .and_then(|()| check(call!(groups.SetSwatchGroupName(group, name.raw()))))
        .map_err(sdk_error("making a swatch group"))?;
    }
    check(call!(
        groups.ReorderSwatchBetweenGroups(from, index, group, -1)
    ))
    .map_err(sdk_error("moving a swatch"))
}

/// Removes the swatch of `key`; the art that uses its custom colour gets the process colour.
fn remove_swatch(suites: &Suites, key: &str) -> Result<(), Error> {
    let s = SwatchSuites::acquire(suites).map_err(sdk_error("acquiring the swatch suites"))?;
    let swatch = find(suites, &s, key)?;
    if swatch.color.kind == sdk::AIColorTag_kCustomColor
        // SAFETY: the union's field is the one `kind` names.
        && is_registration(&s, unsafe { swatch.color.c.c.color })?
    {
        return Err(Error::Type(format!(
            "Unable to remove '{}': it is read-only.",
            &key[PREFIX.len()..]
        )));
    }
    let list = s.list.suite;
    check(call!(list.RemoveSwatch(null_mut(), swatch.swatch, 1)))
        .map_err(sdk_error("removing a swatch"))
}

// The natives of scriptographer-core's swatches (`setupSwatches()`):

pub fn natives(engine: &mut V8) -> Result<Vec<(&'static str, Handle)>, Error> {
    let natives: [(&'static str, HostFunction<Handle>); 4] = [
        ("getKeys", get_keys),
        ("getGroup", get_group),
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

/// Makes the document of the project in `args` current, as the SDK reads only that.
fn make_document_current(call: &mut dyn Call<Handle>, args: &[Value<Handle>]) -> Result<(), Error> {
    match document_arg(call, args)? {
        Some(document) => with_bridge(call, |bridge| make_current(&bridge.suites, document)),
        None => Err(Error::Script("not a document of the app".into())),
    }
}

fn key_arg(call: &mut dyn Call<Handle>, args: &[Value<Handle>]) -> Result<String, Error> {
    call.to_string(args.get(1).unwrap_or(&Value::Undefined))
}

/// `getKeys(project)`: the keys of the document's swatches as JSON, in the panel's order.
fn get_keys(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    make_document_current(call, args)?;
    let keys = with_bridge(call, |bridge| keys(&bridge.suites))?
        .map_err(sdk_error("reading the swatches"))?;
    Ok(Value::String(json!(keys).to_string()))
}

fn get_group(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    make_document_current(call, args)?;
    let key = key_arg(call, args)?;
    let group = with_bridge(call, |bridge| group(&bridge.suites, &key))??;
    Ok(group.map_or(Value::Null, Value::String))
}

/// `add(project, definition, group)`: makes the swatch or pattern definition a swatch of the
/// document, in the group named `group` unless it's null, and returns its key.
fn add(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    make_document_current(call, args)?;
    let Some(Value::Js(definition)) = args.get(1) else {
        return Err(Error::Script("add: no definition".into()));
    };
    let key = super::write::write_definition(call, definition)?;
    if let Some(Value::String(group)) = args.get(2) {
        with_bridge(call, |bridge| set_group(&bridge.suites, &key, group))??;
    }
    Ok(Value::String(key))
}

fn remove(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    make_document_current(call, args)?;
    let key = key_arg(call, args)?;
    with_bridge(call, |bridge| remove_swatch(&bridge.suites, &key))??;
    Ok(Value::Undefined)
}
