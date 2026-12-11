//! Applies a game's DISPLAY and PERFORMANCE settings to the running Android
//! instance and its window, reporting each step's real outcome.

use crate::game::{DisplaySettings, PerformanceSettings};
use crate::log;
use crate::runtime::Runtime;
use crate::window::{self, Layout};
use serde::Serialize;

pub const PROP_WIDTH: &str = "persist.waydroid.width";
pub const PROP_HEIGHT: &str = "persist.waydroid.height";
pub const PROP_REFRESH: &str = "persist.waydroid.refresh_rate";

/// Margin around the windowed game area, layout pixels.
pub const WINDOW_MARGIN: i32 = 24;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    /// Stored, takes effect after the Android session restarts.
    NeedsRestart,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub step: String,
    pub outcome: Outcome,
    pub detail: String,
}

fn step(name: &str, outcome: Outcome, detail: impl Into<String>) -> Step {
    let step = Step {
        step: name.into(),
        outcome,
        detail: detail.into(),
    };
    let line = format!("{}: {:?} {}", step.step, step.outcome, step.detail);
    if step.outcome == Outcome::Failed {
        log::error("apply", &line);
    } else {
        log::info("apply", &line);
    }
    step
}

fn from_result(name: &str, result: Result<String, String>) -> Step {
    match result {
        Ok(detail) => step(name, Outcome::Applied, detail),
        Err(e) => step(name, Outcome::Failed, e),
    }
}

/// Sets a restart-time property only when it differs from the current
/// value, reporting NeedsRestart for a real change.
fn set_restart_prop(runtime: &dyn Runtime, name: &str, key: &str, value: &str) -> Step {
    match runtime.get_runtime_property(key) {
        Ok(current) if current.trim() == value => step(
            name,
            Outcome::Skipped,
            format!(
                "{key} already {}",
                if value.is_empty() { "unset" } else { value }
            ),
        ),
        Ok(_) | Err(_) => match runtime.set_runtime_property(key, value) {
            Ok(()) => step(
                name,
                Outcome::NeedsRestart,
                format!(
                    "{key} = {} (restart Android to apply)",
                    if value.is_empty() { "unset" } else { value }
                ),
            ),
            Err(e) => step(name, Outcome::Failed, e),
        },
    }
}

/// Android-side display settings: resolution, density, stretch.
pub fn apply_android_display(runtime: &dyn Runtime, display: &DisplaySettings) -> Vec<Step> {
    let mut steps = Vec::new();
    let device = match runtime.device() {
        Ok(d) => d,
        Err(e) => return vec![step("Android display", Outcome::Failed, e)],
    };
    // Stretched: Android's display itself has the fixed size and Waydroid
    // scales it to the window, so no `wm size` override on top.
    let wm_size = if display.stretched {
        None
    } else {
        display.resolution
    };
    steps.push(from_result(
        "Resolution",
        device.set_wm_size(wm_size).map(|_| match wm_size {
            Some((w, h)) => format!("Android renders at {w}x{h}"),
            None => "Android renders at the window size".into(),
        }),
    ));
    steps.push(from_result(
        "DPI",
        device
            .set_wm_density(display.dpi)
            .map(|_| match display.dpi {
                Some(d) => format!("density {d}"),
                None => "default density".into(),
            }),
    ));
    let (w, h) = match (display.stretched, display.resolution) {
        (true, Some((w, h))) => (w.to_string(), h.to_string()),
        _ => (String::new(), String::new()),
    };
    steps.push(set_restart_prop(runtime, "Stretch width", PROP_WIDTH, &w));
    steps.push(set_restart_prop(runtime, "Stretch height", PROP_HEIGHT, &h));
    steps
}

/// Arranges the Android window: fullscreen, or floating at the requested
/// aspect ratio with room for the toolbar on its right.
pub fn arrange_android_window(
    display: &DisplaySettings,
    toolbar_width: i32,
) -> Result<(String, Option<Layout>), String> {
    let client = window::android_window()?.ok_or("The Android window is not open")?;
    let monitor = window::monitor_of(&client)?;
    if display.fullscreen {
        window::set_fullscreen(&client.address, true)?;
        return Ok((client.address, None));
    }
    window::set_fullscreen(&client.address, false)?;
    let (mw, mh) = monitor.logical_size();
    let layout = window::windowed_layout(
        (monitor.x, monitor.y, mw, mh),
        display.aspect,
        display.window_size,
        toolbar_width,
        WINDOW_MARGIN,
    )?;
    window::place(&client.address, layout.game)?;
    Ok((client.address, Some(layout)))
}

/// FPS limit (refresh rate reported to Android) and low-latency tearing.
/// `tearing_before` keeps the user's `allow_tearing` value from before the
/// first change so turning low latency off restores it.
pub fn apply_performance(
    runtime: &dyn Runtime,
    performance: &PerformanceSettings,
    tearing_before: &mut Option<bool>,
) -> Vec<Step> {
    let mut steps = Vec::new();
    let refresh = performance
        .refresh_cap_hz
        .map(|hz| hz.to_string())
        .unwrap_or_default();
    steps.push(set_restart_prop(
        runtime,
        "FPS limit",
        PROP_REFRESH,
        &refresh,
    ));
    steps.push(apply_low_latency(performance.low_latency, tearing_before));
    steps
}

pub fn apply_low_latency(on: bool, tearing_before: &mut Option<bool>) -> Step {
    if !window::available() {
        return step(
            "Low latency",
            if on {
                Outcome::Failed
            } else {
                Outcome::Skipped
            },
            "Needs Hyprland",
        );
    }
    let client = match window::android_window() {
        Ok(Some(c)) => c,
        Ok(None) if !on => {
            // Window gone: still restore the user's tearing setting.
            if let Some(previous) = tearing_before.take() {
                let _ = window::set_tearing_allowed(previous);
            }
            return step("Low latency", Outcome::Skipped, "Android window not open");
        }
        Ok(None) => {
            return step(
                "Low latency",
                Outcome::Failed,
                "The Android window is not open",
            )
        }
        Err(e) => return step("Low latency", Outcome::Failed, e),
    };
    let result = (|| -> Result<String, String> {
        if on {
            if tearing_before.is_none() {
                *tearing_before = Some(window::tearing_allowed()?);
            }
            window::set_tearing_allowed(true)?;
            window::set_immediate(&client.address, true)?;
            if !window::get_immediate(&client.address)? {
                return Err("Hyprland did not mark the window for immediate presentation".into());
            }
            Ok("Tearing allowed; Android window presents immediately (may tear)".into())
        } else {
            window::set_immediate(&client.address, false)?;
            if let Some(previous) = tearing_before.take() {
                window::set_tearing_allowed(previous)?;
            }
            Ok("Synchronised presentation (no tearing)".into())
        }
    })();
    from_result("Low latency", result)
}

/// Monitor used for presets: the focused one, as (width, height, refresh Hz)
/// in physical pixels. Falls back to 1920x1080@60 without Hyprland.
pub fn preset_monitor() -> (u32, u32, u32) {
    window::monitors()
        .ok()
        .and_then(|list| {
            let pick = list.iter().find(|m| m.focused).or(list.first())?.clone();
            let (w, h) = if pick.transform % 2 == 1 {
                (pick.height, pick.width)
            } else {
                (pick.width, pick.height)
            };
            Some((
                w.max(1) as u32,
                h.max(1) as u32,
                pick.refresh_rate.round().max(1.0) as u32,
            ))
        })
        .unwrap_or((1920, 1080, 60))
}

/// Picks the SurfaceFlinger layer that shows `package`'s game frames: its
/// SurfaceView (Unity and most engines render there), else its app window.
pub fn pick_game_layer(layers: &[String], package: &str) -> Option<String> {
    let ours: Vec<&String> = layers
        .iter()
        .filter(|l| l.contains(package) && !l.starts_with("Background for"))
        .collect();
    ours.iter()
        .find(|l| l.starts_with("SurfaceView") && !l.contains("Background"))
        .or_else(|| ours.iter().find(|l| !l.contains("Splash")))
        .map(|l| (*l).clone())
}

/// Live frame statistics of a running game, from SurfaceFlinger.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameReport {
    pub layer: String,
    pub stats: crate::perf::FrameTimeStats,
    pub refresh_hz: Option<f64>,
    pub verified: bool,
    pub note: String,
}

pub fn frame_report(
    package: &str,
    seconds: f64,
    target_fps: Option<f64>,
) -> Result<FrameReport, String> {
    use crate::perf::{surfaceflinger, FrameSource, FrameTimeStats};
    let seconds = seconds.clamp(0.5, 10.0);
    let layers = surfaceflinger::list_layers()?;
    let layer = pick_game_layer(&layers, package).ok_or_else(|| {
        format!("No SurfaceFlinger layer for {package}: is the game in the foreground?")
    })?;
    let mut source = surfaceflinger::SurfaceFlingerSource::new(layer.clone());
    let capture = source.capture(std::time::Duration::from_secs_f64(seconds))?;
    let intervals = capture.intervals_ms()?;
    let stats = FrameTimeStats::from_intervals_ms(&intervals, target_fps)?;
    Ok(FrameReport {
        layer,
        stats,
        refresh_hz: capture
            .refresh_period_ns
            .filter(|p| *p > 0)
            .map(|p| 1e9 / p as f64),
        verified: capture.verification.is_verified(),
        note: capture.verification.note().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::android::{AndroidApp, Device};
    use std::{collections::BTreeMap, path::Path, sync::Mutex};

    /// A runtime with an in-memory property store and no Android device.
    struct PropRuntime {
        props: Mutex<BTreeMap<String, String>>,
    }

    impl Runtime for PropRuntime {
        fn id(&self) -> &'static str {
            "test"
        }
        fn display_name(&self) -> &'static str {
            "Test"
        }
        fn health(&self) -> crate::runtime::RuntimeHealth {
            unimplemented!()
        }
        fn status_report(&self) -> (Vec<(String, String)>, bool) {
            (Vec::new(), false)
        }
        fn start(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn stop(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn logs(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn installed_apps(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn device(&self) -> Result<Device, String> {
            Err("Android is not running".into())
        }
        fn apps(&self) -> Result<Vec<AndroidApp>, String> {
            Ok(Vec::new())
        }
        fn install_apk(&self, _: &Path) -> Result<String, String> {
            Err("no".into())
        }
        fn show_display(&self) -> Result<String, String> {
            Err("no".into())
        }
        fn set_runtime_property(&self, key: &str, value: &str) -> Result<(), String> {
            self.props.lock().unwrap().insert(key.into(), value.into());
            Ok(())
        }
        fn get_runtime_property(&self, key: &str) -> Result<String, String> {
            Ok(self
                .props
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .unwrap_or_default())
        }
    }

    #[test]
    fn restart_props_report_change_once_then_skip() {
        let runtime = PropRuntime {
            props: Mutex::new(BTreeMap::new()),
        };
        let first = set_restart_prop(&runtime, "FPS limit", PROP_REFRESH, "120");
        assert_eq!(first.outcome, Outcome::NeedsRestart);
        let again = set_restart_prop(&runtime, "FPS limit", PROP_REFRESH, "120");
        assert_eq!(again.outcome, Outcome::Skipped);
        let cleared = set_restart_prop(&runtime, "FPS limit", PROP_REFRESH, "");
        assert_eq!(cleared.outcome, Outcome::NeedsRestart);
        assert!(cleared.detail.contains("unset"));
    }

    #[test]
    fn android_display_without_device_fails_honestly() {
        let runtime = PropRuntime {
            props: Mutex::new(BTreeMap::new()),
        };
        let steps = apply_android_display(&runtime, &DisplaySettings::default());
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].outcome, Outcome::Failed);
        assert!(steps[0].detail.contains("not running"));
    }

    #[test]
    fn picks_the_game_surfaceview_layer() {
        let layers: Vec<String> = [
            "com.android.launcher3/com.android.launcher3.Launcher#12",
            "Background for SurfaceView[com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity]#40",
            "com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity#38",
            "SurfaceView[com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity](BLAST)#41",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            pick_game_layer(&layers, "com.axlebolt.standoff2").as_deref(),
            Some("SurfaceView[com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity](BLAST)#41")
        );
        assert_eq!(
            pick_game_layer(&layers[..3], "com.axlebolt.standoff2").as_deref(),
            Some("com.axlebolt.standoff2/com.unity3d.player.UnityPlayerActivity#38")
        );
        assert_eq!(pick_game_layer(&layers, "org.other"), None);
    }
}
