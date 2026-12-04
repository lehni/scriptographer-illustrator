//! The effects scripts define (`new Effect({ type, label, parameters, onApply })`, core's
//! `src/effects.js`) as Illustrator's live effects, in Effect › Scriptographer. Illustrator asks
//! for an effect's art when its input changes (Go): the script's `onApply()` draws it from the
//! input art, with the instance's parameters, kept as JSON in its dictionary.

use std::cell::RefCell;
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
/// remove one: a forgotten effect leaves its art as it is. Shared by the scripts' runtimes, each
/// effect run by the script that last defined it.
#[derive(Default)]
pub struct Registry {
    effects: Vec<Registered>,
}

struct Registered {
    kind: String,
    /// The script that defines it.
    owner: u64,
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
        owner: u64,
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
            effect.owner = owner;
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
            owner,
            parameters,
            defined: true,
            handle,
            _strings: strings,
        });
        Ok(())
    }

    fn forget(&mut self, owner: u64, kind: &str) {
        if let Some(effect) = self
            .effects
            .iter_mut()
            .find(|effect| effect.kind == kind && effect.owner == owner)
        {
            effect.defined = false;
        }
    }

    /// Forgets the effects script `owner` defined, which ended.
    pub fn forget_owner(&mut self, owner: u64) {
        for effect in self
            .effects
            .iter_mut()
            .filter(|effect| effect.owner == owner)
        {
            effect.defined = false;
        }
    }

    /// Whether script `owner` defines effects, which keep it running.
    pub fn defines(&self, owner: u64) -> bool {
        self.effects
            .iter()
            .any(|effect| effect.owner == owner && effect.defined)
    }

    /// The type of the effect `handle`, its default parameters, and the script that defines it.
    /// The script that defines effect `kind`.
    pub fn owner(&self, kind: &str) -> Option<u64> {
        self.effects
            .iter()
            .find(|effect| effect.kind == kind && effect.defined)
            .map(|effect| effect.owner)
    }

    pub fn effect(&self, handle: sdk::AILiveEffectHandle) -> Option<(String, Json, u64)> {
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
        Some((effect.kind.clone(), Json::Object(defaults), effect.owner))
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
        let (suites, plugin, owner) = (bridge.suites, bridge.plugin, bridge.script);
        bridge
            .effects
            .borrow_mut()
            .define(&suites, plugin, owner, &kind, &label, parameters)
    })??;
    Ok(Value::Undefined)
}

fn forget(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let kind = call.to_string(args.first().unwrap_or(&Value::Undefined))?;
    bridge::with_bridge(call, |bridge| {
        bridge.effects.borrow_mut().forget(bridge.script, &kind)
    })?;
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
        && let Some((_, defaults, _)) = console.effect(message.effect)
    {
        set_parameters(suites, message.parameters, &defaults.to_string())?;
    }
    Ok(())
}

thread_local! {
    /// The art whose script effects Illustrator asked for while a script ran, which then kept
    /// their art as it was: they draw again once it's over ([`redraw_deferred`]).
    static DEFERRED: RefCell<Vec<sdk::AIArtHandle>> = const { RefCell::new(Vec::new()) };
}

/// Illustrator asked for the effects of `art` while a script ran, which they need.
pub fn defer(art: sdk::AIArtHandle) {
    DEFERRED.with_borrow_mut(|deferred| {
        if !art.is_null() && !deferred.contains(&art) {
            deferred.push(art);
        }
    });
}

pub fn has_deferred() -> bool {
    DEFERRED.with_borrow(|deferred| !deferred.is_empty())
}

/// Has Illustrator draw the effects again that it asked for while a script ran.
pub fn redraw_deferred(suites: &Suites) {
    let arts = DEFERRED.with_borrow_mut(std::mem::take);
    if arts.is_empty() {
        return;
    }
    let art_suite = suites.art;
    for art in arts {
        // Unless the script removed it meanwhile:
        // SAFETY: the suite's function, which checks any handle.
        let is_valid = art_suite
            .ValidArt
            .is_some_and(|valid| unsafe { valid(art, 1) } != 0);
        if is_valid {
            call!(art_suite.MarkDirty(art, 1));
        }
    }
}

/// Illustrator asks for an effect's art (Go): the script's `onApply()` draws it from the input art,
/// which it replaces. An effect no script defines, or one that fails, leaves the art as it is.
pub fn go(
    console: &mut Console,
    suites: &Suites,
    message: &mut sdk::AILiveEffectGoMessage,
) -> Result<(), sdk::ASErr> {
    let Some((kind, defaults, owner)) = console.effect(message.effect) else {
        return Ok(());
    };
    let parameters = parameters(suites, message.parameters).unwrap_or_else(|| defaults.to_string());
    let Some(input) = read::tree(suites, message.art)? else {
        return Ok(());
    };
    let input = unwrapped(input);
    let output = console
        .apply_effect(owner, &kind, &parameters, &input)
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

/// What the script effects of the selected art draw of it as it is now, as Paper.js JSON, with the
/// script of the last effect. While a tool drags, Illustrator only draws effects once it's done,
/// and the overlay shows these meanwhile. An effect that fails shows nothing here: Illustrator
/// reports it when it runs it.
pub fn previews(console: &mut Console, suites: &Suites) -> Vec<(u64, Json)> {
    let mut selected = Vec::new();
    for layer in read::layers(suites).unwrap_or_default() {
        find_selected(suites, layer, &mut selected);
    }
    selected
        .into_iter()
        .filter_map(|(art, effects)| {
            let mut output = unwrapped(read::tree(suites, art).ok()??);
            let mut last = None;
            for effect in effects {
                let kind = effect["type"].as_str()?;
                let owner = console.effect_owner(kind)?;
                let parameters = effect["parameters"].to_string();
                output = console
                    .apply_effect(owner, kind, &parameters, &output)
                    .ok()?;
                last = Some(owner);
            }
            Some((last?, output))
        })
        .collect()
}

/// The selected art in `art` that has script effects, with them.
fn find_selected(
    suites: &Suites,
    art: sdk::AIArtHandle,
    found: &mut Vec<(sdk::AIArtHandle, Vec<Json>)>,
) {
    let art_suite = suites.art;
    let mut attributes = 0;
    let selected = sdk::AIArtUserAttr_kArtSelected as i32;
    if call!(art_suite.GetArtUserAttr(art, selected, &mut attributes)) == 0 && attributes != 0 {
        let effects = art_effects(suites, art).unwrap_or_default();
        if !effects.is_empty() {
            found.push((art, effects));
            return;
        }
    }
    if read::kind(suites, art).is_ok_and(read::is_container) {
        for child in read::children(suites, art).unwrap_or_default() {
            find_selected(suites, child, found);
        }
    }
}

/// The script effects on `art`, as Paper.js JSON (`{ type, parameters }`), in the order they
/// apply. Illustrator's own effects aren't Paper.js's, and stay as they are.
pub fn art_effects(suites: &Suites, art: sdk::AIArtHandle) -> Result<Vec<Json>, sdk::ASErr> {
    let Some(parser) = Parser::new(suites, art)? else {
        return Ok(Vec::new());
    };
    let parser_suite = suites.art_style_parser;
    let mut effects = Vec::new();
    for effect in parser.post_effects() {
        let Some(kind) = script_kind(suites, effect) else {
            continue;
        };
        let mut dictionary = std::ptr::null_mut();
        check(call!(
            parser_suite.GetLiveEffectParams(effect, &mut dictionary)
        ))?;
        let parameters = parameters(suites, dictionary)
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_else(|| Json::Object(Map::new()));
        effects.push(serde_json::json!({ "type": kind, "parameters": parameters }));
    }
    Ok(effects)
}

/// Gives `art` the script effects `effects` (Paper.js JSON) in place of those it has, after
/// Illustrator's own. An effect no script defines is an error; a hidden one is left out.
pub fn set_art_effects(
    suites: &Suites,
    art: sdk::AIArtHandle,
    effects: &[Json],
) -> Result<(), Error> {
    let failed = |doing: &'static str| sdk_error(doing);
    let parser = Parser::new(suites, art).map_err(failed("reading the art's style"))?;
    let Some(parser) = parser else {
        return Err(Error::Script(
            "the art has no style to add effects to".into(),
        ));
    };
    let (parser_suite, effect_suite, dictionary_suite) = (
        suites.art_style_parser,
        suites.live_effect,
        suites.dictionary,
    );
    for effect in parser.post_effects() {
        if script_kind(suites, effect).is_some() {
            check(call!(parser_suite.RemovePostEffect(
                parser.parser,
                effect,
                1
            )))
            .map_err(failed("removing an effect"))?;
        }
    }
    for json in effects
        .iter()
        .filter(|json| json.get("visible") != Some(&Json::Bool(false)))
    {
        let kind = json.get("type").and_then(Json::as_str).unwrap_or_default();
        let name = CString::new(format!("{PREFIX}{kind}"))
            .map_err(|_| Error::Type(format!("Invalid effect type: '{kind}'")))?;
        let mut handle = std::ptr::null_mut();
        if call!(effect_suite.GetLiveEffectHandleByName(name.as_ptr(), &mut handle)) != 0
            || handle.is_null()
        {
            return Err(Error::Script(format!(
                "No script defines the effect '{kind}'"
            )));
        }
        let mut dictionary = std::ptr::null_mut();
        check(call!(
            effect_suite.CreateLiveEffectParameters(&mut dictionary)
        ))
        .map_err(failed("making an effect's parameters"))?;
        let parameters = json
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| Json::Object(Map::new()));
        let mut effect = std::ptr::null_mut();
        let made = set_parameters(suites, dictionary, &parameters.to_string()).and_then(|()| {
            check(call!(parser_suite.NewParserLiveEffect(
                handle,
                dictionary,
                &mut effect
            )))
        });
        // The effect holds its parameters now:
        call!(dictionary_suite.Release(dictionary));
        made.map_err(failed("making an effect"))?;
        let count = call!(parser_suite.CountPostEffects(parser.parser));
        check(call!(parser_suite.InsertNthPostEffect(
            parser.parser,
            count,
            effect
        )))
        .map_err(failed("adding an effect"))?;
    }
    let (style_suite, mut style) = (suites.art_style, std::ptr::null_mut());
    check(call!(
        parser_suite.CreateNewStyle(parser.parser, &mut style)
    ))
    .map_err(failed("making the art's style"))?;
    check(call!(style_suite.SetArtStyle(art, style))).map_err(failed("setting the art's style"))
}

/// The names of the effects scripts define start with this, then their type.
const PREFIX: &str = "Scriptographer ";

/// The type of a script effect, from its name; none for Illustrator's own.
fn script_kind(suites: &Suites, effect: sdk::AIParserLiveEffect) -> Option<String> {
    let (parser_suite, effect_suite) = (suites.art_style_parser, suites.live_effect);
    let mut handle = std::ptr::null_mut();
    check(call!(parser_suite.GetLiveEffectHandle(effect, &mut handle))).ok()?;
    let mut name = std::ptr::null();
    check(call!(effect_suite.GetLiveEffectName(handle, &mut name))).ok()?;
    if name.is_null() {
        return None;
    }
    // SAFETY: Illustrator's NUL-terminated name of the effect, which it keeps.
    let name = unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy();
    name.strip_prefix(PREFIX).map(str::to_owned)
}

/// A parser of an art's style, disposed when dropped.
struct Parser<'a> {
    suites: &'a Suites,
    parser: sdk::AIStyleParser,
}

impl<'a> Parser<'a> {
    /// The parsed style of `art`; none when it has none.
    fn new(suites: &'a Suites, art: sdk::AIArtHandle) -> Result<Option<Self>, sdk::ASErr> {
        let (style_suite, parser_suite) = (suites.art_style, suites.art_style_parser);
        let mut style = std::ptr::null_mut();
        if call!(style_suite.GetArtStyle(art, &mut style)) != 0 || style.is_null() {
            return Ok(None);
        }
        let mut parser = std::ptr::null_mut();
        check(call!(parser_suite.NewParser(&mut parser)))?;
        let parser = Self { suites, parser };
        check(call!(parser_suite.ParseStyle(parser.parser, style)))?;
        Ok(Some(parser))
    }

    fn post_effects(&self) -> Vec<sdk::AIParserLiveEffect> {
        let parser_suite = self.suites.art_style_parser;
        let count = call!(parser_suite.CountPostEffects(self.parser));
        (0..count)
            .filter_map(|n| {
                let mut effect = std::ptr::null_mut();
                check(call!(parser_suite.GetNthPostEffect(
                    self.parser,
                    n,
                    &mut effect
                )))
                .ok()
                .map(|()| effect)
            })
            .collect()
    }
}

impl Drop for Parser<'_> {
    fn drop(&mut self) {
        let parser_suite = self.suites.art_style_parser;
        call!(parser_suite.DisposeParser(self.parser));
    }
}

/// The art an effect's script gets: Illustrator gives an effect the art its own paint made, in a
/// group with a copy of the path for each fill and stroke, even for a single one, where scripts
/// get the item itself, with the fill and the stroke of the copies that paint them.
fn unwrapped(mut art: Json) -> Json {
    let geometry = |art: &Json| {
        let props = &art[1];
        [
            art[0].clone(),
            props["segments"].clone(),
            props["closed"].clone(),
            props["children"].clone(),
        ]
    };
    loop {
        let children = art.get(1).and_then(|props| props["children"].as_array());
        let only = match children.map(Vec::as_slice) {
            Some(copies @ [first, rest @ ..])
                if art[0] == "Group"
                    && rest.iter().all(|child| geometry(child) == geometry(first)) =>
            {
                let mut item = first.clone();
                for copy in copies {
                    for (paint, keys) in PAINT {
                        if !copy[1][paint].is_null()
                            && let Some(props) = item.get_mut(1).and_then(Json::as_object_mut)
                        {
                            for key in keys {
                                props.insert((*key).into(), copy[1][*key].clone());
                            }
                        }
                    }
                }
                item
            }
            _ => return art,
        };
        art = only;
    }
}

/// The paints of a path, and the style properties that go with each.
const PAINT: [(&str, &[&str]); 2] = [
    ("fillColor", &["fillColor", "fillRule"]),
    (
        "strokeColor",
        &[
            "strokeColor",
            "strokeWidth",
            "strokeCap",
            "strokeJoin",
            "miterLimit",
            "dashArray",
            "dashOffset",
        ],
    ),
];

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
