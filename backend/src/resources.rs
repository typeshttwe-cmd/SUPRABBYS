//! Android container resource use, read from its cgroup v2 directory.
//!
//! Waydroid runs Android in the LXC container `waydroid`, whose cgroup is
//! `lxc.payload.waydroid` (LXC 4+ naming). `cpu.stat` and `memory.current`
//! there are world-readable, so no privileges are needed.

use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const CGROUP_ROOT: &str = "/sys/fs/cgroup";
const CONTAINER_DIR: &str = "lxc.payload.waydroid";

/// Locates the container cgroup: top level or up to three levels down
/// (systemd may nest it under `system.slice/waydroid-container.service`).
pub fn find_container_cgroup_in(root: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, depth: usize) -> Option<PathBuf> {
        let candidate = dir.join(CONTAINER_DIR);
        if candidate.is_dir() {
            return Some(candidate);
        }
        if depth == 0 {
            return None;
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        entries.sort();
        entries.into_iter().find_map(|p| walk(&p, depth - 1))
    }
    walk(root, 3)
}

pub fn find_container_cgroup() -> Option<PathBuf> {
    find_container_cgroup_in(Path::new(CGROUP_ROOT))
}

/// `usage_usec` from `cpu.stat`.
pub fn parse_cpu_usage_usec(cpu_stat: &str) -> Option<u64> {
    cpu_stat
        .lines()
        .find_map(|l| l.strip_prefix("usage_usec "))
        .and_then(|v| v.trim().parse().ok())
}

/// Memory limit from `memory.max` (`max` = unlimited).
pub fn parse_memory_max(text: &str) -> Option<u64> {
    let text = text.trim();
    if text == "max" {
        None
    } else {
        text.parse().ok()
    }
}

/// Effective CPU limit in CPUs from `cpu.max` (`quota period`), `None` when
/// unlimited.
pub fn parse_cpu_max(text: &str) -> Option<f64> {
    let mut parts = text.split_whitespace();
    let quota = parts.next()?;
    let period: f64 = parts.next()?.parse().ok()?;
    if quota == "max" || period <= 0.0 {
        return None;
    }
    Some(quota.parse::<f64>().ok()? / period)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContainerUsage {
    pub cgroup: String,
    /// CPU use as a percentage of *one* core (200 = two cores busy).
    pub cpu_percent_of_core: Option<f64>,
    pub host_cpus: usize,
    pub memory_bytes: Option<u64>,
    /// `None` when the container has no CPU limit.
    pub cpu_limit_cpus: Option<f64>,
    /// `None` when the container has no memory limit.
    pub memory_limit_bytes: Option<u64>,
    pub processes: Option<u64>,
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// Samples the container for `window` and reports its CPU and memory.
/// `Ok(None)` when no Android container is running.
pub fn container_usage(window: Duration) -> Result<Option<ContainerUsage>, String> {
    let Some(dir) = find_container_cgroup() else {
        return Ok(None);
    };
    let first = read(&dir.join("cpu.stat")).and_then(|s| parse_cpu_usage_usec(&s));
    let started = Instant::now();
    thread::sleep(window);
    let second = read(&dir.join("cpu.stat")).and_then(|s| parse_cpu_usage_usec(&s));
    let elapsed_usec = started.elapsed().as_micros() as f64;
    let cpu = first
        .zip(second)
        .filter(|(a, b)| b >= a && elapsed_usec > 0.0)
        .map(|(a, b)| (b - a) as f64 / elapsed_usec * 100.0);
    Ok(Some(ContainerUsage {
        cgroup: dir.display().to_string(),
        cpu_percent_of_core: cpu,
        host_cpus: thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        memory_bytes: read(&dir.join("memory.current")).and_then(|s| s.trim().parse().ok()),
        cpu_limit_cpus: read(&dir.join("cpu.max")).and_then(|s| parse_cpu_max(&s)),
        memory_limit_bytes: read(&dir.join("memory.max")).and_then(|s| parse_memory_max(&s)),
        processes: read(&dir.join("pids.current")).and_then(|s| s.trim().parse().ok()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgroup_files_parse() {
        assert_eq!(
            parse_cpu_usage_usec("usage_usec 123456\nuser_usec 1\n"),
            Some(123456)
        );
        assert_eq!(parse_memory_max("max\n"), None);
        assert_eq!(parse_memory_max("4294967296\n"), Some(4294967296));
        assert_eq!(parse_cpu_max("max 100000\n"), None);
        assert_eq!(parse_cpu_max("400000 100000\n"), Some(4.0));
    }

    #[test]
    fn finds_nested_container_cgroup() {
        let root = std::env::temp_dir().join(format!("suprabbys-cgroup-{}", std::process::id()));
        let nested = root
            .join("system.slice/waydroid-container.service")
            .join(CONTAINER_DIR);
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(root.join("user.slice")).unwrap();
        assert_eq!(find_container_cgroup_in(&root), Some(nested));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(find_container_cgroup_in(&root), None);
    }
}
