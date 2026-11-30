//! `cargo xtask test-illustrator`: runs the tests in tests/illustrator in the running Illustrator,
//! with the plug-in loaded, through AppleScript (`do javascript`), each in a new RGB document that
//! it closes after.
//!
//! A test is a file of blocks, each after a line naming its kind:
//! `//@paper` runs PaperScript in the plug-in's console (any `Error:` line fails the test),
//! `//@jsx` runs ExtendScript in Illustrator, and `//@expect` is the text the block before it
//! must give, trimmed.

use std::{fs, path::Path, process::Command};

pub fn run(root: &Path) -> Result<(), String> {
    let dir = root.join("tests/illustrator");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .map_err(|error| format!("reading {}: {error}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "js"))
        .collect();
    files.sort();
    let mut failed = Vec::new();
    for file in &files {
        let name = file
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let source = fs::read_to_string(file)
            .map_err(|error| format!("reading {}: {error}", file.display()))?;
        jsx("app.documents.add(DocumentColorSpace.RGB); 'ok'")?;
        let result = run_test(&source);
        jsx("app.activeDocument.close(SaveOptions.DONOTSAVECHANGES); 'ok'")?;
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

fn run_test(source: &str) -> Result<(), String> {
    let mut last = String::new();
    for (kind, block) in blocks(source) {
        match kind {
            "paper" => {
                let call = format!(
                    "app.sendScriptMessage(\"Scriptographer\", \"run\", {})",
                    json_string(&block)
                );
                last = jsx(&call)?;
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
