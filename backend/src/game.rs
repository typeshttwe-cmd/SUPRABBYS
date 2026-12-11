//! Per-game settings behind the gaming toolbar's four sections, stored as
//! JSON at `$XDG_CONFIG_HOME/suprabbys/games/<package>.json`.
//!
//! Every field maps to a real mechanism:
//! * display resolution / DPI: Android `wm size` / `wm density` (instant);
//! * aspect ratio / windowed size / fullscreen: the Android window's
//!   geometry through Hyprland;
//! * stretched: `persist.waydroid.width/height` fix Android's display size
//!   and Waydroid scales it to the window (takes effect after an Android
//!   restart);
//! * FPS limit: `persist.waydroid.refresh_rate` pins the refresh rate
//!   Waydroid's hwcomposer reports to Android (after an Android restart);
//! * low latency: Hyprland tearing (`allow_tearing` + window `immediate`).
//!
//! In-game graphics quality and the game's own FPS cap are chosen inside
//! the game; SUPRABBYS does not modify game files or settings.

use crate::input::{standoff2_template, KeyMap};
use crate::perf::valid_package_name;
use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};

pub const STANDOFF2_PACKAGE: &str = "com.axlebolt.standoff2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Competitive,
    Balanced,
    Quality,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplaySettings {
    /// Android render resolution (`wm size`); `None` = the window's size.
    pub resolution: Option<(u32, u32)>,
    /// Android density (`wm density`); `None` = Waydroid's default.
    pub dpi: Option<u32>,
    /// Window aspect ratio in windowed mode, e.g. (16, 9).
    pub aspect: (u32, u32),
    /// Requested windowed size in layout pixels; `None` = largest that fits.
    pub window_size: Option<(i32, i32)>,
    pub fullscreen: bool,
    /// Stretch a fixed Android resolution to the window (requires restart).
    pub stretched: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            resolution: None,
            dpi: None,
            aspect: (16, 9),
            window_size: None,
            fullscreen: true,
            stretched: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerformanceSettings {
    pub preset: Preset,
    /// Refresh rate reported to Android; `None` = the monitor's rate.
    pub refresh_cap_hz: Option<u32>,
    /// Hyprland tearing for the Android window.
    pub low_latency: bool,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            preset: Preset::Balanced,
            refresh_cap_hz: None,
            low_latency: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameConfig {
    pub package: String,
    #[serde(default)]
    pub display: DisplaySettings,
    #[serde(default)]
    pub performance: PerformanceSettings,
    #[serde(default)]
    pub keymap: KeyMap,
}

impl GameConfig {
    pub fn new(package: &str) -> Self {
        Self {
            package: package.into(),
            display: DisplaySettings::default(),
            performance: PerformanceSettings::default(),
            keymap: if package == STANDOFF2_PACKAGE {
                standoff2_template()
            } else {
                KeyMap::default()
            },
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_package_name(&self.package) {
            return Err(format!("Invalid package name: {:?}", self.package));
        }
        let d = &self.display;
        if let Some((w, h)) = d.resolution {
            if !(320..=7680).contains(&w) || !(240..=4320).contains(&h) {
                return Err("Resolution must be between 320x240 and 7680x4320".into());
            }
        }
        if let Some(dpi) = d.dpi {
            if !(72..=640).contains(&dpi) {
                return Err("DPI must be between 72 and 640".into());
            }
        }
        if d.aspect.0 == 0 || d.aspect.1 == 0 || d.aspect.0 > 64 || d.aspect.1 > 64 {
            return Err("Aspect ratio parts must be between 1 and 64".into());
        }
        if let Some((w, h)) = d.window_size {
            if w < 320 || h < 240 {
                return Err("Window size must be at least 320x240".into());
            }
        }
        if d.stretched && d.resolution.is_none() {
            return Err("Stretched output needs a fixed resolution".into());
        }
        if let Some(hz) = self.performance.refresh_cap_hz {
            if !(30..=1000).contains(&hz) {
                return Err("FPS limit must be between 30 and 1000".into());
            }
        }
        self.keymap.validate()
    }

    /// Applies a preset's display and performance values. `monitor_hz` is
    /// the host refresh rate; presets never exceed it.
    pub fn apply_preset(&mut self, preset: Preset, monitor: (u32, u32), monitor_hz: u32) {
        self.performance.preset = preset;
        let fit = |height: u32| -> (u32, u32) {
            // Keep the monitor's aspect ratio; even width.
            let width = (height as u64 * monitor.0 as u64 / monitor.1.max(1) as u64) as u32 & !1;
            (width, height)
        };
        match preset {
            Preset::Competitive => {
                // Fewest pixels per frame and lowest present latency.
                self.display.resolution = Some(fit(720.min(monitor.1)));
                self.display.dpi = Some(200);
                self.display.stretched = false;
                self.display.fullscreen = true;
                self.performance.refresh_cap_hz = None;
                self.performance.low_latency = true;
            }
            Preset::Balanced => {
                self.display.resolution = Some(fit(900.min(monitor.1)));
                self.display.dpi = Some(240);
                self.display.stretched = false;
                self.display.fullscreen = true;
                self.performance.refresh_cap_hz = None;
                self.performance.low_latency = false;
            }
            Preset::Quality => {
                self.display.resolution = None; // native window size
                self.display.dpi = Some(280);
                self.display.stretched = false;
                self.display.fullscreen = true;
                // Cap at 120 Hz on fast monitors for steadier frame pacing.
                self.performance.refresh_cap_hz = (monitor_hz > 120).then_some(120);
                self.performance.low_latency = false;
            }
            Preset::Custom => {}
        }
    }
}

pub fn games_directory() -> Result<PathBuf, String> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("Neither XDG_CONFIG_HOME nor HOME is set")?;
    Ok(root.join("suprabbys").join("games"))
}

fn config_path_in(dir: &std::path::Path, package: &str) -> Result<PathBuf, String> {
    if !valid_package_name(package) {
        return Err(format!("Invalid package name: {package:?}"));
    }
    Ok(dir.join(format!("{package}.json")))
}

/// The saved settings for `package`, or defaults when none are saved.
pub fn load_config(package: &str) -> Result<GameConfig, String> {
    load_config_in(&games_directory()?, package)
}

/// Validates and saves atomically (write then rename).
pub fn save_config(config: &GameConfig) -> Result<PathBuf, String> {
    save_config_in(&games_directory()?, config)
}

fn load_config_in(dir: &std::path::Path, package: &str) -> Result<GameConfig, String> {
    let path = config_path_in(dir, package)?;
    match fs::read_to_string(&path) {
        Ok(text) => {
            let config: GameConfig =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
            if config.package != package {
                return Err(format!("{} belongs to {}", path.display(), config.package));
            }
            config.validate()?;
            Ok(config)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(GameConfig::new(package)),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn save_config_in(dir: &std::path::Path, config: &GameConfig) -> Result<PathBuf, String> {
    config.validate()?;
    let path = config_path_in(dir, &config.package)?;
    let dir = path.parent().ok_or("Invalid games directory")?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    fs::write(&temp, text).map_err(|e| format!("{}: {e}", temp.display()))?;
    fs::rename(&temp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_validate_and_standoff2_gets_its_template() {
        let config = GameConfig::new(STANDOFF2_PACKAGE);
        config.validate().unwrap();
        assert!(!config.keymap.controls.is_empty());
        assert!(GameConfig::new("com.example.app")
            .keymap
            .controls
            .is_empty());
    }

    #[test]
    fn presets_change_only_real_settings_and_respect_monitor() {
        let mut c = GameConfig::new(STANDOFF2_PACKAGE);
        c.apply_preset(Preset::Competitive, (1920, 1080), 165);
        assert_eq!(c.display.resolution, Some((1280, 720)));
        assert!(c.performance.low_latency);
        c.validate().unwrap();
        c.apply_preset(Preset::Quality, (1920, 1080), 165);
        assert_eq!(c.display.resolution, None);
        assert_eq!(c.performance.refresh_cap_hz, Some(120));
        c.apply_preset(Preset::Quality, (1920, 1080), 60);
        assert_eq!(c.performance.refresh_cap_hz, None);
        c.apply_preset(Preset::Balanced, (2560, 1080), 144);
        assert_eq!(c.display.resolution, Some((2132, 900)));
        let before = c.clone();
        c.apply_preset(Preset::Custom, (1920, 1080), 165);
        assert_eq!(c.display, before.display);
        assert_eq!(c.performance.preset, Preset::Custom);
    }

    #[test]
    fn invalid_settings_are_rejected() {
        let mut c = GameConfig::new(STANDOFF2_PACKAGE);
        c.display.stretched = true;
        assert!(c.validate().unwrap_err().contains("fixed resolution"));
        let mut c = GameConfig::new(STANDOFF2_PACKAGE);
        c.display.dpi = Some(10);
        assert!(c.validate().is_err());
        let mut c = GameConfig::new(STANDOFF2_PACKAGE);
        c.performance.refresh_cap_hz = Some(5);
        assert!(c.validate().is_err());
        assert!(config_path_in(std::path::Path::new("/tmp"), "../../etc").is_err());
    }

    #[test]
    fn configs_round_trip_through_disk() {
        let dir = std::env::temp_dir().join(format!("suprabbys-games-{}", std::process::id()));
        let mut c = GameConfig::new(STANDOFF2_PACKAGE);
        c.display.dpi = Some(260);
        let path = save_config_in(&dir, &c).unwrap();
        assert!(path.starts_with(&dir));
        assert_eq!(load_config_in(&dir, STANDOFF2_PACKAGE).unwrap(), c);
        assert_eq!(
            load_config_in(&dir, "com.other.game").unwrap().package,
            "com.other.game"
        );
        fs::write(
            dir.join("com.other.game.json"),
            "{\"package\":\"com.third.game\"}",
        )
        .unwrap();
        assert!(load_config_in(&dir, "com.other.game")
            .unwrap_err()
            .contains("belongs to"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
