//! Runtime-neutral Android operations over ADB, addressed to one device
//! serial, plus parsers for the Android and Waydroid command output they
//! depend on.
//!
//! Every shell word is quoted for the device shell: `adb shell` joins its
//! arguments into one command string that the Android shell re-parses.

use crate::log;
use crate::perf::{surfaceflinger::device_shell_quote, valid_package_name};
use crate::process::{checked_output, command_exists, run};
use serde::{Deserialize, Serialize};
use std::{path::Path, process::Output};

/// An installed Android application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidApp {
    /// Label shown by the launcher; the package name when unknown.
    pub name: String,
    pub package: String,
    /// Launcher categories reported by Waydroid (`android.intent.category.*`).
    pub categories: Vec<String>,
}

/// Parses `waydroid app list`:
///
/// ```text
/// Name: Standoff 2
/// packageName: com.axlebolt.standoff2
/// categories:
///     android.intent.category.LAUNCHER
/// ```
pub fn parse_waydroid_app_list(text: &str) -> Vec<AndroidApp> {
    let mut apps: Vec<AndroidApp> = Vec::new();
    let mut name: Option<String> = None;
    let mut in_categories = false;
    for raw in text.lines() {
        let line = raw.trim_end();
        if let Some(value) = line.strip_prefix("Name:") {
            name = Some(value.trim().to_owned());
            in_categories = false;
        } else if let Some(value) = line.strip_prefix("packageName:") {
            let package = value.trim().to_owned();
            if valid_package_name(&package) {
                apps.push(AndroidApp {
                    name: name
                        .take()
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| package.clone()),
                    package,
                    categories: Vec::new(),
                });
            }
            in_categories = false;
        } else if line.trim() == "categories:" {
            in_categories = true;
        } else if in_categories && (raw.starts_with('\t') || raw.starts_with(' ')) {
            if let Some(app) = apps.last_mut() {
                let category = line.trim();
                if !category.is_empty() {
                    app.categories.push(category.to_owned());
                }
            }
        }
    }
    apps
}

/// Parses `pm list packages` (`package:<name>` per line).
pub fn parse_pm_packages(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("package:"))
        .map(str::trim)
        .filter(|p| valid_package_name(p))
        .map(str::to_owned)
        .collect()
}

/// Waydroid's `app`/`prop` subcommands report failure only through log
/// lines and still exit 0 (Waydroid 1.6.3 `actions/app_manager.py`). Returns
/// the failure text when the output contains one.
pub fn waydroid_output_error(output: &str) -> Option<String> {
    const MARKERS: [&str; 4] = [
        "WayDroid session is stopped",
        "Failed to access IPlatform service",
        "Failed to uninstall package",
        "Failed to",
    ];
    output
        .lines()
        .find(|line| MARKERS.iter().any(|m| line.contains(m)))
        .map(|line| line.trim().to_owned())
}

/// `wm size` / `wm density` state: the physical value and any override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct WmValue<T> {
    pub physical: Option<T>,
    pub over: Option<T>,
}

impl<T: Copy> WmValue<T> {
    pub fn effective(&self) -> Option<T> {
        self.over.or(self.physical)
    }
}

fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (w, h) = text.trim().split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// Parses `wm size` (`Physical size: 1920x1080`, `Override size: 1280x720`).
pub fn parse_wm_size(text: &str) -> WmValue<(u32, u32)> {
    let mut value = WmValue {
        physical: None,
        over: None,
    };
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("Physical size:") {
            value.physical = parse_size(v);
        } else if let Some(v) = line.trim().strip_prefix("Override size:") {
            value.over = parse_size(v);
        }
    }
    value
}

/// Parses `wm density` (`Physical density: 240`, `Override density: 320`).
pub fn parse_wm_density(text: &str) -> WmValue<u32> {
    let mut value = WmValue {
        physical: None,
        over: None,
    };
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("Physical density:") {
            value.physical = v.trim().parse().ok();
        } else if let Some(v) = line.trim().strip_prefix("Override density:") {
            value.over = v.trim().parse().ok();
        }
    }
    value
}

/// Distinct refresh rates of the display modes in `dumpsys display`
/// (`... {id=1, width=1920, height=1080, fps=165.00301, ...}`), ascending,
/// rounded to 0.01 Hz.
pub fn parse_display_refresh_rates(dumpsys_display: &str) -> Vec<f64> {
    let mut rates: Vec<f64> = Vec::new();
    for line in dumpsys_display.lines() {
        if !(line.contains("DisplayModeRecord")
            || line.contains("mSupportedModes")
            || line.contains("supportedModes"))
        {
            continue;
        }
        let mut rest = line;
        while let Some(index) = rest.find("fps=") {
            rest = &rest[index + 4..];
            let number: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(fps) = number.parse::<f64>() {
                let fps = (fps * 100.0).round() / 100.0;
                if fps > 0.0 && !rates.iter().any(|r| (r - fps).abs() < 0.05) {
                    rates.push(fps);
                }
            }
        }
    }
    rates.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    rates
}

/// The resolvable launcher activity from
/// `cmd package resolve-activity --brief -c android.intent.category.LAUNCHER <pkg>`
/// (last line `pkg/.Activity`).
pub fn parse_resolved_activity(text: &str, package: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .rfind(|line| line.starts_with(&format!("{package}/")))
        .map(str::to_owned)
}

fn output_text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn require_package(package: &str) -> Result<(), String> {
    if valid_package_name(package) {
        Ok(())
    } else {
        Err(format!("Invalid Android package name: {package:?}"))
    }
}

/// One Android device reachable through ADB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
}

impl Device {
    pub fn new(serial: impl Into<String>) -> Self {
        Self {
            serial: serial.into(),
        }
    }

    /// Runs `adb -s <serial> <args...>`.
    pub fn adb(&self, args: &[&str]) -> Result<Output, String> {
        if !command_exists("adb") {
            return Err("Android Debug Bridge is not installed (missing `adb` executable)".into());
        }
        let mut full = vec!["-s", self.serial.as_str()];
        full.extend_from_slice(args);
        checked_output(run("adb", &full), "adb")
    }

    /// Runs one command in the device shell; each word is quoted.
    pub fn shell(&self, words: &[&str]) -> Result<String, String> {
        let command = words
            .iter()
            .map(|w| device_shell_quote(w))
            .collect::<Vec<_>>()
            .join(" ");
        self.adb(&["shell", &command]).map(|o| output_text(&o))
    }

    pub fn getprop(&self, key: &str) -> Result<String, String> {
        Ok(self.shell(&["getprop", key])?.trim().to_owned())
    }

    pub fn packages(&self, third_party_only: bool) -> Result<Vec<String>, String> {
        let text = if third_party_only {
            self.shell(&["pm", "list", "packages", "-3"])?
        } else {
            self.shell(&["pm", "list", "packages"])?
        };
        Ok(parse_pm_packages(&text))
    }

    pub fn install_apk(&self, path: &Path) -> Result<String, String> {
        validate_apk_path(path)?;
        let path = path.to_string_lossy().into_owned();
        let text = output_text(&self.adb(&["install", "-r", &path])?);
        if text.contains("Success") {
            Ok(text.trim().to_owned())
        } else {
            Err(format!("APK install failed: {}", text.trim()))
        }
    }

    pub fn uninstall(&self, package: &str) -> Result<String, String> {
        require_package(package)?;
        let text = self.shell(&["pm", "uninstall", package])?;
        if text.contains("Success") {
            Ok(format!("Uninstalled {package}."))
        } else {
            Err(format!("Uninstall of {package} failed: {}", text.trim()))
        }
    }

    /// Starts the package's launcher activity.
    pub fn launch(&self, package: &str) -> Result<String, String> {
        require_package(package)?;
        let resolved = self.shell(&[
            "cmd",
            "package",
            "resolve-activity",
            "--brief",
            "-c",
            "android.intent.category.LAUNCHER",
            package,
        ])?;
        let activity = parse_resolved_activity(&resolved, package)
            .ok_or_else(|| format!("{package} has no launcher activity (is it installed?)"))?;
        let text = self.shell(&["am", "start", "-n", &activity])?;
        if text.contains("Error") {
            Err(format!("Could not start {activity}: {}", text.trim()))
        } else {
            Ok(format!("Started {activity}."))
        }
    }

    pub fn force_stop(&self, package: &str) -> Result<String, String> {
        require_package(package)?;
        self.shell(&["am", "force-stop", package])?;
        Ok(format!("Stopped {package}."))
    }

    /// Process id of a running package, `None` when it is not running.
    pub fn pid_of(&self, package: &str) -> Result<Option<u32>, String> {
        require_package(package)?;
        // pidof exits 1 when nothing matches; that is "not running", not an error.
        let command = format!("pidof {} || true", device_shell_quote(package));
        let text = output_text(&self.adb(&["shell", &command])?);
        Ok(text.split_whitespace().next().and_then(|p| p.parse().ok()))
    }

    pub fn wm_size(&self) -> Result<WmValue<(u32, u32)>, String> {
        Ok(parse_wm_size(&self.shell(&["wm", "size"])?))
    }

    pub fn wm_density(&self) -> Result<WmValue<u32>, String> {
        Ok(parse_wm_density(&self.shell(&["wm", "density"])?))
    }

    /// Sets (`Some`) or resets (`None`) the Android display size override.
    pub fn set_wm_size(&self, size: Option<(u32, u32)>) -> Result<(), String> {
        match size {
            Some((w, h)) => self.shell(&["wm", "size", &format!("{w}x{h}")])?,
            None => self.shell(&["wm", "size", "reset"])?,
        };
        Ok(())
    }

    /// Sets (`Some`) or resets (`None`) the Android density override.
    pub fn set_wm_density(&self, dpi: Option<u32>) -> Result<(), String> {
        match dpi {
            Some(d) => self.shell(&["wm", "density", &d.to_string()])?,
            None => self.shell(&["wm", "density", "reset"])?,
        };
        Ok(())
    }

    pub fn refresh_rates(&self) -> Result<Vec<f64>, String> {
        Ok(parse_display_refresh_rates(
            &self.shell(&["dumpsys", "display"])?,
        ))
    }

    pub fn settings_get(&self, namespace: &str, key: &str) -> Result<Option<String>, String> {
        let value = self
            .shell(&["settings", "get", namespace, key])?
            .trim()
            .to_owned();
        Ok((value != "null" && !value.is_empty()).then_some(value))
    }

    pub fn settings_put(
        &self,
        namespace: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        match value {
            Some(v) => self.shell(&["settings", "put", namespace, key, v])?,
            None => self.shell(&["settings", "delete", namespace, key])?,
        };
        Ok(())
    }
}

pub fn validate_apk_path(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!(
            "APK file does not exist or is not a regular file: {}",
            path.display()
        ));
    }
    if !path
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("apk"))
    {
        return Err(format!("Expected an .apk file: {}", path.display()));
    }
    Ok(())
}

/// State of one ADB serial in `adb devices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdbState {
    Device,
    Offline,
    Unauthorized,
    Absent,
}

pub fn adb_state_of(devices_text: &str, serial: &str) -> AdbState {
    for line in devices_text.lines().skip(1) {
        let mut fields = line.split_whitespace();
        if fields.next() == Some(serial) {
            return match fields.next() {
                Some("device") => AdbState::Device,
                Some("unauthorized") => AdbState::Unauthorized,
                _ => AdbState::Offline,
            };
        }
    }
    AdbState::Absent
}

/// Makes sure `serial` (`host:port`) is connected and ready, reconnecting
/// once when ADB lists it offline. Never touches other devices.
pub fn ensure_connected(serial: &str) -> Result<Device, String> {
    if !command_exists("adb") {
        return Err("Android Debug Bridge is not installed (missing `adb` executable)".into());
    }
    let devices = || -> Result<String, String> {
        Ok(output_text(&checked_output(
            run("adb", &["devices"]),
            "adb",
        )?))
    };
    match adb_state_of(&devices()?, serial) {
        AdbState::Device => return Ok(Device::new(serial)),
        AdbState::Unauthorized => {
            return Err(format!(
                "ADB device {serial} is unauthorized: accept the debugging prompt inside Android"
            ))
        }
        AdbState::Offline => {
            log::warn("adb", &format!("{serial} offline; reconnecting"));
            let _ = run("adb", &["disconnect", serial]);
        }
        AdbState::Absent => {}
    }
    let text = output_text(&checked_output(run("adb", &["connect", serial]), "adb")?);
    if !(text.contains("connected to") || text.contains("already connected")) {
        return Err(format!("adb connect {serial} failed: {}", text.trim()));
    }
    // adbd may need a moment before it reports `device`.
    for _ in 0..20 {
        match adb_state_of(&devices()?, serial) {
            AdbState::Device => {
                log::info("adb", &format!("connected to {serial}"));
                return Ok(Device::new(serial));
            }
            AdbState::Unauthorized => return Err(format!(
                "ADB device {serial} is unauthorized: accept the debugging prompt inside Android"
            )),
            _ => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    Err(format!(
        "ADB connected to {serial}, but the device did not become ready"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waydroid_app_list_parses_names_packages_and_categories() {
        let text = "Name: Standoff 2\npackageName: com.axlebolt.standoff2\ncategories:\n\tandroid.intent.category.LAUNCHER\nName: Settings\npackageName: com.android.settings\ncategories:\n\tandroid.intent.category.LAUNCHER\n\tandroid.intent.category.DEFAULT\n";
        let apps = parse_waydroid_app_list(text);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Standoff 2");
        assert_eq!(apps[0].package, "com.axlebolt.standoff2");
        assert_eq!(apps[0].categories, vec!["android.intent.category.LAUNCHER"]);
        assert_eq!(apps[1].categories.len(), 2);
    }

    #[test]
    fn waydroid_app_list_rejects_invalid_packages_and_keeps_unnamed_apps() {
        let text = "packageName: com.example.game\nName: bad\npackageName: rm -rf\n";
        let apps = parse_waydroid_app_list(text);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].name, "com.example.game");
    }

    #[test]
    fn waydroid_failures_hidden_behind_exit_zero_are_detected() {
        assert_eq!(
            waydroid_output_error("[12:00:01] WayDroid session is stopped\n").as_deref(),
            Some("[12:00:01] WayDroid session is stopped")
        );
        assert!(waydroid_output_error("Name: x\npackageName: a.b\n").is_none());
    }

    #[test]
    fn pm_packages_parse() {
        assert_eq!(
            parse_pm_packages("package:com.a.b\npackage:bad\n\npackage:org.x_y.z\n"),
            vec!["com.a.b", "org.x_y.z"]
        );
    }

    #[test]
    fn wm_size_and_density_parse_physical_and_override() {
        let size = parse_wm_size("Physical size: 1920x1080\nOverride size: 1280x720\n");
        assert_eq!(size.physical, Some((1920, 1080)));
        assert_eq!(size.effective(), Some((1280, 720)));
        let density = parse_wm_density("Physical density: 240\n");
        assert_eq!(density.over, None);
        assert_eq!(density.effective(), Some(240));
    }

    #[test]
    fn display_modes_yield_distinct_sorted_rates() {
        let text = "  mSupportedModes=[{id=1, width=1920, height=1080, fps=165.00301, alternativeRefreshRates=[]}, {id=2, width=1920, height=1080, fps=60.000004}]\n  DisplayModeRecord{mMode={id=1, width=1920, height=1080, fps=165.00301}}\n  mRefreshRate=999\n";
        assert_eq!(parse_display_refresh_rates(text), vec![60.0, 165.0]);
    }

    #[test]
    fn launcher_activity_is_the_last_matching_line() {
        let text = "priority=0 preferredOrder=0\ncom.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity\n";
        assert_eq!(
            parse_resolved_activity(text, "com.axlebolt.standoff2").as_deref(),
            Some("com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity")
        );
        assert!(parse_resolved_activity("No activity found\n", "com.a.b").is_none());
    }

    #[test]
    fn adb_state_matches_exact_serial_only() {
        let text =
            "List of devices attached\n192.168.240.112:5555\toffline\nemulator-5554\tdevice\n";
        assert_eq!(
            adb_state_of(text, "192.168.240.112:5555"),
            AdbState::Offline
        );
        assert_eq!(adb_state_of(text, "emulator-5554"), AdbState::Device);
        assert_eq!(adb_state_of(text, "192.168.240.11:5555"), AdbState::Absent);
    }

    #[test]
    fn apk_paths_are_validated() {
        assert!(validate_apk_path(Path::new("/nonexistent.apk")).is_err());
        assert!(validate_apk_path(Path::new("/etc/hostname")).is_err());
    }
}
