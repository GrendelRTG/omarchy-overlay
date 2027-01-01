//! Appends lines to %LOCALAPPDATA%\OmarchyShell\shell.log, the probes' record.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `%LOCALAPPDATA%\OmarchyShell`, the host's data folder (the overlay reaches the same one).
pub fn folder() -> Option<std::path::PathBuf> {
    Some(std::path::Path::new(&std::env::var_os("LOCALAPPDATA")?).join("OmarchyShell"))
}

pub fn log(line: &str) {
    let Some(folder) = folder() else { return };
    let _ = std::fs::create_dir_all(&folder);
    let seconds = now() % 86_400;
    let stamp = format!("{:02}:{:02}:{:02} UTC", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(folder.join("shell.log")) {
        let _ = writeln!(file, "{stamp} {line}");
    }
}
