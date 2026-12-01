//! The control channel, for tests and other tools that drive the plug-in without Illustrator in
//! front: when Illustrator starts with `SCRIPTOGRAPHER_CONTROL` set to a port, the plug-in takes
//! JSON lines on that port of 127.0.0.1, polled by a timer of its own, and answers each with a
//! line of `{"result": …}` or `{"error": …}`. Its requests run as the panels' events do, outside
//! Illustrator's messages, so what one changes is one undo step. Illustrator then can't come to
//! the front, and hides again whenever a new document shows it, so tests don't take over the
//! screen.
//!
//! Methods: `{"method": "run", "source": …}` runs PaperScript in the console and gives what it
//! printed; `{"method": "tool", "event": …, "point": [x, y], "modifiers": […]}` gives the tool
//! script what the user does with its tool (`select`, `deselect`, `down`, `drag`, `move`, `up`),
//! at a point in Paper.js's coordinates with the keys held (`shift`, `control`, `alt`, `meta`),
//! and gives what it printed; `{"method": "runFile", "path": …}` runs a script file as the panel
//! does, and gives what it printed; `{"method": "dialog", "name": "about" | "folders"}` shows
//! one of the panel's dialogs; `overlay` gives where the overlay shows what the scripts' draw
//! handlers drew, as `[left, top, right, bottom]` in the view's points.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDidUnhideNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes,
    NSTimer,
};

use serde_json::{Value, json};

use scriptographer_runtime::{Modifiers, MouseEvent};

use crate::console::{Console, ToolEvent};

pub struct Control {
    listener: TcpListener,
    connections: Vec<Connection>,
    timer: Retained<NSTimer>,
    /// Hides Illustrator again whenever it shows.
    unhidden: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

struct Connection {
    stream: TcpStream,
    /// What came in that doesn't end in a line break yet.
    pending: Vec<u8>,
}

impl Drop for Control {
    fn drop(&mut self) {
        self.timer.invalidate();
        if let Some(unhidden) = &self.unhidden {
            // SAFETY: the observer the default center gave `start()`.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(unhidden.as_ref()) };
        }
    }
}

impl Control {
    /// Listens on the port `SCRIPTOGRAPHER_CONTROL` names, when it's set, with `poll` called on
    /// each tick of its timer.
    pub fn start(poll: fn()) -> Result<Option<Self>, String> {
        let Ok(port) = std::env::var("SCRIPTOGRAPHER_CONTROL") else {
            return Ok(None);
        };
        let port: u16 = port
            .parse()
            .map_err(|_| format!("SCRIPTOGRAPHER_CONTROL: not a port: {port}"))?;
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|error| format!("port {port}: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
        // Started hidden, as tests start it, it stays hidden and in the background:
        let app = NSApplication::sharedApplication(mtm);
        let is_hidden = app.isHidden();
        if is_hidden {
            app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        }
        let hide = RcBlock::new(move |_: NonNull<NSNotification>| {
            NSApplication::sharedApplication(mtm).hide(None);
        });
        // SAFETY: AppKit's notification name; the block only hides the application, on the main
        // thread that posts it.
        let unhidden = is_hidden.then(|| unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidUnhideNotification),
                None,
                None,
                &hide,
            )
        });
        let block =
            RcBlock::new(move |_: NonNull<NSTimer>| crate::guarded("the control channel", poll));
        // SAFETY: the block only calls `poll`; the timer stays with this struct, which stops it.
        let timer =
            unsafe { NSTimer::timerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
        // In the common modes, so requests are answered during Illustrator's own loops too.
        // SAFETY: a timer and Foundation's constant mode, on the main thread's run loop.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        Ok(Some(Self {
            listener,
            connections: Vec::new(),
            timer,
            unhidden,
        }))
    }

    /// Takes new connections, and answers the requests that came in.
    pub fn poll(&mut self, console: &mut Console) {
        while let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                self.connections.push(Connection {
                    stream,
                    pending: Vec::new(),
                });
            }
        }
        self.connections.retain_mut(|connection| {
            let mut buffer = [0; 65536];
            loop {
                match connection.stream.read(&mut buffer) {
                    Ok(0) => return false,
                    Ok(read) => connection.pending.extend_from_slice(&buffer[..read]),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => return false,
                }
            }
            while let Some(end) = connection.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = connection.pending.drain(..=end).collect();
                let answer = match serde_json::from_slice::<Value>(&line) {
                    Ok(request) => handle(console, &request),
                    Err(error) => Err(format!("not JSON: {error}")),
                };
                let answer = match answer {
                    Ok(result) => json!({ "result": result }),
                    Err(error) => json!({ "error": error }),
                };
                // The answer is small, and the client waits for it:
                if connection.stream.set_nonblocking(false).is_err()
                    || writeln!(connection.stream, "{answer}").is_err()
                    || connection.stream.set_nonblocking(true).is_err()
                {
                    return false;
                }
            }
            true
        });
    }
}

fn handle(console: &mut Console, request: &Value) -> Result<Value, String> {
    match request.get("method").and_then(Value::as_str) {
        Some("run") => {
            let source = request
                .get("source")
                .and_then(Value::as_str)
                .ok_or("run: no source")?;
            Ok(Value::String(console.run_source(source).join("\n")))
        }
        Some("tool") => {
            let event = tool_event(request)?;
            let start = console.line_count();
            // Outside Illustrator's messages, as the canvas's keys are:
            let _context = console.context();
            console.tool_event(event);
            Ok(Value::String(console.output_since(start).join("\n")))
        }
        Some("runFile") => {
            let path = request["path"].as_str().ok_or("runFile: no path")?;
            let start = console.line_count();
            console.run_file(std::path::Path::new(path));
            Ok(Value::String(console.output_since(start).join("\n")))
        }
        Some("dialog") => {
            match request["name"].as_str() {
                Some("about") => crate::dialogs::show_about(),
                Some("folders") => crate::dialogs::show_folders(),
                other => return Err(format!("dialog: unknown name {other:?}")),
            }
            Ok(Value::Null)
        }
        Some("overlay") => {
            // The current document is only known in Illustrator's context:
            let _context = console.context();
            Ok(json!(console.overlay_rects()))
        }
        Some(other) => Err(format!("unknown method {other}")),
        None => Err("no method".into()),
    }
}

/// The tool event a `tool` request describes.
fn tool_event(request: &Value) -> Result<ToolEvent, String> {
    let point = || -> Result<(f64, f64), String> {
        let at = |index: usize| request["point"][index].as_f64();
        at(0)
            .zip(at(1))
            .ok_or_else(|| "tool: no point [x, y]".to_owned())
    };
    let held = |name: &str| {
        request["modifiers"]
            .as_array()
            .is_some_and(|names| names.iter().any(|held| held == name))
    };
    let modifiers = Modifiers {
        shift: held("shift"),
        control: held("control"),
        alt: held("alt"),
        meta: held("meta"),
    };
    // Illustrator's drags and moves both reach the script as moves:
    let mouse = |kind| Ok(ToolEvent::Mouse(kind, point()?, modifiers));
    match request["event"].as_str() {
        Some("select") => Ok(ToolEvent::Activate(true)),
        Some("deselect") => Ok(ToolEvent::Activate(false)),
        Some("down") => mouse(MouseEvent::Down),
        Some("drag" | "move") => mouse(MouseEvent::Move),
        Some("up") => mouse(MouseEvent::Up),
        other => Err(format!("tool: unknown event {other:?}")),
    }
}
