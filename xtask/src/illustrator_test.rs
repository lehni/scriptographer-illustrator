//! `cargo xtask test-illustrator`: runs the tests in tests/illustrator in Illustrator with the
//! plug-in loaded, each in a new RGB document that it closes after, through the plug-in's control
//! channel (`SCRIPTOGRAPHER_CONTROL`), and ExtendScript through AppleScript (`do javascript`).
//! When Illustrator isn't running, it starts it hidden, with the channel, and leaves it running.
//!
//! A test is a file of blocks, each after a line naming its kind:
//! `//@paper` runs PaperScript in the plug-in's console (any `Error:` line fails the test),
//! `//@jsx` runs ExtendScript in Illustrator, and `//@expect` is the text the block before it
//! must give, trimmed.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::Path,
    process::Command,
    time::Duration,
};

use serde_json::{Value, json};

/// The control channel's port.
const PORT: u16 = 7980;
const ILLUSTRATOR: &str = "/Applications/Adobe Illustrator 2026/Adobe Illustrator.app";

/// Runs the tests, or those whose file names start with `only`.
pub fn run(root: &Path, only: Option<&str>) -> Result<(), String> {
    let dir = root.join("tests/illustrator");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map_err(|error| format!("reading {}: {error}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "js"))
        .filter(|path| {
            only.is_none_or(|only| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(only))
            })
        })
        .collect();
    files.sort();
    let mut control = Control::connect()?;
    let mut failed = Vec::new();
    for file in &files {
        let name = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let source = fs::read_to_string(file)
            .map_err(|error| format!("reading {}: {error}", file.display()))?;
        control.call(json!({ "method": "newDocument" }))?;
        let result = run_test(&mut control, &source);
        control.call(json!({ "method": "closeDocument" }))?;
        match result {
            Ok(()) => println!("ok   {name}"),
            Err(error) => {
                println!("FAIL {name}: {error}");
                failed.push(name);
            }
        }
    }
    if failed.is_empty() {
        println!("{} passed", files.len());
        Ok(())
    } else {
        Err(format!(
            "{} of {} failed: {}",
            failed.len(),
            files.len(),
            failed.join(", ")
        ))
    }
}

fn run_test(control: &mut Control, source: &str) -> Result<(), String> {
    let mut last = String::new();
    for (kind, block) in blocks(source) {
        match kind {
            "paper" => {
                last = match control.call(json!({ "method": "run", "source": block }))? {
                    Value::String(output) => output,
                    other => other.to_string(),
                };
                if let Some(error) = last.lines().find(|line| line.starts_with("Error:")) {
                    return Err(error.to_owned());
                }
            }
            "jsx" => last = jsx(&block)?,
            "expect" => {
                if last.trim() != block.trim() {
                    return Err(format!(
                        "expected {:?}, got {:?}",
                        block.trim(),
                        last.trim()
                    ));
                }
            }
            other => return Err(format!("unknown block //@{other}")),
        }
    }
    Ok(())
}

/// A connection to the plug-in's control channel.
struct Control {
    reader: BufReader<TcpStream>,
    stream: TcpStream,
}

impl Control {
    /// Connects to the channel, starting Illustrator hidden with it when it isn't running.
    fn connect() -> Result<Self, String> {
        let address = ("127.0.0.1", PORT);
        if let Ok(stream) = TcpStream::connect(address) {
            return Self::new(stream);
        }
        let running = Command::new("pgrep")
            .args(["-f", "MacOS/Adobe Illustrator$"])
            .output()
            .is_ok_and(|output| output.status.success());
        if running {
            return Err(format!(
                "Illustrator runs without the control channel: quit it, and this starts it with SCRIPTOGRAPHER_CONTROL={PORT}"
            ));
        }
        let env = format!("SCRIPTOGRAPHER_CONTROL={PORT}");
        // Hidden (-j) and in the background (-g), so it doesn't take over the screen:
        Command::new("open")
            .args(["-g", "-j", "--env", &env, "-a", ILLUSTRATOR])
            .status()
            .map_err(|error| format!("open: {error}"))?;
        for _ in 0..120 {
            std::thread::sleep(Duration::from_secs(1));
            if let Ok(stream) = TcpStream::connect(address) {
                return Self::new(stream);
            }
        }
        Err("Illustrator didn't open the control channel in two minutes".into())
    }

    fn new(stream: TcpStream) -> Result<Self, String> {
        let reader = BufReader::new(stream.try_clone().map_err(|error| error.to_string())?);
        Ok(Self { reader, stream })
    }

    /// Sends `request`, and returns its result.
    fn call(&mut self, request: Value) -> Result<Value, String> {
        writeln!(self.stream, "{request}").map_err(|error| format!("control: {error}"))?;
        let mut line = String::new();
        self.reader
            .read_line(&mut line)
            .map_err(|error| format!("control: {error}"))?;
        let answer: Value =
            serde_json::from_str(&line).map_err(|error| format!("control: {error}: {line:?}"))?;
        match answer.get("error") {
            Some(error) => Err(error
                .as_str()
                .map_or_else(|| error.to_string(), str::to_owned)),
            None => Ok(answer.get("result").cloned().unwrap_or(Value::Null)),
        }
    }
}

/// The blocks of a test, each with its kind.
fn blocks(source: &str) -> Vec<(&str, String)> {
    let mut blocks: Vec<(&str, String)> = Vec::new();
    for line in source.lines() {
        if let Some(kind) = line.strip_prefix("//@") {
            blocks.push((kind.trim(), String::new()));
        } else if let Some((_, block)) = blocks.last_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    blocks
}

/// Runs ExtendScript in Illustrator, and returns what it gives.
fn jsx(code: &str) -> Result<String, String> {
    let script = format!(
        "tell application id \"com.adobe.illustrator\" to do javascript {}",
        json_string(code)
    );
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map_err(|error| format!("osascript: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

/// `text` as a double-quoted string literal, which JavaScript and AppleScript both read: quotes,
/// backslashes and line breaks escaped.
fn json_string(text: &str) -> String {
    let mut quoted = String::from("\"");
    for char in text.chars() {
        match char {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => {}
            '\t' => quoted.push_str("\\t"),
            _ => quoted.push(char),
        }
    }
    quoted.push('"');
    quoted
}
