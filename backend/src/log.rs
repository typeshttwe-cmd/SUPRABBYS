//! Append-only application log at `$XDG_STATE_HOME/suprabbys/suprabbys.log`.
//!
//! Every runtime action, Android command failure and input-session event is
//! written here so a failure can be diagnosed after the fact. Logging never
//! fails the caller: if the file cannot be written the line is dropped.

use crate::paths::state_directory;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// The log is rotated to `suprabbys.log.1` once it exceeds this size.
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

pub fn log_path() -> Result<PathBuf, String> {
    Ok(state_directory()?.join("suprabbys").join("suprabbys.log"))
}

/// One log line: `<unix seconds>.<millis> LEVEL [area] message`, with any
/// newline in the message escaped so one event is always one line.
pub fn format_line(unix_millis: u128, level: Level, area: &str, message: &str) -> String {
    let message = message.trim().replace('\r', "").replace('\n', " ⏎ ");
    format!(
        "{}.{:03} {} [{}] {}\n",
        unix_millis / 1000,
        unix_millis % 1000,
        level.tag(),
        area,
        message
    )
}

pub fn write(level: Level, area: &str, message: &str) {
    let Ok(path) = log_path() else { return };
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let line = format_line(millis, level, area, message);
    let _guard = LOCK.lock();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn info(area: &str, message: &str) {
    write(Level::Info, area, message);
}

pub fn warn(area: &str, message: &str) {
    write(Level::Warn, area, message);
}

pub fn error(area: &str, message: &str) {
    write(Level::Error, area, message);
}

/// Logs `result` (success at info, failure at error) and returns it unchanged.
pub fn logged<T>(area: &str, what: &str, result: Result<T, String>) -> Result<T, String> {
    match &result {
        Ok(_) => info(area, &format!("{what}: ok")),
        Err(e) => error(area, &format!("{what}: {e}")),
    }
    result
}

/// The last `lines` lines of the log (newest last).
pub fn tail(lines: usize) -> Result<String, String> {
    let path = log_path()?;
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_single_line_and_timestamped() {
        let line = format_line(
            1_700_000_000_123,
            Level::Error,
            "adb",
            "failed:\nno device\r\n",
        );
        assert_eq!(line, "1700000000.123 ERROR [adb] failed: ⏎ no device\n");
        assert_eq!(line.matches('\n').count(), 1);
    }
}
