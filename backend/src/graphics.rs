//! Rendering-path detection: which Android graphics backend is configured,
//! which renderer Android actually reports, and which backends exist.
//!
//! Switching the waydroid-nvidia driver mode rewrites the container's vendor
//! image and `waydroid.cfg` as root (`sudo waydroid-nvidia-setup --mode ...`).
//! SUPRABBYS never runs privileged commands, so it shows the exact command
//! instead of a switch that would only pretend to work.

use crate::android::Device;
use crate::validate::{classify_renderer, parse_surfaceflinger_gles, RendererClass};
use serde::Serialize;
use std::{fs, path::Path};

pub const WAYDROID_CFG: &str = "/var/lib/waydroid/waydroid.cfg";
pub const NVIDIA_SETUP: &str = "/usr/bin/waydroid-nvidia-setup";

/// The `[waydroid]` keys relevant to rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WaydroidGpuConfig {
    pub driver_mode: Option<String>,
    pub native_gl: Option<String>,
    pub drm_device: Option<String>,
    pub images_path: Option<String>,
}

/// Minimal INI reader for one section's `key = value` lines.
pub fn ini_section(text: &str, section: &str) -> Vec<(String, String)> {
    let mut current = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') || line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name.trim().to_owned();
        } else if current == section {
            if let Some((k, v)) = line.split_once('=') {
                out.push((k.trim().to_owned(), v.trim().to_owned()));
            }
        }
    }
    out
}

pub fn parse_waydroid_gpu_config(text: &str) -> WaydroidGpuConfig {
    let mut config = WaydroidGpuConfig::default();
    for (k, v) in ini_section(text, "waydroid") {
        match k.as_str() {
            "nvidia_driver_mode" => config.driver_mode = Some(v),
            "nvidia_native_gl" => config.native_gl = Some(v),
            "drm_device" => config.drm_device = Some(v),
            "images_path" => config.images_path = Some(v),
            _ => {}
        }
    }
    config
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Backend {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The software providing it is installed.
    pub available: bool,
    /// The container is configured for it.
    pub active: bool,
    /// Root command that switches to it (shown, never run by SUPRABBYS).
    pub switch_command: Option<String>,
}

pub fn backends(nvidia_setup_installed: bool, config: Option<&WaydroidGpuConfig>) -> Vec<Backend> {
    let mode = config.and_then(|c| c.driver_mode.as_deref());
    let native_gl = config.and_then(|c| c.native_gl.as_deref()) == Some("on");
    let make =
        |id: &str, name: &str, description: &str, active: bool, command: Option<&str>| Backend {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            available: nvidia_setup_installed,
            active,
            switch_command: if nvidia_setup_installed && !active {
                command.map(str::to_owned)
            } else {
                None
            },
        };
    let mut list = vec![
        make(
            "nvidia-prolapse-angle",
            "NVIDIA native (Vulkan, GLES via ANGLE)",
            "waydroid-nvidia default: Android Vulkan on the NVIDIA driver; OpenGL ES translated to Vulkan by ANGLE.",
            mode == Some("nvidia-prolapse") && !native_gl,
            Some("sudo waydroid-nvidia-setup --mode nvidia-prolapse --native-gl off"),
        ),
        make(
            "nvidia-prolapse-native-gl",
            "NVIDIA native (Vulkan + native GLES)",
            "OpenGL ES served directly by the NVIDIA driver instead of ANGLE.",
            mode == Some("nvidia-prolapse") && native_gl,
            Some("sudo waydroid-nvidia-setup --mode nvidia-prolapse --native-gl on"),
        ),
        make(
            "venus",
            "Venus (Mesa virtio-gpu Vulkan)",
            "Vulkan forwarded to the host through Mesa Venus; fallback mode with a known slowdown report (issue #14).",
            mode == Some("venus"),
            Some("sudo waydroid-nvidia-setup --mode venus"),
        ),
        make(
            "glibc-shim",
            "glibc shim",
            "Runs the host's 32/64-bit NVIDIA userspace through a glibc shim; compatibility fallback.",
            mode == Some("glibc-shim"),
            Some("sudo waydroid-nvidia-setup --mode glibc-shim"),
        ),
    ];
    list.push(Backend {
        id: "stock".into(),
        name: "Stock Waydroid".into(),
        description:
            "Official vendor image. On NVIDIA hosts Android falls back to software rendering."
                .into(),
        available: true,
        active: config.is_some() && mode.is_none(),
        switch_command: if nvidia_setup_installed && mode.is_some() {
            Some("sudo waydroid-nvidia-setup --restore-official-vendor".into())
        } else {
            None
        },
    });
    list
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Acceleration {
    /// Android's compositor reports the NVIDIA GPU.
    Nvidia,
    /// Android renders in software.
    Software,
    /// Hardware, but not NVIDIA.
    OtherHardware,
    /// Android is not running or did not answer.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AndroidGraphics {
    pub gles: Option<String>,
    pub acceleration: Acceleration,
    pub egl_driver: Option<String>,
    pub vulkan_driver: Option<String>,
}

pub fn android_graphics(device: &Device) -> AndroidGraphics {
    let gles = device
        .shell(&["dumpsys", "SurfaceFlinger"])
        .ok()
        .and_then(|text| parse_surfaceflinger_gles(&text));
    let acceleration = match gles.as_deref().map(classify_renderer) {
        Some(RendererClass::Nvidia) => Acceleration::Nvidia,
        Some(RendererClass::Software) => Acceleration::Software,
        Some(RendererClass::OtherHardware) => Acceleration::OtherHardware,
        None => Acceleration::Unknown,
    };
    let prop = |key: &str| device.getprop(key).ok().filter(|v| !v.is_empty());
    AndroidGraphics {
        gles,
        acceleration,
        egl_driver: prop("ro.hardware.egl"),
        vulkan_driver: prop("ro.hardware.vulkan"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphicsReport {
    pub waydroid_nvidia_installed: bool,
    /// `None` when `waydroid.cfg` is absent (not initialized) or unreadable.
    pub config: Option<WaydroidGpuConfig>,
    pub backends: Vec<Backend>,
    /// `None` when Android is not reachable.
    pub android: Option<AndroidGraphics>,
    pub android_error: Option<String>,
}

pub fn report(device: Result<Device, String>) -> GraphicsReport {
    let installed = Path::new(NVIDIA_SETUP).is_file();
    let config = fs::read_to_string(WAYDROID_CFG)
        .ok()
        .map(|t| parse_waydroid_gpu_config(&t));
    let (android, android_error) = match device {
        Ok(device) => (Some(android_graphics(&device)), None),
        Err(e) => (None, Some(e)),
    };
    GraphicsReport {
        waydroid_nvidia_installed: installed,
        backends: backends(installed, config.as_ref()),
        config,
        android,
        android_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = "[waydroid]\narch = x86_64\nimages_path = /etc/waydroid-extra/images\nnvidia_driver_mode = nvidia-prolapse\nnvidia_native_gl = off\ndrm_device = /dev/dri/renderD128\n\n[properties]\nnvidia_driver_mode = venus\n";

    #[test]
    fn cfg_reads_only_the_waydroid_section() {
        let config = parse_waydroid_gpu_config(CFG);
        assert_eq!(config.driver_mode.as_deref(), Some("nvidia-prolapse"));
        assert_eq!(config.native_gl.as_deref(), Some("off"));
        assert_eq!(config.drm_device.as_deref(), Some("/dev/dri/renderD128"));
        assert_eq!(
            config.images_path.as_deref(),
            Some("/etc/waydroid-extra/images")
        );
    }

    #[test]
    fn backends_mark_exactly_the_configured_one_active() {
        let config = parse_waydroid_gpu_config(CFG);
        let list = backends(true, Some(&config));
        let active: Vec<&str> = list
            .iter()
            .filter(|b| b.active)
            .map(|b| b.id.as_str())
            .collect();
        assert_eq!(active, vec!["nvidia-prolapse-angle"]);
        assert!(list
            .iter()
            .find(|b| b.active)
            .unwrap()
            .switch_command
            .is_none());
        assert!(list
            .iter()
            .find(|b| b.id == "venus")
            .unwrap()
            .switch_command
            .as_deref()
            .unwrap()
            .starts_with("sudo "));
    }

    #[test]
    fn without_waydroid_nvidia_only_stock_is_available_and_nothing_switches() {
        let list = backends(false, None);
        assert!(list.iter().all(|b| b.switch_command.is_none()));
        assert!(list.iter().filter(|b| b.available).all(|b| b.id == "stock"));
        assert!(
            list.iter().all(|b| !b.active),
            "not initialized: nothing active"
        );
        let stock_cfg = parse_waydroid_gpu_config("[waydroid]\narch = x86_64\n");
        assert!(
            backends(false, Some(&stock_cfg))
                .iter()
                .find(|b| b.id == "stock")
                .unwrap()
                .active
        );
    }
}
