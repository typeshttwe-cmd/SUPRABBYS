//! Host-metrics benchmark CSV (`metrics.csv`, format v1, unchanged).

use crate::metrics::Metrics;
use crate::paths::data_directory;
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn append_benchmark(metrics: &Metrics) -> Result<PathBuf, String> {
    let directory = data_directory()?.join("suprabbys").join("benchmarks");
    fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not create benchmark directory: {error}"))?;
    let path = directory.join("metrics.csv");
    let new_file = !path.exists();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("Could not open benchmark log: {error}"))?;
    use std::io::Write;
    if new_file {
        writeln!(file, "unix_seconds,cpu_percent,ram_used_bytes,ram_total_bytes,gpu_name,gpu_util_percent,gpu_temp_c,gpu_memory_used_mib,gpu_memory_total_mib,android_running,fps,frame_time_p95_ms").map_err(|error| error.to_string())?;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    writeln!(
        file,
        "{now},{},{},{},{},{},{},{},{},{},{},{}",
        optional(&metrics.cpu_percent),
        optional(&metrics.ram_used_bytes),
        optional(&metrics.ram_total_bytes),
        csv_escape(metrics.gpu_name.as_deref().unwrap_or("")),
        optional(&metrics.gpu_util_percent),
        optional(&metrics.gpu_temp_c),
        optional(&metrics.gpu_memory_used_mib),
        optional(&metrics.gpu_memory_total_mib),
        metrics
            .android_running
            .map(|value| value.to_string())
            .unwrap_or_default(),
        optional(&metrics.fps),
        optional(&metrics.frame_time_p95_ms)
    )
    .map_err(|error| format!("Could not append benchmark sample: {error}"))?;
    Ok(path)
}

pub(crate) fn optional<T: ToString>(value: &Option<T>) -> String {
    value.as_ref().map(ToString::to_string).unwrap_or_default()
}

pub(crate) fn csv_escape(value: &str) -> String {
    if value
        .chars()
        .any(|character| matches!(character, ',' | '"' | '\n' | '\r'))
    {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_names_with_commas_are_quoted() {
        assert_eq!(csv_escape("NVIDIA, RTX"), "\"NVIDIA, RTX\"");
        assert_eq!(csv_escape("NVIDIA RTX"), "NVIDIA RTX");
    }
}
