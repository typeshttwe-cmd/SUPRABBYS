//! Host CPU, RAM and NVIDIA GPU sampling. FPS fields stay `None` here: frame
//! timing comes only from a measured source in `perf`.

use crate::process::{command_exists, run};
use crate::runtime::selected_runtime;
use serde::Serialize;
use std::{fs, thread, time::Duration};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Metrics {
    pub cpu_percent: Option<f64>,
    pub ram_used_bytes: Option<u64>,
    pub ram_total_bytes: Option<u64>,
    pub gpu_name: Option<String>,
    pub gpu_util_percent: Option<f64>,
    pub gpu_temp_c: Option<f64>,
    pub gpu_memory_used_mib: Option<u64>,
    pub gpu_memory_total_mib: Option<u64>,
    pub android_running: Option<bool>,
    pub fps: Option<f64>,
    pub frame_time_p95_ms: Option<f64>,
}

fn parse_cpu_counters(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|value| value.parse().ok())
        .collect();
    if values.len() < 4 {
        return None;
    }
    let total = values.iter().sum();
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((total, idle))
}

pub fn cpu_percent_from_samples(before: &str, after: &str) -> Option<f64> {
    let (old_total, old_idle) = parse_cpu_counters(before)?;
    let (new_total, new_idle) = parse_cpu_counters(after)?;
    let total_delta = new_total.checked_sub(old_total)?;
    let idle_delta = new_idle.checked_sub(old_idle)?;
    (total_delta > 0).then(|| {
        ((total_delta.saturating_sub(idle_delta)) as f64 / total_delta as f64 * 100.0)
            .clamp(0.0, 100.0)
    })
}

fn read_cpu_percent() -> Option<f64> {
    let first = fs::read_to_string("/proc/stat").ok()?;
    thread::sleep(Duration::from_millis(180));
    let second = fs::read_to_string("/proc/stat").ok()?;
    cpu_percent_from_samples(&first, &second)
}

fn read_ram() -> (Option<u64>, Option<u64>) {
    let Ok(contents) = fs::read_to_string("/proc/meminfo") else {
        return (None, None);
    };
    let mut total = None;
    let mut available = None;
    for line in contents.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let kib = value
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<u64>().ok());
        match key {
            "MemTotal" => total = kib.map(|value| value * 1024),
            "MemAvailable" => available = kib.map(|value| value * 1024),
            _ => {}
        }
    }
    let used = total
        .zip(available)
        .map(|(total, free)| total.saturating_sub(free));
    (used, total)
}

/// One NVIDIA GPU sample from `nvidia-smi`. Unreadable fields stay `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuSample {
    pub name: Option<String>,
    pub util_percent: Option<f64>,
    pub temp_c: Option<f64>,
    pub memory_used_mib: Option<u64>,
    pub memory_total_mib: Option<u64>,
}

/// Parses `nvidia-smi --query-gpu=name,utilization.gpu,temperature.gpu,
/// memory.used,memory.total --format=csv,noheader,nounits`. Only the first
/// GPU (first line) is reported.
pub fn parse_nvidia_smi_csv(text: &str) -> GpuSample {
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return GpuSample::default();
    };
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    if fields.len() < 5 {
        return GpuSample::default();
    }
    let valid = |field: &str| {
        !field.is_empty()
            && !field.eq_ignore_ascii_case("[n/a]")
            && !field.eq_ignore_ascii_case("n/a")
    };
    GpuSample {
        name: valid(fields[0]).then(|| fields[0].to_owned()),
        util_percent: fields[1].parse().ok(),
        temp_c: fields[2].parse().ok(),
        memory_used_mib: fields[3].parse().ok(),
        memory_total_mib: fields[4].parse().ok(),
    }
}

fn read_gpu() -> GpuSample {
    if !command_exists("nvidia-smi") {
        return GpuSample::default();
    }
    match run(
        "nvidia-smi",
        &[
            "--query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total",
            "--format=csv,noheader,nounits",
        ],
    ) {
        Ok(output) if output.status.success() => {
            parse_nvidia_smi_csv(&String::from_utf8_lossy(&output.stdout))
        }
        _ => GpuSample::default(),
    }
}

pub fn collect_metrics() -> Metrics {
    let (ram_used_bytes, ram_total_bytes) = read_ram();
    let gpu = read_gpu();
    Metrics {
        cpu_percent: read_cpu_percent(),
        ram_used_bytes,
        ram_total_bytes,
        gpu_name: gpu.name,
        gpu_util_percent: gpu.util_percent,
        gpu_temp_c: gpu.temp_c,
        gpu_memory_used_mib: gpu.memory_used_mib,
        gpu_memory_total_mib: gpu.memory_total_mib,
        // Cheap runtime health query: avoids also running `adb devices` on
        // every sample. Unknown (`None`) when the runtime cannot say.
        android_running: selected_runtime()
            .ok()
            .and_then(|runtime| runtime.health().running),
        fps: None,
        frame_time_p95_ms: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_usage_is_unavailable_for_invalid_or_unchanged_samples() {
        assert_eq!(cpu_percent_from_samples("bad", "bad"), None);
        assert_eq!(
            cpu_percent_from_samples("cpu 10 0 20 70", "cpu 10 0 20 70"),
            None
        );
        assert_eq!(
            cpu_percent_from_samples("cpu 10 0 20 70", "cpu 15 0 25 80"),
            Some(50.0)
        );
    }

    #[test]
    fn nvidia_smi_csv_parses_first_gpu_only() {
        let sample = parse_nvidia_smi_csv(
            "NVIDIA GeForce RTX 5060, 11, 34, 837, 8151\nNVIDIA GeForce RTX 3050, 0, 30, 5, 6144\n",
        );
        assert_eq!(
            sample,
            GpuSample {
                name: Some("NVIDIA GeForce RTX 5060".into()),
                util_percent: Some(11.0),
                temp_c: Some(34.0),
                memory_used_mib: Some(837),
                memory_total_mib: Some(8151),
            }
        );
    }

    #[test]
    fn nvidia_smi_unavailable_fields_stay_empty() {
        let sample = parse_nvidia_smi_csv("[N/A], [N/A], 40, [N/A], 8151\n");
        assert_eq!(sample.name, None);
        assert_eq!(sample.util_percent, None);
        assert_eq!(sample.temp_c, Some(40.0));
        assert_eq!(sample.memory_used_mib, None);
        assert_eq!(parse_nvidia_smi_csv(""), GpuSample::default());
        assert_eq!(
            parse_nvidia_smi_csv("NVIDIA-SMI has failed\n"),
            GpuSample::default()
        );
    }
}
