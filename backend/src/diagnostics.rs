//! Host diagnostics: executables, Wayland, binder, OpenGL/Vulkan and NVIDIA
//! driver probes. These report what the host *exposes*; they never prove
//! Android rendering.

use crate::process::{command_exists, run};
use serde::Serialize;
use std::{env, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Check {
    Available(String),
    Missing(String),
    Failed(String),
}

pub fn inspect() -> Vec<(&'static str, Check)> {
    let mut checks = Vec::new();
    for (label, executable) in [
        ("Waydroid", "waydroid"),
        ("ADB", "adb"),
        ("Optional QEMU", "qemu-system-x86_64"),
    ] {
        checks.push((
            label,
            if command_exists(executable) {
                Check::Available(format!("{executable} found"))
            } else {
                Check::Missing(format!("{executable} not found in PATH"))
            },
        ));
    }
    checks.push((
        "Wayland session",
        if env::var_os("WAYLAND_DISPLAY").is_some() {
            Check::Available("WAYLAND_DISPLAY is set".into())
        } else {
            Check::Missing("No Wayland session detected".into())
        },
    ));
    checks.push((
        "Binder device",
        if Path::new("/dev/binder").exists()
            || Path::new("/dev/binderfs").exists()
            || Path::new("/dev/vndbinder").exists()
        {
            Check::Available("binder device path detected".into())
        } else {
            Check::Missing("no binder device path detected".into())
        },
    ));
    checks.push((
        "OpenGL renderer",
        probe_graphics("glxinfo", &["-B"], parse_glx_renderer),
    ));
    checks.push((
        "Vulkan device",
        probe_graphics("vulkaninfo", &["--summary"], parse_vulkan_devices),
    ));
    let gpu = if !command_exists("nvidia-smi") {
        Check::Missing("nvidia-smi not found in PATH".into())
    } else {
        match run(
            "nvidia-smi",
            &["--query-gpu=name,driver_version", "--format=csv,noheader"],
        ) {
            Ok(output) if output.status.success() => {
                Check::Available(String::from_utf8_lossy(&output.stdout).trim().to_owned())
            }
            Ok(output) => Check::Failed(format!(
                "NVIDIA driver query failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )),
            Err(error) => Check::Failed(error),
        }
    };
    checks.push(("NVIDIA driver", gpu));
    checks
}

/// Runs a host graphics tool and turns its output into a check. `parse`
/// returns a human-readable summary, or an error naming what was missing.
fn probe_graphics(
    program: &str,
    args: &[&str],
    parse: fn(&str) -> Result<String, String>,
) -> Check {
    if !command_exists(program) {
        return Check::Missing(format!("{program} not found in PATH"));
    }
    match run(program, args) {
        Ok(output) if output.status.success() => {
            match parse(&String::from_utf8_lossy(&output.stdout)) {
                Ok(summary) => Check::Available(summary),
                Err(error) => Check::Failed(format!("{program}: {error}")),
            }
        }
        Ok(output) => {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Check::Failed(if detail.is_empty() {
                format!("{program} exited with {}", output.status)
            } else {
                detail
            })
        }
        Err(error) => Check::Failed(error),
    }
}

pub fn parse_glx_renderer(text: &str) -> Result<String, String> {
    text.lines()
        .find(|line| line.contains("OpenGL renderer string:"))
        .map(|line| line.trim().to_owned())
        .ok_or_else(|| "no OpenGL renderer string reported".into())
}

/// Summarises every device in `vulkaninfo --summary` output, e.g.
/// "NVIDIA GeForce RTX 5060 (discrete GPU, Vulkan 1.4.357, NVIDIA 620.85.02)".
/// Devices are separated by "; ". Software devices (llvmpipe) are labelled
/// as such so they are not mistaken for hardware.
pub fn parse_vulkan_devices(text: &str) -> Result<String, String> {
    #[derive(Default)]
    struct Device {
        name: Option<String>,
        kind: Option<String>,
        api: Option<String>,
        driver: Option<String>,
        driver_info: Option<String>,
    }
    let Some(devices_section) = text.split_once("Devices:").map(|(_, rest)| rest) else {
        return Err("no Devices section in summary".into());
    };
    let mut devices: Vec<Device> = Vec::new();
    for line in devices_section.lines() {
        let trimmed = line.trim();
        let is_header = trimmed.starts_with("GPU")
            && trimmed.ends_with(':')
            && trimmed[3..trimmed.len() - 1]
                .chars()
                .all(|c| c.is_ascii_digit());
        if is_header {
            devices.push(Device::default());
            continue;
        }
        let (Some(device), Some((key, value))) = (devices.last_mut(), trimmed.split_once('='))
        else {
            continue;
        };
        let value = Some(value.trim().to_owned()).filter(|value| !value.is_empty());
        match key.trim() {
            "deviceName" => device.name = value,
            "deviceType" => {
                device.kind = value.map(|kind| {
                    match kind.as_str() {
                        "PHYSICAL_DEVICE_TYPE_DISCRETE_GPU" => "discrete GPU",
                        "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU" => "integrated GPU",
                        "PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU" => "virtual GPU",
                        "PHYSICAL_DEVICE_TYPE_CPU" => "software/CPU",
                        _ => kind.as_str(),
                    }
                    .to_owned()
                })
            }
            "apiVersion" => device.api = value,
            "driverName" => device.driver = value,
            "driverInfo" => device.driver_info = value,
            _ => {}
        }
    }
    let summaries: Vec<String> = devices
        .into_iter()
        .filter_map(|device| {
            let name = device.name?;
            let mut details = Vec::new();
            details.extend(device.kind);
            details.extend(device.api.map(|api| format!("Vulkan {api}")));
            match (device.driver, device.driver_info) {
                (Some(driver), Some(info)) => details.push(format!("{driver} {info}")),
                (Some(driver), None) => details.push(driver),
                (None, Some(info)) => details.push(info),
                (None, None) => {}
            }
            Some(if details.is_empty() {
                name
            } else {
                format!("{name} ({})", details.join(", "))
            })
        })
        .collect();
    if summaries.is_empty() {
        Err("no Vulkan device with a deviceName was listed".into())
    } else {
        Ok(summaries.join("; "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub label: String,
    pub state: String,
    pub detail: String,
}

pub fn inspect_details() -> Vec<Diagnostic> {
    inspect()
        .into_iter()
        .map(|(label, check)| {
            let (state, detail) = match check {
                Check::Available(detail) => ("available", detail),
                Check::Missing(detail) => ("missing", detail),
                Check::Failed(detail) => ("failed", detail),
            };
            Diagnostic {
                label: label.into(),
                state: state.into(),
                detail,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Graphics probes ----

    const VULKAN_RTX_5060: &str = "==========\nVULKANINFO\n==========\n\nVulkan Instance Version: 1.4.363\n\nDevices:\n========\nGPU0:\n\tapiVersion         = 1.4.357\n\tdriverVersion      = 620.85.2.0\n\tvendorID           = 0x10de\n\tdeviceID           = 0x2d05\n\tdeviceType         = PHYSICAL_DEVICE_TYPE_DISCRETE_GPU\n\tdeviceName         = NVIDIA GeForce RTX 5060\n\tdriverID           = DRIVER_ID_NVIDIA_PROPRIETARY\n\tdriverName         = NVIDIA\n\tdriverInfo         = 620.85.02\n\tconformanceVersion = 1.4.3.3\n";

    #[test]
    fn vulkan_probe_reports_device_name_not_gpu_index() {
        let summary = parse_vulkan_devices(VULKAN_RTX_5060).unwrap();
        assert_eq!(
            summary,
            "NVIDIA GeForce RTX 5060 (discrete GPU, Vulkan 1.4.357, NVIDIA 620.85.02)"
        );
        assert!(!summary.contains("GPU0"));
    }

    #[test]
    fn vulkan_probe_lists_every_device_and_flags_software_rendering() {
        let text = format!("{VULKAN_RTX_5060}GPU1:\n\tapiVersion         = 1.4.318\n\tdeviceType         = PHYSICAL_DEVICE_TYPE_CPU\n\tdeviceName         = llvmpipe (LLVM 20.1.8, 256 bits)\n\tdriverName         = llvmpipe\n");
        let summary = parse_vulkan_devices(&text).unwrap();
        assert!(
            summary.starts_with("NVIDIA GeForce RTX 5060 (discrete GPU"),
            "{summary}"
        );
        assert!(
            summary.contains(
                "; llvmpipe (LLVM 20.1.8, 256 bits) (software/CPU, Vulkan 1.4.318, llvmpipe)"
            ),
            "{summary}"
        );
    }

    #[test]
    fn vulkan_probe_fails_without_named_devices() {
        assert!(parse_vulkan_devices("Devices:\n========\nGPU0:\n").is_err());
        assert!(parse_vulkan_devices("ERROR: no Vulkan driver\n").is_err());
    }

    #[test]
    fn glx_probe_reads_renderer_line() {
        let text =
            "direct rendering: Yes\nOpenGL renderer string: NVIDIA GeForce RTX 5060/PCIe/SSE2\n";
        assert_eq!(
            parse_glx_renderer(text).unwrap(),
            "OpenGL renderer string: NVIDIA GeForce RTX 5060/PCIe/SSE2"
        );
        assert!(parse_glx_renderer("direct rendering: No\n").is_err());
    }
}
