//! XDG base directories used by SUPRABBYS.

use std::{env, path::PathBuf};

fn xdg(variable: &str, home_fallback: &str) -> Result<PathBuf, String> {
    env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(home_fallback)))
        .ok_or_else(|| format!("Neither {variable} nor HOME is set"))
}

/// `$XDG_DATA_HOME`, or `~/.local/share`.
pub fn data_directory() -> Result<PathBuf, String> {
    xdg("XDG_DATA_HOME", ".local/share")
}

/// `$XDG_STATE_HOME`, or `~/.local/state`.
pub fn state_directory() -> Result<PathBuf, String> {
    xdg("XDG_STATE_HOME", ".local/state")
}
