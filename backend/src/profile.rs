//! Per-game profiles: validation and `key=value` persistence under
//! `$XDG_CONFIG_HOME/suprabbys/profiles/`.

use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    pub resolution: String,
    pub dpi: u32,
    pub fullscreen: bool,
    pub stretched: bool,
    pub fps_cap: Option<u32>,
    pub mouse_sensitivity: f64,
}

impl Default for GameProfile {
    fn default() -> Self {
        Self {
            resolution: "1920x1080".into(),
            dpi: 240,
            fullscreen: true,
            stretched: false,
            fps_cap: None,
            mouse_sensitivity: 1.0,
        }
    }
}

pub fn profile_directory() -> Result<PathBuf, String> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or_else(|| "Neither XDG_CONFIG_HOME nor HOME is set".to_owned())?;
    Ok(root.join("suprabbys").join("profiles"))
}

fn profile_path_in(directory: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Profile name may contain only ASCII letters, numbers, '-' and '_'".into());
    }
    Ok(directory.join(format!("{name}.profile")))
}

impl GameProfile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut profile = Self::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| format!("Invalid profile line {}: expected key=value", index + 1))?;
            let value = value.trim();
            match key.trim() {
                "resolution" => profile.resolution = value.to_owned(),
                "dpi" => {
                    profile.dpi = value
                        .parse()
                        .map_err(|_| "dpi must be an integer".to_owned())?
                }
                "fullscreen" => {
                    profile.fullscreen = value
                        .parse()
                        .map_err(|_| "fullscreen must be true or false".to_owned())?
                }
                "stretched" => {
                    profile.stretched = value
                        .parse()
                        .map_err(|_| "stretched must be true or false".to_owned())?
                }
                "fps_cap" if value.eq_ignore_ascii_case("none") => profile.fps_cap = None,
                "fps_cap" => {
                    profile.fps_cap = Some(
                        value
                            .parse()
                            .map_err(|_| "fps_cap must be a positive integer or none".to_owned())?,
                    )
                }
                "mouse_sensitivity" => {
                    profile.mouse_sensitivity = value
                        .parse()
                        .map_err(|_| "mouse_sensitivity must be numeric".to_owned())?
                }
                other => return Err(format!("Unknown profile setting: {other}")),
            }
        }
        profile.validate()?;
        Ok(profile)
    }

    pub fn validate(&self) -> Result<(), String> {
        let Some((width, height)) = self.resolution.split_once('x') else {
            return Err("resolution must be WIDTHxHEIGHT".into());
        };
        let width: u32 = width
            .parse()
            .map_err(|_| "resolution width must be numeric".to_owned())?;
        let height: u32 = height
            .parse()
            .map_err(|_| "resolution height must be numeric".to_owned())?;
        if !(320..=7680).contains(&width) || !(240..=4320).contains(&height) {
            return Err("resolution is outside supported limits (320x240 to 7680x4320)".into());
        }
        if !(72..=640).contains(&self.dpi) {
            return Err("dpi must be between 72 and 640".into());
        }
        if let Some(fps) = self.fps_cap {
            if !(30..=360).contains(&fps) {
                return Err("fps_cap must be between 30 and 360".into());
            }
        }
        if !(0.01..=10.0).contains(&self.mouse_sensitivity) {
            return Err("mouse_sensitivity must be between 0.01 and 10".into());
        }
        Ok(())
    }

    pub fn serialize(&self) -> String {
        format!("# SUPRABBYS game profile v1\nresolution={}\ndpi={}\nfullscreen={}\nstretched={}\nfps_cap={}\nmouse_sensitivity={}\n", self.resolution, self.dpi, self.fullscreen, self.stretched, self.fps_cap.map(|fps| fps.to_string()).unwrap_or_else(|| "none".into()), self.mouse_sensitivity)
    }
}

pub fn save_profile(name: &str, profile: &GameProfile) -> Result<PathBuf, String> {
    save_profile_in(&profile_directory()?, name, profile)
}

fn save_profile_in(directory: &Path, name: &str, profile: &GameProfile) -> Result<PathBuf, String> {
    profile.validate()?;
    let path = profile_path_in(directory, name)?;
    let directory = path
        .parent()
        .ok_or_else(|| "Invalid profile path".to_owned())?;
    fs::create_dir_all(directory)
        .map_err(|error| format!("Could not create profile directory: {error}"))?;
    fs::write(&path, profile.serialize())
        .map_err(|error| format!("Could not save profile: {error}"))?;
    Ok(path)
}

pub fn load_profile(name: &str) -> Result<GameProfile, String> {
    load_profile_in(&profile_directory()?, name)
}

fn load_profile_in(directory: &Path, name: &str) -> Result<GameProfile, String> {
    let path = profile_path_in(directory, name)?;
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("Could not read profile '{}': {error}", path.display()))?;
    GameProfile::parse(&text)
}

pub fn list_profiles() -> Result<Vec<String>, String> {
    list_profiles_in(&profile_directory()?)
}

fn list_profiles_in(directory: &Path) -> Result<Vec<String>, String> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let entries =
        fs::read_dir(directory).map_err(|error| format!("Could not list profiles: {error}"))?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|extension| extension.to_string_lossy() == "profile")
        {
            if let Some(name) = path.file_stem().and_then(|name| name.to_str()) {
                names.push(name.to_owned());
            }
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn profiles_round_trip_and_validate_ranges() {
        let profile = GameProfile::parse("resolution=1280x960\ndpi=260\nfullscreen=true\nstretched=true\nfps_cap=144\nmouse_sensitivity=0.85\n").unwrap();
        assert_eq!(GameProfile::parse(&profile.serialize()).unwrap(), profile);
        assert!(GameProfile::parse("resolution=120x120\n").is_err());
        assert!(profile_path_in(Path::new("/tmp"), "../escape").is_err());
    }

    #[test]
    fn profile_management_saves_loads_and_lists_profiles() {
        let root = env::temp_dir().join(format!(
            "suprabbys-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let profile = GameProfile {
            dpi: 320,
            ..GameProfile::default()
        };
        save_profile_in(&root, "standoff2", &profile).unwrap();
        assert_eq!(load_profile_in(&root, "standoff2").unwrap(), profile);
        let names = list_profiles_in(&root).unwrap();
        assert_eq!(names, vec![String::from("standoff2")]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn profile_rejects_unknown_or_malformed_values() {
        assert!(GameProfile::parse("untrusted_key=true\n").is_err());
        assert!(GameProfile::parse("dpi=abc\n").is_err());
        assert!(GameProfile::parse("fps_cap=999\n").is_err());
    }
}
