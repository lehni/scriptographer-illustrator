//! The natives of scriptographer-core's documents (`setupDocuments()`): Illustrator's documents
//! as the projects of `paper.projects`, which scripts open, create, save, export, show and close.

use illustrator_sdk as sdk;
use scriptographer_runtime::{Call, Error, HostFunction, V8, Value};
use serde_json::json;

use super::{Handle, make_current, sdk_error, with_bridge};
use crate::file_path::FilePath;
use crate::suites::{MISSING, OptionalSuite, Suites, call, check};
use crate::unicode::UnicodeString;

/// Illustrator's own format, which `save()` writes.
const NATIVE_FORMAT: &std::ffi::CStr = c"Adobe Illustrator Any Format Writer";

// The options of `AIFileFormatOptions` (AIFileFormat.h) that the bindings don't cover:
const EXPORT: i32 = 1 << 1;
const WRITE: i32 = 1 << 9;
const SUPPRESS_UI: i32 = 1 << 21;

pub fn natives(engine: &mut V8) -> Result<Vec<(&'static str, Handle)>, Error> {
    let natives: [(&'static str, HostFunction<Handle>); 10] = [
        ("getName", get_name),
        ("getPath", get_path),
        ("isModified", is_modified),
        ("getExportFormats", get_export_formats),
        ("open", open),
        ("create", create),
        ("save", save),
        ("export", export),
        ("show", show),
        ("close", close),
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

/// The document of the project in `args`, `None` for a project of a script's own.
pub(super) fn document_arg(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
) -> Result<Option<sdk::AIDocumentHandle>, Error> {
    let Some(Value::Js(project)) = args.first() else {
        return Ok(None);
    };
    match call.get(project, "host")? {
        Value::Js(host) => match call.get(&host, "document")? {
            Value::Number(document) => Ok(Some(document as usize as sdk::AIDocumentHandle)),
            _ => Ok(None),
        },
        _ => Ok(None),
    }
}

/// The document of the project in `args`, which has to be one, with what the script changed of
/// it written, so it saves, exports and closes what the script drew.
fn document(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
) -> Result<sdk::AIDocumentHandle, Error> {
    match (document_arg(call, args)?, args.first()) {
        (Some(document), Some(Value::Js(project))) => {
            super::write_project(call, document, project)?;
            Ok(document)
        }
        _ => Err(Error::Script("not a document of the app".into())),
    }
}

fn text_arg(
    call: &mut dyn Call<Handle>,
    args: &[Value<Handle>],
    index: usize,
) -> Result<String, Error> {
    call.to_string(args.get(index).unwrap_or(&Value::Undefined))
}

fn get_name(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    match document_arg(call, args)? {
        Some(document) => {
            let name = with_bridge(call, |bridge| {
                let document_suite = bridge.suites.document;
                let mut name = UnicodeString::empty(bridge.suites.unicode_string);
                check(call!(
                    document_suite.GetDocumentFileNameFromHandle(document, name.raw_mut())
                ))
                .map(|_| name.text())
            })?
            .map_err(sdk_error("GetDocumentFileNameFromHandle"))?;
            Ok(Value::String(name))
        }
        None => Ok(Value::Null),
    }
}

/// The path of the document's file, `null` while it was never saved.
fn get_path(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    match document_arg(call, args)? {
        Some(document) => {
            let path = with_bridge(call, |bridge| {
                let document_suite = bridge.suites.document;
                let mut file = FilePath::empty(&bridge.suites)?;
                check(call!(
                    document_suite.GetDocumentFileSpecificationFromHandle(document, &mut file.raw)
                ))?;
                Ok(file.existing())
            })?
            .map_err(sdk_error("GetDocumentFileSpecificationFromHandle"))?;
            Ok(path.map_or(Value::Null, Value::String))
        }
        None => Ok(Value::Null),
    }
}

fn is_modified(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    match document_arg(call, args)? {
        Some(_) => {
            let document = document(call, args)?;
            let modified = with_bridge(call, |bridge| {
                make_current(&bridge.suites, document);
                let document_suite = bridge.suites.document;
                let mut modified = 0;
                let written = bridge
                    .documents
                    .iter()
                    .any(|d| d.document == document && d.written);
                check(call!(document_suite.GetDocumentModified(&mut modified)))
                    .map(|_| written || modified != 0)
            })?
            .map_err(sdk_error("GetDocumentModified"))?;
            Ok(Value::Bool(modified))
        }
        None => Ok(Value::Bool(false)),
    }
}

/// A format Illustrator exports or writes, named by its first extension.
struct ExportFormat {
    format: String,
    /// Illustrator's name, which it writes the format by.
    name: String,
    title: String,
    extensions: Vec<String>,
}

/// The formats Illustrator exports or writes.
fn export_formats(suites: &Suites) -> Result<Vec<ExportFormat>, sdk::ASErr> {
    let acquired = OptionalSuite::<sdk::AIFileFormatSuite>::acquire(
        suites.basic,
        sdk::kAIFileFormatSuite,
        sdk::kAIFileFormatSuiteVersion,
    )
    .ok_or(MISSING)?;
    let formats_suite = acquired.suite;
    let mut count = 0;
    check(call!(formats_suite.CountFileFormats(&mut count)))?;
    let mut formats: Vec<ExportFormat> = Vec::new();
    for index in 0..count {
        let mut format = std::ptr::null_mut();
        let mut options = 0;
        let mut name = std::ptr::null();
        let mut title = UnicodeString::empty(suites.unicode_string);
        let mut extension = UnicodeString::empty(suites.unicode_string);
        if call!(formats_suite.GetNthFileFormat(index, &mut format)) != 0
            || call!(formats_suite.GetFileFormatOptions(format, &mut options)) != 0
            || options & (EXPORT | WRITE) == 0
            || call!(formats_suite.GetFileFormatName(format, &mut name)) != 0
            || name.is_null()
            || call!(formats_suite.GetFileFormatTitle(format, title.raw_mut())) != 0
            || call!(formats_suite.GetFileFormatExtension(format, extension.raw_mut())) != 0
        {
            continue;
        }
        let extensions: Vec<String> = extension
            .text()
            .split([',', ';', ' '])
            .filter(|extension| !extension.is_empty())
            .map(str::to_lowercase)
            .collect();
        if let Some(first) = extensions.first().cloned()
            && !formats.iter().any(|format| format.format == first)
        {
            // SAFETY: the format's name, a NUL-terminated string Illustrator keeps.
            let name = unsafe { std::ffi::CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned();
            formats.push(ExportFormat {
                format: first,
                name,
                title: title.text(),
                extensions,
            });
        }
    }
    Ok(formats)
}

fn get_export_formats(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    _args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let formats = with_bridge(call, |bridge| export_formats(&bridge.suites))?
        .map_err(sdk_error("listing the file formats"))?;
    let formats: Vec<_> = formats
        .into_iter()
        .map(|format| json!({ "format": format.format, "name": format.title, "extensions": format.extensions }))
        .collect();
    Ok(Value::String(json!(formats).to_string()))
}

/// The project of the document a script opened or created. Unless `activate` is `false`, it stays
/// in front once the run is over, else the one in front comes back.
fn opened(
    call: &mut dyn Call<Handle>,
    document: sdk::AIDocumentHandle,
    activate: Option<&Value<Handle>>,
) -> Result<Value<Handle>, Error> {
    let activate = !matches!(activate, Some(Value::Bool(false)));
    with_bridge(call, |bridge| {
        if activate || bridge.front.is_null() {
            bridge.front = document;
            Ok(())
        } else {
            let list = bridge.suites.document_list;
            check(call!(list.Activate(bridge.front, 1)))
        }
    })?
    .map_err(sdk_error("Activate"))?;
    // The bridge makes the project of a document it didn't know:
    let known = with_bridge(call, |bridge| {
        bridge
            .documents
            .iter()
            .find(|d| d.document == document)
            .map(|d| d.project.clone())
    })?;
    let project = match known {
        Some(project) => project,
        None => super::add_project(call, document)?,
    };
    Ok(Value::Js(project))
}

fn open(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let path = text_arg(call, args, 0)?;
    let document = with_bridge(call, |bridge| {
        let list = bridge.suites.document_list;
        let file = FilePath::from(&bridge.suites, &path)?;
        let mut document = std::ptr::null_mut();
        check(call!(list.Open(
            &file.raw,
            sdk::AIColorModel_kAIRGBColorModel,
            sdk::_ActionDialogStatus_kDialogOff,
            0,
            &mut document
        )))
        .map(|_| document)
    })?
    .map_err(|error| {
        Error::Script(format!(
            "Unable to open '{path}': {}",
            crate::suites::error_name(error)
        ))
    })?;
    opened(call, document, args.get(1))
}

fn create(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let size = |index: usize| match args.get(index) {
        Some(Value::Number(value)) => Some(*value),
        _ => None,
    };
    let (width, height) = (size(0), size(1));
    let document = with_bridge(call, |bridge| {
        let list = bridge.suites.document_list;
        let mut preset = UnicodeString::empty(bridge.suites.unicode_string);
        let title = UnicodeString::empty(bridge.suites.unicode_string);
        let custom = FilePath::empty(&bridge.suites)?;
        // Illustrator's default size, Letter, without one:
        let mut parameters = sdk::AINewDocumentPreset {
            // SAFETY: bitwise copies of the title and file, which `title` and `custom` own and
            // destroy after `New()`, which only reads them.
            docTitle: unsafe { std::ptr::read(title.raw()) },
            docWidth: width.unwrap_or(612.0),
            docHeight: height.unwrap_or(792.0),
            docNumArtboards: 1,
            docArtboardLayout: sdk::AIArtboardLayout_kAIArtboardLayoutGridByRow,
            docArtboardRowsOrCols: 1,
            docColorMode: sdk::AIColorModel_kAIRGBColorModel,
            docUnits: sdk::AIDocumentRulerUnitValue_kPointsUnits,
            docPreviewMode: sdk::AIPreviewMode_kAIPreviewModeDefault,
            docTransparencyGrid: sdk::AITransparencyGrid_kAITransparencyGridNone,
            docRasterResolution: sdk::AIRasterResolution_kAIRasterResolutionScreen,
            docCustomFile: unsafe { std::ptr::read(&custom.raw) },
            ..Default::default()
        };
        let mut document = std::ptr::null_mut();
        check(call!(list.New(
            preset.raw_mut(),
            &mut parameters,
            sdk::_ActionDialogStatus_kDialogOff,
            &mut document
        )))
        .map(|_| document)
    })?
    .map_err(sdk_error("creating a document"))?;
    opened(call, document, args.get(2))
}

fn save(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let document = document(call, args)?;
    let path = text_arg(call, args, 1)?;
    let current = get_path(call, &Value::Undefined, args)?;
    with_bridge(call, |bridge| {
        let suites = &bridge.suites;
        make_current(suites, document);
        if matches!(&current, Value::String(current) if *current == path) {
            let list = suites.document_list;
            check(call!(list.Save(document)))
        } else {
            // A new file: Save As, in Illustrator's own format.
            play_save_as(suites, &path)
        }
        .map(|_| {
            // What it wrote is saved now:
            if let Some(saved) = bridge.documents.iter_mut().find(|d| d.document == document) {
                saved.written = false;
            }
        })
    })?
    .map_err(|error| {
        Error::Script(format!(
            "Unable to save '{path}': {}",
            crate::suites::error_name(error)
        ))
    })?;
    Ok(Value::Undefined)
}

/// Saves the current document as `path`, in Illustrator's own format, as File › Save As does.
fn play_save_as(suites: &Suites, path: &str) -> Result<(), sdk::ASErr> {
    let acquired = OptionalSuite::<sdk::AIActionManagerSuite>::acquire(
        suites.basic,
        sdk::kAIActionManagerSuite,
        sdk::kAIActionManagerSuiteVersion,
    )
    .ok_or(MISSING)?;
    let actions = acquired.suite;
    let mut parameters = std::ptr::null_mut();
    check(call!(actions.AINewActionParamValue(&mut parameters)))?;
    let name = UnicodeString::new(suites.unicode_string, path);
    let result = check(call!(actions.AIActionSetStringUS(
        parameters,
        u32::from_be_bytes(*b"name"),
        name.raw()
    )))
    .and_then(|_| {
        check(call!(actions.AIActionSetString(
            parameters,
            u32::from_be_bytes(*b"frmt"),
            NATIVE_FORMAT.as_ptr()
        )))
    })
    .and_then(|_| {
        check(call!(actions.PlayActionEvent(
            c"adobe_saveDocumentAs".as_ptr(),
            sdk::_ActionDialogStatus_kDialogOff,
            parameters
        )))
    });
    call!(actions.AIDeleteActionParamValue(parameters));
    result
}

fn export(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let document = document(call, args)?;
    let (path, format) = (text_arg(call, args, 1)?, text_arg(call, args, 2)?);
    with_bridge(call, |bridge| {
        let suites = &bridge.suites;
        let name = export_formats(suites)?
            .into_iter()
            .find(|entry| entry.format == format)
            .map(|entry| entry.name)
            .ok_or(sdk::kSPBadParameterError)?;
        let name = std::ffi::CString::new(name).map_err(|_| sdk::kSPBadParameterError)?;
        make_current(suites, document);
        let file = FilePath::from(suites, &path)?;
        let document_suite = suites.document;
        let options = EXPORT | SUPPRESS_UI;
        check(call!(document_suite.WriteDocumentWithOptions(
            &file.raw,
            name.as_ptr(),
            options,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut()
        )))
    })?
    .map_err(|error| {
        Error::Script(format!(
            "Unable to export '{path}': {}",
            crate::suites::error_name(error)
        ))
    })?;
    Ok(Value::Undefined)
}

/// Brings the document to the front, where it stays once the run is over.
fn show(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let document = document(call, args)?;
    with_bridge(call, |bridge| {
        bridge.front = document;
        let list = bridge.suites.document_list;
        check(call!(list.Activate(document, 1)))
    })?
    .map_err(sdk_error("Activate"))?;
    Ok(Value::Undefined)
}

/// Closes the document, unsaved changes and all: the bundle checks for those.
fn close(
    call: &mut dyn Call<Handle>,
    _this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let document = document(call, args)?;
    let project = with_bridge(call, |bridge| {
        let suites = bridge.suites;
        make_current(&suites, document);
        let (document_suite, list) = (suites.document, suites.document_list);
        call!(document_suite.SetDocumentModified(0));
        check(call!(list.Close(document)))?;
        // The front one stays in front, or the one Illustrator shows instead:
        if bridge.front == document {
            call!(document_suite.GetDocument(&mut bridge.front));
        }
        let at = bridge.documents.iter().position(|d| d.document == document);
        Ok(at.map(|at| bridge.documents.remove(at).project))
    })?
    .map_err(sdk_error("Close"))?;
    if let Some(project) = project {
        scriptographer_runtime::method(call, &project, "remove", &[])?;
    }
    Ok(Value::Undefined)
}
