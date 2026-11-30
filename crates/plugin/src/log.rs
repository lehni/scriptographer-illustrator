//! A log file for what the plug-in does, as Illustrator shows no output of plug-ins:
//! ~/Library/Logs/Scriptographer.log.

use std::{fs::OpenOptions, io::Write, path::PathBuf};

pub fn line(text: &str) {
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let path = PathBuf::from(home).join("Library/Logs/Scriptographer.log");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{text}");
    }
}
