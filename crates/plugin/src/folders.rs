//! The script folders the Scriptographer panel lists, as VectorCraft's: the plug-in's Examples,
//! and the user's folders, each with a name and shown or hidden, in their order. Kept in
//! Illustrator's preferences as JSON; the folder of the plug-in's first versions becomes
//! "My Scripts".

use std::path::PathBuf;

use illustrator_sdk as sdk;
use serde_json::{Value as Json, json};

use crate::suites::{OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

const PREFIX: &std::ffi::CStr = c"Scriptographer";
const FOLDERS: &std::ffi::CStr = c"scriptFolders";
/// The single folder of the first versions.
const OLD_FOLDER: &std::ffi::CStr = c"scriptsFolder";

#[derive(Clone, PartialEq)]
pub struct ScriptFolder {
    pub name: String,
    pub path: PathBuf,
    pub visible: bool,
    /// The plug-in's Examples, whose place in the list is the user's, but not its folder.
    pub is_examples: bool,
}

/// The folders, from the preferences, with the Examples in them.
pub fn load(suites: &Suites, plugin: sdk::SPPluginRef) -> Vec<ScriptFolder> {
    let examples = examples(suites, plugin);
    let mut folders: Vec<ScriptFolder> = preference(suites, FOLDERS)
        .and_then(|text| serde_json::from_str::<Json>(&text).ok())
        .and_then(|json| json.as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|folder| {
            let is_examples = folder["examples"].as_bool() == Some(true);
            let path = if is_examples {
                examples.clone()?
            } else {
                PathBuf::from(folder["path"].as_str()?)
            };
            Some(ScriptFolder {
                name: folder["name"].as_str().unwrap_or("Scripts").to_owned(),
                path,
                visible: folder["visible"].as_bool() != Some(false),
                is_examples,
            })
        })
        .collect();
    if folders.is_empty()
        && let Some(old) = preference(suites, OLD_FOLDER).filter(|old| !old.is_empty())
    {
        folders.push(ScriptFolder {
            name: "My Scripts".into(),
            path: PathBuf::from(old),
            visible: true,
            is_examples: false,
        });
    }
    if let Some(examples) = examples
        && !folders.iter().any(|folder| folder.is_examples)
    {
        folders.insert(
            0,
            ScriptFolder {
                name: "Examples".into(),
                path: examples,
                visible: true,
                is_examples: true,
            },
        );
    }
    folders
}

/// Keeps `folders` in the preferences.
pub fn save(suites: &Suites, folders: &[ScriptFolder]) {
    let json: Vec<Json> = folders
        .iter()
        .map(|folder| {
            if folder.is_examples {
                json!({ "name": folder.name, "visible": folder.visible, "examples": true })
            } else {
                json!({
                    "name": folder.name,
                    "path": folder.path.to_string_lossy(),
                    "visible": folder.visible,
                })
            }
        })
        .collect();
    let preference = suites.preference;
    let value = UnicodeString::new(suites.unicode_string, &Json::Array(json).to_string());
    call!(preference.PutUnicodeStringPreference(PREFIX.as_ptr(), FOLDERS.as_ptr(), value.raw()));
}

fn preference(suites: &Suites, key: &std::ffi::CStr) -> Option<String> {
    let preference = suites.preference;
    let mut value = UnicodeString::empty(suites.unicode_string);
    check(call!(preference.GetUnicodeStringPreference(
        PREFIX.as_ptr(),
        key.as_ptr(),
        value.raw_mut()
    )))
    .ok()?;
    Some(value.text())
}

/// The plug-in's Examples folder, in its bundle's resources.
fn examples(suites: &Suites, plugin: sdk::SPPluginRef) -> Option<PathBuf> {
    let plugins = OptionalSuite::<sdk::SPPluginsSuite>::acquire(
        suites.basic,
        sdk::kSPPluginsSuite,
        sdk::kSPPluginsSuiteVersion,
    )?;
    let plugins_suite = plugins.suite;
    let mut file = sdk::SPPlatformFileReference { path: [0; 1024] };
    check(call!(
        plugins_suite.GetPluginFileReference(plugin, &mut file)
    ))
    .ok()?;
    let end = file.path.iter().position(|&byte| byte == 0)?;
    let bundle = PathBuf::from(String::from_utf8_lossy(&file.path[..end]).into_owned());
    let examples = bundle.join("Contents/Resources/Examples");
    examples.is_dir().then_some(examples)
}
