//! The control channel, for tests and other tools that drive the plug-in without Illustrator in
//! front: when Illustrator starts with `SCRIPTOGRAPHER_CONTROL` set to a port, the plug-in takes
//! JSON lines on that port of 127.0.0.1, polled by a timer of its own, and answers each with a
//! line of `{"result": …}` or `{"error": …}`. Its requests run as the panels' events do, outside
//! Illustrator's messages, so what one changes is one undo step. Illustrator then can't come to
//! the front, so tests don't take over the screen.
//!
//! Methods: `{"method": "run", "source": …}` runs PaperScript in the console and gives what it
//! printed; `newDocument` makes an RGB document; `closeDocument` closes the current one without
//! saving it.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};

use illustrator_sdk as sdk;
use serde_json::{Value, json};

use crate::console::Console;
use crate::suites::{OptionalSuite, Suites, call, check, error_name};
use crate::unicode::UnicodeString;

pub struct Control {
    listener: TcpListener,
    connections: Vec<Connection>,
    timer: Retained<NSTimer>,
}

struct Connection {
    stream: TcpStream,
    /// What came in that doesn't end in a line break yet.
    pending: Vec<u8>,
}

impl Drop for Control {
    fn drop(&mut self) {
        self.timer.invalidate();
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
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        let block = RcBlock::new(move |_: NonNull<NSTimer>| poll());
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
        }))
    }

    /// Takes new connections, and answers the requests that came in.
    pub fn poll(&mut self, suites: &Suites, console: &mut Console) {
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
                    Ok(request) => handle(suites, console, &request),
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

fn handle(suites: &Suites, console: &mut Console, request: &Value) -> Result<Value, String> {
    match request.get("method").and_then(Value::as_str) {
        Some("run") => {
            let source = request
                .get("source")
                .and_then(Value::as_str)
                .ok_or("run: no source")?;
            Ok(Value::String(console.run_source(source).join("\n")))
        }
        Some("newDocument") => {
            let list = suites.document_list;
            // The Web preset's documents are RGB:
            let mut preset = UnicodeString::new(suites.unicode_string, "Web");
            let mut document = std::ptr::null_mut();
            let error = call!(list.New(
                preset.raw_mut(),
                std::ptr::null_mut(),
                sdk::_ActionDialogStatus_kDialogNone,
                &mut document
            ));
            check(error).map_err(|error| format!("newDocument: {}", error_name(error)))?;
            Ok(Value::Null)
        }
        Some("closeDocument") => {
            // Illustrator's own close, told not to save, which doesn't ask:
            let actions = OptionalSuite::<sdk::AIActionManagerSuite>::acquire(
                suites.basic,
                sdk::kAIActionManagerSuite,
                sdk::kAIActionManagerSuiteVersion,
            )
            .ok_or("closeDocument: no action manager")?;
            let manager = actions.suite;
            let mut parameters = std::ptr::null_mut();
            check(call!(manager.AINewActionParamValue(&mut parameters)))
                .map_err(|error| format!("closeDocument: {}", error_name(error)))?;
            call!(manager.AIActionSetBoolean(parameters, u32::from_be_bytes(*b"save"), 0));
            let closed = call!(manager.PlayActionEvent(
                sdk::kAICloseDocumentAction.as_ptr(),
                sdk::_ActionDialogStatus_kDialogOff,
                parameters
            ));
            call!(manager.AIDeleteActionParamValue(parameters));
            check(closed).map_err(|error| format!("closeDocument: {}", error_name(error)))?;
            Ok(Value::Null)
        }
        Some(other) => Err(format!("unknown method {other}")),
        None => Err("no method".into()),
    }
}
