//! The control channel, for tests and other tools that drive the plug-in without Illustrator in
//! front: when Illustrator starts with `SCRIPTOGRAPHER_CONTROL` set to a port, the plug-in takes
//! JSON lines on that port of 127.0.0.1, polled by an Illustrator timer, and answers each with a
//! line of `{"result": …}` or `{"error": …}`.
//!
//! Methods: `{"method": "run", "source": …}` runs PaperScript in the console and gives what it
//! printed; `newDocument` makes an RGB document; `closeDocument` closes the current one without
//! saving it.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};

use illustrator_sdk as sdk;
use serde_json::{Value, json};

use crate::console::Console;
use crate::suites::{Suites, call, check, error_name};
use crate::unicode::UnicodeString;

pub struct Control {
    /// The timer suite, which only the channel needs: released when it's dropped.
    basic: &'static sdk::SPBasicSuite,
    timer_version: u32,
    listener: TcpListener,
    connections: Vec<Connection>,
}

struct Connection {
    stream: TcpStream,
    /// What came in that doesn't end in a line break yet.
    pending: Vec<u8>,
}

/// How often the timer polls the channel, in Illustrator's ticks (60 a second).
const PERIOD: i32 = 6;

impl Control {
    /// Listens on the port `SCRIPTOGRAPHER_CONTROL` names, when it's set, polled by a timer.
    pub fn start(plugin: sdk::SPPluginRef, suites: &Suites) -> Result<Option<Self>, String> {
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
        let basic = suites.basic;
        // Illustrator 2026 may have an older version than the SDK's; `AddTimer` is the same in both:
        let mut acquired = None;
        for version in [sdk::kAITimerSuiteVersion, sdk::kAITimerSuiteVersion - 1] {
            let mut pointer = std::ptr::null();
            if call!(basic.AcquireSuite(sdk::kAITimerSuite.as_ptr(), version as i32, &mut pointer))
                == 0
                && !pointer.is_null()
            {
                acquired = Some((version, pointer));
                break;
            }
        }
        let (timer_version, pointer) = acquired.ok_or("the timer suite isn't there")?;
        let control = Self {
            basic,
            timer_version,
            listener,
            connections: Vec::new(),
        };
        // SAFETY: Illustrator's timer suite, which it keeps until `Drop` releases it.
        let timer: &sdk::AITimerSuite = unsafe { &*pointer.cast() };
        let mut handle = std::ptr::null_mut();
        check(call!(timer.AddTimer(
            plugin,
            c"Scriptographer Control".as_ptr(),
            PERIOD,
            &mut handle
        )))
        .map_err(|error| format!("the timer: {}", error_name(error)))?;
        Ok(Some(control))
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

impl Drop for Control {
    fn drop(&mut self) {
        let basic = self.basic;
        call!(basic.ReleaseSuite(sdk::kAITimerSuite.as_ptr(), self.timer_version as i32));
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
            let (document_suite, list) = (suites.document, suites.document_list);
            let mut document = std::ptr::null_mut();
            check(call!(document_suite.GetDocument(&mut document)))
                .map_err(|_| "closeDocument: no document")?;
            // Closed without asking to save it:
            call!(document_suite.SetDocumentModified(0));
            check(call!(list.Close(document)))
                .map_err(|error| format!("closeDocument: {}", error_name(error)))?;
            Ok(Value::Null)
        }
        Some(other) => Err(format!("unknown method {other}")),
        None => Err("no method".into()),
    }
}
