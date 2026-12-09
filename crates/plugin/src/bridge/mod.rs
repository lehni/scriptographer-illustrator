//! The document bridge (docs/bridge.md): Illustrator's document as a Paper.js project, which reads
//! its art through the project's host as scripts touch it, and whose changes go back to the art
//! once a script ran. Adapted from VectorCraft's bridge (MIT/Apache-2.0).

mod alpha;
mod artboards;
mod documents;
mod keys;
pub mod pattern;
mod placed;
pub mod raster;
pub mod read;
mod shape;
mod swatch;
pub mod symbol;
pub mod text;
mod view;
pub mod write;

use std::cell::RefCell;
use std::rc::Rc;

use illustrator_sdk as sdk;
use scriptographer_runtime::{
    Call, Engine, Error, Runtime, Scope, V8, Value, handle, method, object,
};

use crate::suites::{Suites, call, check};
use keys::Keys;

type Handle = <V8 as Engine>::Handle;

/// The bridge's state, in the runtime's bridge slot, where the host functions find it.
pub struct Bridge {
    pub suites: Suites,
    pub plugin: sdk::SPPluginRef,
    /// The effects the scripts define, as Illustrator's live effects, shared by their runtimes.
    pub effects: Rc<RefCell<crate::effects::Registry>>,
    /// The script whose runtime this is, which defines its effects.
    pub script: u64,
    /// The host functions every project's host has.
    host: Option<Handle>,
    /// Paper.js, whose `Project` the documents' projects are.
    paper: Option<Handle>,
    /// The scope scripts run in, whose project stays the active one as the bridge makes others.
    scope: Option<Handle>,
    /// The open documents' projects.
    documents: Vec<Document>,
    /// The script effects the write-back gives art, which Illustrator draws right away by running
    /// the scripts: given once the run that wrote them is over.
    pub pending_effects: Vec<(sdk::AIArtHandle, Vec<serde_json::Value>)>,
    /// The size of the projects' views: the scope's first project's, as later ones may be gone.
    size: Option<Handle>,
    /// Illustrator's current style as the scope's `project.currentStyle` has it when a run
    /// starts: what the script changes of it goes back to Illustrator.
    current_style: serde_json::Map<String, serde_json::Value>,
    /// The scope's view and active layer as they were when a run started: what the script
    /// changes of them goes back to Illustrator's window and current layer.
    view: view::Synced,
    /// The document in front, which the run started in: the SDK reads and writes only the
    /// current document, so scripts that reach other documents make them current, and this one
    /// is current again once the run is over.
    front: sdk::AIDocumentHandle,
}

/// An open document's project, which stays as long as the document, so the items scripts keep stay
/// the same.
struct Document {
    document: sdk::AIDocumentHandle,
    project: Handle,
    keys: Keys,
    /// Illustrator's time stamp when the project last caught up with the document.
    timestamp: Option<usize>,
    /// Whether the run wrote changes to it, which Illustrator marks as modified only once the run
    /// is over.
    written: bool,
}

/// Gives `runtime` the bridge, and its scripts' effects Illustrator's live effects.
pub fn install(
    runtime: &mut Runtime<V8>,
    suites: Suites,
    plugin: sdk::SPPluginRef,
    effects: Rc<RefCell<crate::effects::Registry>>,
    script: u64,
) -> Result<(), Error> {
    let functions: [(&str, scriptographer_runtime::HostFunction<Handle>); 9] = [
        ("getChildren", get_children),
        ("getContent", get_content),
        ("getStory", get_story),
        ("getImage", get_image),
        ("embed", embed),
        ("getBounds", get_bounds),
        ("getAncestorKeys", get_ancestor_keys),
        ("getDefinition", get_definition),
        ("getDefinitionKeys", get_definition_keys),
    ];
    let functions = functions
        .into_iter()
        .map(|(name, function)| {
            runtime
                .engine()
                .function(name, function)
                .map(|function| (name, function))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let host = runtime.engine().with_call(|call| {
        let host = call.new_object()?;
        for (name, function) in functions {
            call.set(&host, name, &Value::Js(function))?;
        }
        Ok(host)
    })?;
    runtime.host().borrow_mut().set_bridge(Bridge {
        suites,
        plugin,
        effects,
        script,
        host: Some(host),
        paper: Some(runtime.paper().clone()),
        scope: None,
        documents: Vec::new(),
        pending_effects: Vec::new(),
        size: None,
        current_style: serde_json::Map::new(),
        view: view::Synced::default(),
        front: std::ptr::null_mut(),
    });
    let natives = crate::effects::natives(runtime.engine())?;
    runtime.add_natives("effects", natives)?;
    let natives = documents::natives(runtime.engine())?;
    runtime.add_natives("documents", natives)?;
    let natives = artboards::natives(runtime.engine())?;
    runtime.add_natives("artboards", natives)?;
    let natives = swatch::natives(runtime.engine())?;
    runtime.add_natives("swatches", natives)?;
    // Effect.add() and remove() define and forget them through the natives:
    let paper = runtime.paper().clone();
    runtime.engine().with_call(|call| {
        let effect = object(call, &paper, "Effect")?;
        scriptographer_runtime::call_bundle(call, "watchEffects", &[Value::Js(effect)])?;
        // `Project` gets Illustrator's documents, with their artboards and swatches:
        for setup in ["setupDocuments", "setupArtboards", "setupSwatches"] {
            scriptographer_runtime::call_bundle(call, setup, &[Value::Js(paper.clone())])?;
        }
        Ok(())
    })
}

/// Makes the current document's project the scope's, caught up with the document: a project made
/// for a document the first time, its loaded items invalidated when the document changed since,
/// so they read it again but stay the same items. A change of the layers makes a new project.
pub fn refresh(runtime: &mut Runtime<V8>, scope: &Scope<Handle>) -> Result<(), Error> {
    update(runtime, scope, true)
}

/// Makes the current document's project the active one, as [`refresh`] does, without reading
/// again what changed in a document the bridge already has a project of.
pub fn follow_document(runtime: &mut Runtime<V8>, scope: &Scope<Handle>) -> Result<(), Error> {
    update(runtime, scope, false)
}

fn update(runtime: &mut Runtime<V8>, scope: &Scope<Handle>, reload: bool) -> Result<(), Error> {
    let suites = with(runtime, |bridge| bridge.suites).ok_or_else(no_bridge)?;
    let document_suite = suites.document;
    let mut document = std::ptr::null_mut();
    if call!(document_suite.GetDocument(&mut document)) != 0 || document.is_null() {
        return Ok(());
    }
    with(runtime, |bridge| {
        bridge.front = document;
        bridge.scope = Some(scope.handle().clone());
        for document in &mut bridge.documents {
            document.written = false;
        }
    });
    // The projects' views are as large as the scope's first project's:
    if with(runtime, |bridge| bridge.size.is_none()).unwrap_or(false) {
        let size = runtime.engine().with_call(|call| {
            let current = object(call, scope.handle(), "project")?;
            let view = object(call, &current, "view")?;
            object(call, &view, "viewSize")
        })?;
        with(runtime, |bridge| bridge.size = Some(size));
    }
    let open = open_documents(&suites);
    forget_closed(runtime, &open)?;
    let now = timestamp(&suites);
    let known = with(runtime, |bridge| {
        bridge
            .documents
            .iter()
            .find(|d| d.document == document)
            .map(|d| (d.project.clone(), d.timestamp != now))
    })
    .flatten();
    // Unless it reads again what changed, what changed stays to be read:
    let is_current = reload || known.as_ref().is_none_or(|(_, changed)| !changed);
    let project = match known {
        Some((project, false)) => project,
        Some((project, true)) if !reload => project,
        Some((project, true)) if !layers_changed(runtime, &suites, &project)? => {
            invalidate(runtime, &suites, document, &project)?;
            project
        }
        // A new document, or one whose layers changed: a new project over it.
        stale => runtime.engine().with_call(|call| {
            if let Some((old, _)) = &stale {
                method(call, old, "remove", &[])?;
            }
            add_project(call, document)
        })?,
    };
    // Every other open document has its project too, in `paper.projects`, read as the
    // documents are now, while the user works in the one in front:
    let missing: Vec<_> = with(runtime, |bridge| {
        open.iter()
            .filter(|&&open| !bridge.documents.iter().any(|d| d.document == open))
            .copied()
            .collect()
    })
    .unwrap_or_default();
    runtime.engine().with_call(|call| {
        for other in missing {
            add_project(call, other)?;
        }
        Ok(())
    })?;
    bring_front(runtime);
    runtime
        .engine()
        .with_call(|call| method(call, &project, "activate", &[]).map(|_| ()))?;
    // New items take Illustrator's current style, and new text the Type tool's, black without a
    // stroke:
    let style = read::current_style(&suites).map_err(sdk_error("GetCurrentPathStyle"))?;
    let styles = serde_json::json!({
        "currentStyle": style,
        "currentTextStyle": { "fillColor": ["gray", 0], "strokeColor": null },
    });
    runtime.set_current_style(scope, &styles)?;
    let current_style = current_style(runtime, scope)?;
    with(runtime, |bridge| bridge.current_style = current_style);
    view::read(runtime, scope)?;
    if is_current {
        mark_current(runtime);
    }
    Ok(())
}

/// Makes a project over `document`, which reads its layers through its host.
fn add_project(
    call: &mut dyn Call<Handle>,
    document: sdk::AIDocumentHandle,
) -> Result<Handle, Error> {
    let (suites, host, paper, size, scope) = with_bridge(call, |bridge| {
        (
            bridge.suites,
            bridge.host.clone(),
            bridge.paper.clone(),
            bridge.size.clone(),
            bridge.scope.clone(),
        )
    })?;
    let (host, paper, size) = host
        .zip(paper)
        .zip(size)
        .map(|((host, paper), size)| (host, paper, size))
        .ok_or_else(no_bridge)?;
    // A new project becomes the active one, which the scope's stays:
    let active = match &scope {
        Some(scope) => call.get(scope, "project")?,
        None => Value::Undefined,
    };
    let constructor = object(call, &paper, "Project")?;
    let copy = method(call, &size, "clone", &[])?;
    let project = handle(call.construct(&constructor, &[copy])?, "Project")?;
    if let Value::Js(active) = active {
        method(call, &active, "activate", &[])?;
    }
    // The document's keys are there before its host gives the project its layers:
    with_bridge(call, |bridge| {
        bridge.documents.retain(|d| d.document != document);
        bridge.documents.push(Document {
            document,
            project: project.clone(),
            keys: Keys::new(suites),
            timestamp: None,
            written: false,
        });
    })?;
    // Its host knows its document, for the host functions:
    let object_class = scriptographer_runtime::global_class(call, "Object")?;
    let own = handle(
        method(call, &object_class, "create", &[Value::Js(host)])?,
        "host",
    )?;
    call.set(&own, "document", &Value::Number(document as usize as f64))?;
    call.set(&project, "host", &Value::Js(own))?;
    call.set(&project, "trackChanges", &Value::Bool(true))?;
    Ok(project)
}

/// The open documents, in Illustrator's order.
fn open_documents(suites: &Suites) -> Vec<sdk::AIDocumentHandle> {
    let list = suites.document_list;
    let mut count = 0;
    call!(list.Count(&mut count));
    (0..count)
        .filter_map(|n| {
            let mut document = std::ptr::null_mut();
            (call!(list.GetNthDocument(&mut document, n)) == 0).then_some(document)
        })
        .collect()
}

/// Makes `document` Illustrator's current one, without bringing its window to the front.
fn make_current(suites: &Suites, document: sdk::AIDocumentHandle) {
    let document_suite = suites.document;
    let mut current = std::ptr::null_mut();
    call!(document_suite.GetDocument(&mut current));
    if current != document {
        let list = suites.document_list;
        call!(list.Activate(document, 0));
    }
}

/// Makes the document in front current again, after scripts reached other documents.
fn bring_front(runtime: &Runtime<V8>) {
    with(runtime, |bridge| {
        if !bridge.front.is_null() {
            make_current(&bridge.suites, bridge.front);
        }
    });
}

/// Lets go of the projects of documents that were closed.
fn forget_closed(runtime: &mut Runtime<V8>, open: &[sdk::AIDocumentHandle]) -> Result<(), Error> {
    let closed: Vec<Handle> = with(runtime, |bridge| {
        let (closed, kept) = std::mem::take(&mut bridge.documents)
            .into_iter()
            .partition(|d| !open.contains(&d.document));
        bridge.documents = kept;
        closed.into_iter().map(|d: Document| d.project).collect()
    })
    .unwrap_or_default();
    runtime.engine().with_call(|call| {
        for project in &closed {
            method(call, project, "remove", &[])?;
        }
        Ok(())
    })
}

/// Whether the document's layers aren't the project's any more.
fn layers_changed(
    runtime: &mut Runtime<V8>,
    suites: &Suites,
    project: &Handle,
) -> Result<bool, Error> {
    let layers = read::layers(suites).map_err(sdk_error("reading the layers"))?;
    let document = document_of(runtime, project)?;
    let keys: Vec<f64> = with(runtime, |bridge| {
        let keys = &mut bridge
            .documents
            .iter_mut()
            .find(|d| d.document == document)?
            .keys;
        layers
            .iter()
            .map(|&art| keys.key(art).ok())
            .collect::<Option<Vec<_>>>()
    })
    .flatten()
    .ok_or_else(|| Error::Script("keying the layers failed".into()))?;
    runtime.engine().with_call(|call| {
        let loaded = object(call, project, "layers")?;
        let length = match call.get(&loaded, "length")? {
            Value::Number(length) => length as usize,
            _ => 0,
        };
        if length != keys.len() {
            return Ok(true);
        }
        for (index, key) in keys.iter().enumerate() {
            let layer = object(call, &loaded, &index.to_string())?;
            if !matches!(call.get(&layer, "_key")?, Value::Number(loaded) if loaded == *key) {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

/// Has the project read again the items it loaded of art that still exists.
fn invalidate(
    runtime: &mut Runtime<V8>,
    suites: &Suites,
    document: sdk::AIDocumentHandle,
    project: &Handle,
) -> Result<(), Error> {
    let columns = with(runtime, |bridge| {
        let keys = &mut bridge
            .documents
            .iter_mut()
            .find(|d| d.document == document)?
            .keys;
        let arts: Vec<sdk::AIArtHandle> = keys.arts();
        let mut columns = read::columns(suites, keys, &arts).ok()?;
        for (flags, kind) in columns.flags.iter_mut().zip(&columns.types) {
            *flags |= read::CONTENT_CHANGED;
            if read::is_container(*kind) {
                *flags |= read::CHILDREN_CHANGED;
            }
        }
        Some(columns)
    })
    .flatten()
    .ok_or_else(|| Error::Script("reading the changed art failed".into()))?;
    runtime.engine().with_call(|call| {
        let columns = columns_object(call, &columns)?;
        method(call, project, "invalidate", &[Value::Js(columns)]).map(|_| ())
    })
}

/// The document a project's host is for.
fn document_of(
    runtime: &mut Runtime<V8>,
    project: &Handle,
) -> Result<sdk::AIDocumentHandle, Error> {
    runtime.engine().with_call(|call| {
        let host = object(call, project, "host")?;
        match call.get(&host, "document")? {
            Value::Number(document) => Ok(document as usize as sdk::AIDocumentHandle),
            _ => Err(Error::Script("a project without its document".into())),
        }
    })
}

fn timestamp(suites: &Suites) -> Option<usize> {
    let art_suite = suites.art;
    art_suite.GetGlobalTimeStamp.map(|stamp| {
        // SAFETY: the suite's function, which takes nothing.
        unsafe { stamp() }
    })
}

/// Writes the changes of the documents' projects to the documents, and what the scope's project
/// changed of the current style and the view to Illustrator's.
pub fn write_back(runtime: &mut Runtime<V8>, scope: &Scope<Handle>) -> Result<(), Error> {
    // Each document's changes, written in it while it's current, as one step of its undo:
    let documents: Vec<_> = with(runtime, |bridge| {
        bridge
            .documents
            .iter()
            .map(|d| (d.document, d.project.clone()))
            .collect()
    })
    .unwrap_or_default();
    let mut changed = false;
    for (document, project) in documents {
        changed |= runtime
            .engine()
            .with_call(|call| write_project(call, document, &project))?;
    }
    bring_front(runtime);
    // A script that closed the document it ran in leaves the scope without a project:
    let has_project = runtime
        .engine()
        .with_call(|call| Ok(matches!(call.get(scope.handle(), "project")?, Value::Js(_))))?;
    if has_project {
        // What it changed of the current style goes to Illustrator's:
        let style = current_style(runtime, scope)?;
        let changes: serde_json::Map<_, _> = with(runtime, |bridge| {
            let changes = style
                .iter()
                .filter(|(key, value)| bridge.current_style.get(*key) != Some(value))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            bridge.current_style = style;
            changes
        })
        .unwrap_or_default();
        if !changes.is_empty() {
            with(runtime, |bridge| {
                write::write_current_style(&bridge.suites, &changes)
            })
            .transpose()?;
        }
        view::write(runtime, scope)?;
    }
    if changed {
        let host = runtime.host().borrow();
        if let Some(bridge) = host.bridge::<Bridge>() {
            // Drawn now: while a tool drags, Illustrator only draws the selection by itself.
            let app_context = bridge.suites.app_context;
            call!(app_context.SyncAndDraw());
        }
    }
    // What the project wrote is what it holds: it stays current.
    mark_current(runtime);
    Ok(())
}

/// Writes the changes of `document`'s project to it, while it's current. Whether there were any.
fn write_project(
    call: &mut dyn Call<Handle>,
    document: sdk::AIDocumentHandle,
    project: &Handle,
) -> Result<bool, Error> {
    let changes = handle(method(call, project, "takeChanges", &[])?, "takeChanges()")?;
    let length = call.get(&changes, "length")?;
    if call.to_number(&length)? > 0.0 {
        with_bridge(call, |bridge| {
            make_current(&bridge.suites, document);
            if let Some(written) = bridge.documents.iter_mut().find(|d| d.document == document) {
                written.written = true;
            }
        })?;
        write::write_changes(call, &changes)
    } else {
        Ok(false)
    }
}

/// The style properties of the scope's `project.currentStyle` that Illustrator's paths have, as
/// Paper.js JSON.
fn current_style(
    runtime: &mut Runtime<V8>,
    scope: &Scope<Handle>,
) -> Result<serde_json::Map<String, serde_json::Value>, Error> {
    runtime.engine().with_call(|call| {
        let project = object(call, scope.handle(), "project")?;
        let style = object(call, &project, "currentStyle")?;
        let props = call.new_object()?;
        for key in write::STYLE_KEYS {
            let value = call.get(&style, key)?;
            call.set(&props, key, &value)?;
        }
        match write::export_value(call, Value::Js(props))? {
            serde_json::Value::Object(props) => Ok(props),
            _ => Ok(serde_json::Map::new()),
        }
    })
}

/// The current document's project caught up with it.
fn mark_current(runtime: &mut Runtime<V8>) {
    let mut host = runtime.host().borrow_mut();
    if let Some(bridge) = host.bridge_mut::<Bridge>() {
        let document_suite = bridge.suites.document;
        let mut document = std::ptr::null_mut();
        call!(document_suite.GetDocument(&mut document));
        let now = timestamp(&bridge.suites);
        if let Some(current) = bridge.documents.iter_mut().find(|d| d.document == document) {
            current.timestamp = now;
        }
    }
}

fn no_bridge() -> Error {
    Error::Script("the document bridge isn't installed".into())
}

/// Runs `f` with the bridge, as the host functions are called.
pub(crate) fn with_bridge<R>(
    call: &mut dyn Call<Handle>,
    f: impl FnOnce(&mut Bridge) -> R,
) -> Result<R, Error> {
    let host = call.host()?;
    let mut host = host.borrow_mut();
    let bridge = host.bridge_mut::<Bridge>().ok_or_else(no_bridge)?;
    Ok(f(bridge))
}

/// The art the key in `args` names; `None` for `null`, the document.
fn art_arg(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
    function: &str,
) -> Result<Option<sdk::AIArtHandle>, Error> {
    match args.first() {
        Some(Value::Number(key)) => {
            let key = *key;
            let document = this_document(call, this)?;
            with_bridge(call, |bridge| {
                bridge.keys(document).and_then(|keys| keys.art(key))
            })?
            .map(Some)
            .ok_or_else(|| Error::Script(format!("{function}: no art {key}")))
        }
        _ => Ok(None),
    }
}

/// The document of the project whose host `this` is, made Illustrator's current one, as the SDK
/// reads only that.
fn this_document(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
) -> Result<sdk::AIDocumentHandle, Error> {
    match this {
        Value::Js(host) => match call.get(host, "document")? {
            Value::Number(document) => {
                let document = document as usize as sdk::AIDocumentHandle;
                with_bridge(call, |bridge| make_current(&bridge.suites, document))?;
                Ok(document)
            }
            _ => Err(Error::Script("a host without its document".into())),
        },
        _ => Err(Error::Script(
            "a host function called without its host".into(),
        )),
    }
}

impl Bridge {
    /// The keys of the current document's art, which scripts write back to.
    pub(crate) fn current_keys(&mut self) -> Option<&mut Keys> {
        let document_suite = self.suites.document;
        let mut document = std::ptr::null_mut();
        check(call!(document_suite.GetDocument(&mut document))).ok()?;
        self.keys(document)
    }

    /// The keys of `document`'s art.
    fn keys(&mut self, document: sdk::AIDocumentHandle) -> Option<&mut Keys> {
        self.documents
            .iter_mut()
            .find(|d| d.document == document)
            .map(|d| &mut d.keys)
    }
}

fn sdk_error(function: &str) -> impl Fn(sdk::ASErr) -> Error + '_ {
    move |error| Error::Script(format!("{function}: {}", crate::suites::error_name(error)))
}

/// `host.getChildren(key)`: the records of a container's children, as columns; the layers for
/// `null`.
fn get_children(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let parent = art_arg(call, this, args, "getChildren")?;
    let document = this_document(call, this)?;
    let columns = with_bridge(call, |bridge| {
        let arts = match parent {
            Some(art) => read::children(&bridge.suites, art)?,
            None => read::layers(&bridge.suites)?,
        };
        let suites = bridge.suites;
        let keys = bridge.keys(document).ok_or(sdk::kSPBadParameterError)?;
        read::columns(&suites, keys, &arts)
    })?
    .map_err(sdk_error("getChildren"))?;
    Ok(Value::Js(columns_object(call, &columns)?))
}

/// `columns` as the object Paper.js reads records from.
pub(super) fn columns_object(
    call: &mut dyn Call<Handle>,
    columns: &read::Columns,
) -> Result<Handle, Error> {
    let result = call.new_object()?;
    let keys = call.new_float64_array(&columns.keys)?;
    let types = call.new_uint8_array(&columns.types)?;
    let names: Vec<_> = read::TYPE_NAMES
        .iter()
        .map(|name| Value::String((*name).to_owned()))
        .collect();
    let type_names = call.new_array(&names)?;
    let flags = call.new_uint16_array(&columns.flags)?;
    let names = call.new_object()?;
    for (index, name) in &columns.names {
        call.set(&names, &index.to_string(), &Value::String(name.clone()))?;
    }
    for (key, value) in [
        ("keys", keys),
        ("types", types),
        ("typeNames", type_names),
        ("flags", flags),
        ("names", names),
    ] {
        call.set(&result, key, &Value::Js(value))?;
    }
    Ok(result)
}

/// `host.getContent(key)`: the item's content as Paper.js JSON, with its script effects.
fn get_content(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let art = art_arg(call, this, args, "getContent")?
        .ok_or_else(|| Error::Script("getContent: no key".into()))?;
    let json = with_bridge(call, |bridge| {
        let suites = &bridge.suites;
        let mut json = read::with_effects(suites, art)?;
        // A frame of linked text has its story apart, which `getStory()` gives once for them all,
        // and the keys of the frames it's linked with:
        if let Some(props) = json.get_mut(1).and_then(serde_json::Value::as_object_mut)
            && props.contains_key("runs")
            && let Some(frames) = text::linked_frames(suites, art)?
            && let Some(keys) = bridge.current_keys()
        {
            let linked = frames
                .into_iter()
                .map(|frame| keys.key(frame))
                .collect::<Result<Vec<_>, _>>()?;
            props.remove("runs");
            props.insert("linked".into(), serde_json::json!(linked));
        }
        Ok(json)
    })?
    .map_err(sdk_error("getContent"))?;
    Ok(Value::String(json.to_string()))
}

/// `host.embed(key)`: embeds the placed image `key` in the document, as Illustrator's Embed does,
/// for Paper.js's `Raster#embed()`. The embedded art keeps the key.
fn embed(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let art =
        art_arg(call, this, args, "embed")?.ok_or_else(|| Error::Script("embed: no key".into()))?;
    with_bridge(call, |bridge| placed::embed(&bridge.suites, art))?.map_err(sdk_error("embed"))?;
    Ok(Value::Undefined)
}

/// `host.getImage(key)`: the pixels of the raster art `key`, in a new canvas of its size, which
/// Paper.js's `Raster` asks for once a script reads or draws on them.
fn get_image(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let art = art_arg(call, this, args, "getImage")?
        .ok_or_else(|| Error::Script("getImage: no key".into()))?;
    let (width, height, rgba) = with_bridge(call, |bridge| raster::pixels(&bridge.suites, art))?
        .map_err(sdk_error("getImage"))?;
    let size = [
        Value::Number(f64::from(width)),
        Value::Number(f64::from(height)),
    ];
    let canvas_class = scriptographer_runtime::global_class(call, "OffscreenCanvas")?;
    let canvas = handle(call.construct(&canvas_class, &size)?, "OffscreenCanvas")?;
    let context = handle(
        method(call, &canvas, "getContext", &[Value::String("2d".into())])?,
        "getContext()",
    )?;
    let bytes = call.new_uint8_array(&rgba)?;
    let buffer = call.get(&bytes, "buffer")?;
    let clamped_class = scriptographer_runtime::global_class(call, "Uint8ClampedArray")?;
    let clamped = handle(
        call.construct(&clamped_class, &[buffer])?,
        "Uint8ClampedArray",
    )?;
    let data_class = scriptographer_runtime::global_class(call, "ImageData")?;
    let data = call.construct(
        &data_class,
        &[Value::Js(clamped), size[0].clone(), size[1].clone()],
    )?;
    method(
        call,
        &context,
        "putImageData",
        &[data, Value::Number(0.0), Value::Number(0.0)],
    )?;
    Ok(Value::Js(canvas))
}

/// `host.getStory(key)`: the story of the linked text frame `key`, once for all its frames.
fn get_story(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let art = art_arg(call, this, args, "getStory")?
        .ok_or_else(|| Error::Script("getStory: no key".into()))?;
    let json = with_bridge(call, |bridge| text::story(&bridge.suites, art))?
        .map_err(sdk_error("getStory"))?;
    Ok(Value::String(json.to_string()))
}

/// `host.getBounds(key)`: the item's boxes.
fn get_bounds(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let art = art_arg(call, this, args, "getBounds")?
        .ok_or_else(|| Error::Script("getBounds: no key".into()))?;
    let boxes = with_bridge(call, |bridge| read::bounds(&bridge.suites, art))?
        .map_err(sdk_error("getBounds"))?;
    Ok(Value::Js(call.new_float64_array(&boxes)?))
}

/// `host.getAncestorKeys(key)`: the keys from the layer down to the item's parent.
fn get_ancestor_keys(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    // `null` for a key the document has no art of, as the host interface allows:
    let document = this_document(call, this)?;
    let art = match args.first() {
        Some(Value::Number(key)) => {
            let key = *key;
            with_bridge(call, |bridge| {
                bridge.keys(document).and_then(|keys| keys.art(key))
            })?
        }
        _ => None,
    };
    let Some(art) = art else {
        return Ok(Value::Null);
    };
    let keys = with_bridge(call, |bridge| {
        let ancestors = read::ancestors(&bridge.suites, art)?;
        let keys = bridge.keys(document).ok_or(sdk::kSPBadParameterError)?;
        ancestors
            .into_iter()
            .map(|art| keys.key(art))
            .collect::<Result<Vec<_>, _>>()
    })?
    .map_err(sdk_error("getAncestorKeys"))?;
    let keys: Vec<_> = keys.into_iter().map(Value::Number).collect();
    Ok(Value::Js(call.new_array(&keys)?))
}

/// `host.getDefinition(key)`: the symbol, pattern or swatch `key` names, as Paper.js JSON.
fn get_definition(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    let Some(Value::String(key)) = args.first() else {
        return Err(Error::Script("getDefinition: no key".into()));
    };
    this_document(call, this)?;
    let json = with_bridge(call, |bridge| {
        if key.starts_with(pattern::PREFIX) {
            pattern::definition(&bridge.suites, key)
        } else if key.starts_with(swatch::PREFIX) {
            swatch::definition(&bridge.suites, key)
        } else {
            symbol::definition(&bridge.suites, key)
        }
    })?
    .map_err(sdk_error("getDefinition"))?;
    Ok(json.map_or(Value::Null, |json| Value::String(json.to_string())))
}

/// `host.getDefinitionKeys(class)`: the keys of the document's symbols, patterns or swatches.
fn get_definition_keys(
    call: &mut dyn Call<Handle>,
    this: &Value<Handle>,
    args: &[Value<Handle>],
) -> Result<Value<Handle>, Error> {
    this_document(call, this)?;
    let keys = match args.first() {
        Some(Value::String(class)) if class == "SymbolDefinition" => {
            with_bridge(call, |bridge| symbol::definition_keys(&bridge.suites))?
                .map_err(sdk_error("getDefinitionKeys"))?
        }
        Some(Value::String(class)) if class == "PatternDefinition" => {
            with_bridge(call, |bridge| pattern::definition_keys(&bridge.suites))?
                .map_err(sdk_error("getDefinitionKeys"))?
        }
        Some(Value::String(class)) if class == "SwatchDefinition" => {
            with_bridge(call, |bridge| swatch::definition_keys(&bridge.suites))?
                .map_err(sdk_error("getDefinitionKeys"))?
        }
        _ => Vec::new(),
    };
    let keys: Vec<_> = keys.into_iter().map(Value::String).collect();
    Ok(Value::Js(call.new_array(&keys)?))
}

/// Runs `f` with `runtime`'s bridge, if it has one.
pub fn with<R>(runtime: &Runtime<V8>, f: impl FnOnce(&mut Bridge) -> R) -> Option<R> {
    let mut host = runtime.host().borrow_mut();
    host.bridge_mut::<Bridge>().map(f)
}
