//! The effects scripts define (`new Effect({ type, label, parameters, onApply })`, core's
//! `src/effects.js`) as Illustrator's live effects, in Effect › Scriptographer. Illustrator asks
//! for an effect's art when its input changes (Go): the script's `onApply()` draws it from the
//! input art, with the instance's parameters, kept as JSON in its dictionary.

use std::ffi::CString;

use illustrator_sdk as sdk;
use scriptographer_runtime::{Call, Engine, Error, HostFunction, V8, Value};
use serde_json::{Map, Value as Json};

use crate::bridge::{self, read, write};
use crate::console::Console;
use crate::suites::{Suites, call, check};
use crate::unicode::UnicodeString;

type Handle = <V8 as Engine>::Handle;

/// The effects the scripts defined, each once registered with Illustrator, which has no way to
/// remove one: a forgotten effect leaves its art as it is.
#[derive(Default)]
pub struct Registry {
    effects: Vec<Registered>,
}

struct Registered {
    kind: String,
    /// The parameters as Palette components, which their defaults come from.
    parameters: Json,
    defined: bool,
    handle: sdk::AILiveEffectHandle,
    /// The strings Illustrator was given, kept alive as it may keep them.
    _strings: [CString; 3],
}

impl Registry {
    fn define(
        &mut self,
        suites: &Suites,
        plugin: sdk::SPPluginRef,
        kind: &str,
        label: &str,
        parameters: Json,
    ) -> Result<(), Error> {
        if kind.contains('.') {
            return Err(Error::Type(format!(
                "Invalid effect type: '{kind}', which can't have a dot."
            )));
        }
        if let Some(effect) = self.effects.iter_mut().find(|effect| effect.kind == kind) {
            effect.parameters = parameters;
            effect.defined = true;
            return Ok(());
        }
        let text = |text: String| {
            CString::new(text)
                .map_err(|_| Error::Type("an effect's type and label can't have NUL".into()))
        };
        let strings = [
            text(format!("Scriptographer {kind}"))?,
            text(label.to_owned())?,
            text("Scriptographer".into())?,
        ];
        let effect_suite = suites.live_effect;
        let mut data = sdk::AILiveEffectData {
            self_: plugin,
            name: strings[0].as_ptr(),
            title: strings[1].as_ptr().cast_mut(),
            majorVersion: 1,
            minorVersion: 0,
            prefersAsInput: (sdk::AIStyleFilterPreferredInputArtType_kGroupInputArt
                | sdk::AIStyleFilterPreferredInputArtType_kPathInputArt
                | sdk::AIStyleFilterPreferredInputArtType_kCompoundPathInputArt)
                as i32,
            styleFilterFlags: sdk::AIStyleFilterFlags_kPostEffectFilter as i32,
        };
        let mut handle = std::ptr::null_mut();
        check(call!(effect_suite.AddLiveEffect(&mut data, &mut handle)))
            .map_err(sdk_error("adding the effect"))?;
        let mut menu = sdk::AddLiveEffectMenuData {
            category: strings[2].as_ptr().cast_mut(),
            title: strings[1].as_ptr().cast_mut(),
            options: 0,
        };
        let (mut item, mut group) = (std::ptr::null_mut(), std::ptr::null_mut());
        check(call!(effect_suite.AddLiveEffectMenuItem(
            handle,
            strings[0].as_ptr(),
            &mut menu,
            &mut item,
            &mut group
        )))
        .map_err(sdk_error("adding the effect's menu item"))?;
        self.effects.push(Registered {
            kind: kind.to_owned(),
            parameters,
            defined: true,
            handle,
            _strings: strings,
        });
        Ok(())
    }

    fn forget(&mut self, kind: &str) {
        if let Some(effect) = self.effects.iter_mut().find(|effect| effect.kind == kind) {
            effect.defined = false;
        }
    }

    /// The type of the effect `handle` and its default parameters, while a script defines it.
    pub fn effect(&self, handle: sdk::AILiveEffectHandle) -> Option<(String, Json)> {
        let effect = self
            .effects
            .iter()
            .find(|effect| effect.handle == handle && effect.defined)?;
        let defaults: Map<String, Json> = effect
            .parameters
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, component)| (key.clone(), component["value"].clone()))
            .collect();
        Some((effect.kind.clone(), Json::Object(defaults)))
    }
}

/// The natives core's `src/effects.js` talks through: `define(type, label, parameters,
/// interactive)`, the parameters as JSON, and `forget(type)`.
pub fn natives(engine: &mut V8) -> Result<Vec<(&'static str, Handle)>, Error> {
    let natives: [(&'static str, HostFunction<Handle>); 2] =
        [("define", define), ("forget", forget)];
    natives
        .into_iter()
        .map(|(name, function)| Ok((name, engine.function(name, function)?)))
        .collect()
}

fn define(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let text = |call: &mut dyn Call<Handle>, index: usize| {
        call.to_string(args.get(index).unwrap_or(&Value::Undefined))
    };
    let (kind, label, parameters) = (text(call, 0)?, text(call, 1)?, text(call, 2)?);
    let parameters = serde_json::from_str(&parameters).unwrap_or(Json::Null);
    bridge::with_bridge(call, |bridge| {
        let (suites, plugin) = (bridge.suites, bridge.plugin);
        bridge
            .effects
            .define(&suites, plugin, &kind, &label, parameters)
    })??;
    Ok(Value::Undefined)
}

fn forget(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let kind = call.to_string(args.first().unwrap_or(&Value::Undefined))?;
    bridge::with_bridge(call, |bridge| bridge.effects.forget(&kind))?;
    Ok(Value::Undefined)
}

/// Illustrator asks for an effect instance's parameters: a new one gets the effect's defaults.
/// (The script's dialog for them comes with palettes.)
pub fn edit_parameters(
    console: &Console,
    suites: &Suites,
    message: &sdk::AILiveEffectEditParamMessage,
) -> Result<(), sdk::ASErr> {
    if parameters(suites, message.parameters).is_none()
        && let Some((_, defaults)) = console.effect(message.effect)
    {
        set_parameters(suites, message.parameters, &defaults.to_string())?;
    }
    Ok(())
}

/// Illustrator asks for an effect's art (Go): the script's `onApply()` draws it from the input art,
/// which it replaces. An effect no script defines, or one that fails, leaves the art as it is.
pub fn go(
    console: &mut Console,
    suites: &Suites,
    message: &mut sdk::AILiveEffectGoMessage,
) -> Result<(), sdk::ASErr> {
    let Some((kind, defaults)) = console.effect(message.effect) else {
        return Ok(());
    };
    let parameters = parameters(suites, message.parameters).unwrap_or_else(|| defaults.to_string());
    let Some(input) = read::tree(suites, message.art)? else {
        return Ok(());
    };
    let output = console
        .apply_effect(&kind, &parameters, &input)
        .and_then(|output| {
            write::build(
                suites,
                &output,
                sdk::AIPaintOrder_kPlaceAbove as i16,
                message.art,
            )
        });
    match output {
        Ok(art) => {
            let art_suite = suites.art;
            check(call!(art_suite.DisposeArt(message.art)))?;
            message.art = art;
        }
        Err(error) => console.report(error),
    }
    Ok(())
}

const PARAMETERS: &std::ffi::CStr = c"scriptographerParameters";

/// The instance's parameters as JSON, if it has them.
fn parameters(suites: &Suites, dictionary: sdk::AILiveEffectParameters) -> Option<String> {
    let dictionary_suite = suites.dictionary;
    let key = dictionary_suite.Key.map(|key| {
        // SAFETY: the suite's function, with a NUL-terminated name.
        unsafe { key(PARAMETERS.as_ptr()) }
    })?;
    let mut value = UnicodeString::empty(suites.unicode_string);
    check(call!(dictionary_suite.GetUnicodeStringEntry(
        dictionary,
        key,
        value.raw_mut()
    )))
    .ok()?;
    Some(value.text())
}

fn set_parameters(
    suites: &Suites,
    dictionary: sdk::AILiveEffectParameters,
    json: &str,
) -> Result<(), sdk::ASErr> {
    let dictionary_suite = suites.dictionary;
    let Some(key) = dictionary_suite.Key.map(|key| {
        // SAFETY: the suite's function, with a NUL-terminated name.
        unsafe { key(PARAMETERS.as_ptr()) }
    }) else {
        return Err(crate::suites::MISSING);
    };
    let value = UnicodeString::new(suites.unicode_string, json);
    check(call!(dictionary_suite.SetUnicodeStringEntry(
        dictionary,
        key,
        value.raw()
    )))
}

fn sdk_error(doing: &str) -> impl Fn(sdk::ASErr) -> Error + '_ {
    move |error| {
        Error::Script(format!(
            "{doing} failed: {}",
            crate::suites::error_name(error)
        ))
    }
}
