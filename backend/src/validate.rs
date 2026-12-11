//! `suprabbys validate`: hardware detection and evidence levels.
//!
//! The report keeps two things apart:
//!
//! * **Detected host facts**: what the host exposes (CPU, GPU, driver,
//!   KVM, binder, display modes, tools). Detection is not a capability claim.
//! * **Evidence levels** for runtime capability (see GRAPHICS_RESEARCH.md):
//!   1. host NVIDIA driver installed and loaded;
//!   2. host OpenGL/Vulkan enumerate **and render** on the GPU;
//!   3. Android reports the intended hardware renderer;
//!   4. the game renders correctly under sustained load;
//!   5. measured frame times and input latency meet targets.
//!
//! A level is `Verified` only when this tool observed the evidence itself.
//! Levels 4 and 5 can never be verified automatically.

use crate::adb::{adb, adb_devices_from_text};
use crate::diagnostics::{inspect, Check};
use crate::paths::state_directory;
use crate::process::{command_exists, run};
use crate::runtime::Runtime;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// A detected host fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Detection {
    Detected(String),
    NotDetected(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostFact {
    pub label: String,
    pub detection: Detection,
}

/// Status of one evidence level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LevelStatus {
    /// This tool observed the evidence.
    Verified(String),
    /// Not established; the text says what is missing.
    NotVerified(String),
    /// A check ran and produced contrary evidence.
    Failed(String),
    /// Needs a person (or external equipment); the text says how.
    ManualCheckRequired(String),
    /// Recorded from the operator's answer in `--interactive` mode. This is
    /// a manual attestation, not an automated verification.
    OperatorReported(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvidenceLevel {
    pub level: u8,
    pub title: &'static str,
    pub status: LevelStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValidationReport {
    pub unix_seconds: u64,
    pub runtime: String,
    pub host: Vec<HostFact>,
    pub levels: Vec<EvidenceLevel>,
}

pub const LEVEL_TITLES: [&str; 5] = [
    "Host NVIDIA driver installed and loaded",
    "Host OpenGL/Vulkan enumerate and render on the GPU",
    "Android reports the intended hardware renderer",
    "Game renders correctly under sustained load",
    "Measured frame times and input latency meet targets",
];

// ---------------------------------------------------------------- parsers

/// `model name` from `/proc/cpuinfo`.
pub fn parse_cpu_model(cpuinfo: &str) -> Option<String> {
    cpuinfo.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "model name").then(|| value.trim().to_owned())
    })
}

/// Logical CPUs listed in `/proc/cpuinfo`.
pub fn count_logical_cpus(cpuinfo: &str) -> usize {
    cpuinfo
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_some_and(|(key, _)| key.trim() == "processor")
        })
        .count()
}

/// `MemTotal` from `/proc/meminfo`, in bytes.
pub fn parse_mem_total_bytes(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let value = line.strip_prefix("MemTotal:")?;
        let kib: u64 = value.split_whitespace().next()?.parse().ok()?;
        Some(kib * 1024)
    })
}

/// Whether `/proc/filesystems` lists binderfs (`binder`).
pub fn binderfs_supported(filesystems: &str) -> bool {
    filesystems
        .lines()
        .any(|line| line.split_whitespace().last() == Some("binder"))
}

/// Current mode of each monitor from `hyprctl monitors` text output, e.g.
/// `HDMI-A-1: 1920x1080@165.00301`.
pub fn parse_hyprctl_monitors(text: &str) -> Vec<String> {
    let mut monitors = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix("Monitor ") else {
            continue;
        };
        let name = rest.split_whitespace().next().unwrap_or("?");
        if let Some(mode) = lines
            .next()
            .and_then(|mode| mode.split_whitespace().next())
            .filter(|mode| mode.contains('x') && mode.contains('@'))
        {
            monitors.push(format!("{name}: {mode}"));
        }
    }
    monitors
}

/// The `GLES:` line of `dumpsys SurfaceFlinger`, e.g.
/// `GLES: NVIDIA Corporation, NVIDIA GeForce RTX 5060/PCIe/SSE2, OpenGL ES 3.2`.
pub fn parse_surfaceflinger_gles(dumpsys: &str) -> Option<String> {
    dumpsys.lines().find_map(|line| {
        line.trim()
            .strip_prefix("GLES:")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

/// How an Android-reported GLES renderer string is classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererClass {
    /// Software rendering (SwiftShader, llvmpipe, softpipe).
    Software,
    /// Names an NVIDIA GPU (directly, or through virgl/gfxstream).
    Nvidia,
    /// Hardware, but not NVIDIA (unexpected on the target host).
    OtherHardware,
}

pub fn classify_renderer(gles: &str) -> RendererClass {
    let lower = gles.to_ascii_lowercase();
    if ["swiftshader", "llvmpipe", "softpipe", "software"]
        .iter()
        .any(|marker| lower.contains(marker))
    {
        RendererClass::Software
    } else if lower.contains("nvidia") || lower.contains("geforce") {
        RendererClass::Nvidia
    } else {
        RendererClass::OtherHardware
    }
}

// ----------------------------------------------------------- level logic

/// Level 1 from the `nvidia-smi` check and `/proc/driver/nvidia/version`.
pub fn level1(nvidia_check: &Check, kernel_module_version: Option<&str>) -> LevelStatus {
    match (nvidia_check, kernel_module_version) {
        (Check::Available(gpu), Some(module)) => LevelStatus::Verified(format!(
            "nvidia-smi: {gpu}; kernel module: {}",
            module.lines().next().unwrap_or(module).trim()
        )),
        (Check::Available(gpu), None) => LevelStatus::NotVerified(format!(
            "nvidia-smi answered ({gpu}) but /proc/driver/nvidia/version is unreadable"
        )),
        (Check::Missing(detail), _) => LevelStatus::NotVerified(detail.clone()),
        (Check::Failed(detail), _) => LevelStatus::Failed(detail.clone()),
    }
}

/// Level 2. Enumeration is all the probes show; SUPRABBYS runs no render
/// test, so this level is never reported as verified.
pub fn level2(opengl: &Check, vulkan: &Check) -> LevelStatus {
    let summary = |check: &Check| match check {
        Check::Available(detail) => format!("enumerated ({detail})"),
        Check::Missing(detail) => format!("not available ({detail})"),
        Check::Failed(detail) => format!("failed ({detail})"),
    };
    let detail = format!(
        "OpenGL {}; Vulkan {}. Enumeration only: SUPRABBYS performs no render test.",
        summary(opengl),
        summary(vulkan)
    );
    if matches!(opengl, Check::Failed(_)) || matches!(vulkan, Check::Failed(_)) {
        LevelStatus::Failed(detail)
    } else {
        LevelStatus::NotVerified(detail)
    }
}

/// Level 3 from Android's reported GLES renderer (if one was read).
pub fn level3(gles: Result<String, String>, vulkan_hal: Option<&str>) -> LevelStatus {
    let gles = match gles {
        Ok(gles) => gles,
        Err(reason) => return LevelStatus::NotVerified(reason),
    };
    let vulkan = match vulkan_hal {
        Some(value) if !value.is_empty() => format!("ro.hardware.vulkan={value}"),
        _ => "ro.hardware.vulkan unset (Vulkan HAL not reported)".into(),
    };
    match classify_renderer(&gles) {
        RendererClass::Nvidia => LevelStatus::Verified(format!(
            "Android reports GLES renderer \"{gles}\"; {vulkan}. Reported by Android, not a rendering test."
        )),
        RendererClass::Software => LevelStatus::Failed(format!(
            "Android reports SOFTWARE rendering: \"{gles}\"; {vulkan}"
        )),
        RendererClass::OtherHardware => LevelStatus::NotVerified(format!(
            "Android reports \"{gles}\", which does not name the NVIDIA GPU; {vulkan}"
        )),
    }
}

fn level4_manual() -> LevelStatus {
    LevelStatus::ManualCheckRequired(
        "Launch the game from a legitimate install, play a full match without modifying game \
         files, and record whether it renders correctly. Run `suprabbys validate --interactive` \
         to record the result."
            .into(),
    )
}

fn level5_manual() -> LevelStatus {
    LevelStatus::ManualCheckRequired(
        "Needs `suprabbys bench capture` on a validated frame source and an external \
         input-to-photon latency measurement. Never evaluated automatically."
            .into(),
    )
}

// ------------------------------------------------------------- rendering

fn fact_line(fact: &HostFact) -> String {
    let (tag, detail) = match &fact.detection {
        Detection::Detected(detail) => ("DETECTED", detail),
        Detection::NotDetected(detail) => ("NOT DETECTED", detail),
        Detection::Failed(detail) => ("FAILED", detail),
    };
    format!("  [{tag}] {}: {detail}", fact.label)
}

fn level_line(level: &EvidenceLevel) -> String {
    let (tag, detail) = match &level.status {
        LevelStatus::Verified(detail) => ("VERIFIED", detail),
        LevelStatus::NotVerified(detail) => ("NOT VERIFIED", detail),
        LevelStatus::Failed(detail) => ("FAILED", detail),
        LevelStatus::ManualCheckRequired(detail) => ("MANUAL CHECK REQUIRED", detail),
        LevelStatus::OperatorReported(detail) => ("OPERATOR REPORTED (manual)", detail),
    };
    format!(
        "  Level {} [{tag}] {}\n      {detail}",
        level.level, level.title
    )
}

impl ValidationReport {
    pub fn render(&self) -> String {
        let mut text = format!(
            "SUPRABBYS validation report\nunix_seconds: {}\nruntime: {}\n\n",
            self.unix_seconds, self.runtime
        );
        text.push_str(
            "DETECTED HOST HARDWARE AND SOFTWARE\n\
             (Detection only. A detected component is not a verified runtime capability.)\n",
        );
        for fact in &self.host {
            text.push_str(&fact_line(fact));
            text.push('\n');
        }
        text.push_str(
            "\nRUNTIME CAPABILITY EVIDENCE LEVELS\n\
             (VERIFIED only when SUPRABBYS observed the evidence itself.)\n",
        );
        for level in &self.levels {
            text.push_str(&level_line(level));
            text.push('\n');
        }
        let verified = self
            .levels
            .iter()
            .filter(|level| matches!(level.status, LevelStatus::Verified(_)))
            .count();
        text.push_str(&format!(
            "\nSummary: {verified} of {} evidence levels verified. No FPS, latency or \
             acceleration claim follows from levels that are not verified.\n",
            self.levels.len()
        ));
        text
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let directory = state_directory()?.join("suprabbys").join("validation");
        self.save_in(&directory)
    }

    fn save_in(&self, directory: &Path) -> Result<PathBuf, String> {
        fs::create_dir_all(directory)
            .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
        let path = directory.join(format!("validate-{}.txt", self.unix_seconds));
        fs::write(&path, self.render())
            .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
        Ok(path)
    }

    /// Replaces a manual level with an operator's answer.
    pub fn record_operator_answer(&mut self, level: u8, answer: OperatorAnswer, note: &str) {
        let note = note.trim();
        let note = if note.is_empty() {
            String::new()
        } else {
            format!(" Note: {note}")
        };
        if let Some(entry) = self.levels.iter_mut().find(|entry| entry.level == level) {
            entry.status = match answer {
                OperatorAnswer::Yes => {
                    LevelStatus::OperatorReported(format!("Operator answered yes.{note}"))
                }
                OperatorAnswer::No => {
                    LevelStatus::Failed(format!("Operator answered no (manual check).{note}"))
                }
                OperatorAnswer::Skip => return,
            };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorAnswer {
    Yes,
    No,
    Skip,
}

pub fn parse_operator_answer(text: &str) -> OperatorAnswer {
    match text.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => OperatorAnswer::Yes,
        "n" | "no" => OperatorAnswer::No,
        _ => OperatorAnswer::Skip,
    }
}

// ------------------------------------------------------------ collection

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn check_to_detection(check: Check) -> Detection {
    match check {
        Check::Available(detail) => Detection::Detected(detail),
        Check::Missing(detail) => Detection::NotDetected(detail),
        Check::Failed(detail) => Detection::Failed(detail),
    }
}

fn fact(label: &str, detection: Detection) -> HostFact {
    HostFact {
        label: label.into(),
        detection,
    }
}

fn kvm_detection() -> Detection {
    let path = Path::new("/dev/kvm");
    if !path.exists() {
        return Detection::NotDetected("/dev/kvm does not exist".into());
    }
    // Opening the device node does not create a VM or change any state.
    match fs::OpenOptions::new().read(true).write(true).open(path) {
        Ok(_) => Detection::Detected("/dev/kvm present and accessible to this user".into()),
        Err(error) => Detection::Failed(format!("/dev/kvm present but not accessible: {error}")),
    }
}

fn display_detection() -> Detection {
    if !command_exists("hyprctl") {
        return Detection::NotDetected("hyprctl not found; display modes not read".into());
    }
    match run("hyprctl", &["monitors"]) {
        Ok(output) if output.status.success() => {
            let monitors = parse_hyprctl_monitors(&String::from_utf8_lossy(&output.stdout));
            if monitors.is_empty() {
                Detection::Failed("hyprctl listed no monitor modes".into())
            } else {
                Detection::Detected(monitors.join("; "))
            }
        }
        Ok(output) => Detection::Failed(format!("hyprctl exited with {}", output.status)),
        Err(error) => Detection::Failed(error),
    }
}

/// Reads Android's GLES renderer over ADB, requiring exactly one device.
fn android_renderer() -> (Result<String, String>, Option<String>) {
    let devices = match adb(&["devices"]) {
        Ok(output) => adb_devices_from_text(&String::from_utf8_lossy(&output.stdout)),
        Err(error) => return (Err(format!("ADB unavailable: {error}")), None),
    };
    match devices.len() {
        0 => {
            return (
                Err("No running Android instance with a ready ADB device".into()),
                None,
            )
        }
        1 => {}
        _ => {
            return (
                Err(format!(
                    "More than one ADB device ({}); cannot tell which one is the runtime",
                    devices.join(", ")
                )),
                None,
            )
        }
    }
    let gles = adb(&["shell", "dumpsys SurfaceFlinger"]).and_then(|output| {
        parse_surfaceflinger_gles(&String::from_utf8_lossy(&output.stdout))
            .ok_or_else(|| "SurfaceFlinger did not report a GLES line".to_owned())
    });
    let vulkan = adb(&["shell", "getprop", "ro.hardware.vulkan"])
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    (gles, vulkan)
}

/// Runs all automatic checks. Read-only: no installs, no runtime changes.
pub fn collect(runtime: &dyn Runtime) -> ValidationReport {
    let mut host = Vec::new();
    let cpuinfo = read("/proc/cpuinfo").unwrap_or_default();
    host.push(fact(
        "CPU",
        match parse_cpu_model(&cpuinfo) {
            Some(model) => Detection::Detected(format!(
                "{model} ({} logical CPUs)",
                count_logical_cpus(&cpuinfo)
            )),
            None => Detection::Failed("/proc/cpuinfo has no model name".into()),
        },
    ));
    host.push(fact(
        "Memory",
        match read("/proc/meminfo")
            .as_deref()
            .and_then(parse_mem_total_bytes)
        {
            Some(bytes) => {
                Detection::Detected(format!("{:.1} GiB total", bytes as f64 / 1_073_741_824.0))
            }
            None => Detection::Failed("MemTotal not readable".into()),
        },
    ));
    host.push(fact("KVM", kvm_detection()));
    host.push(fact(
        "binderfs (kernel)",
        if read("/proc/filesystems").is_some_and(|text| binderfs_supported(&text)) {
            Detection::Detected("binder filesystem supported by the kernel".into())
        } else {
            Detection::NotDetected("binder not listed in /proc/filesystems".into())
        },
    ));
    host.push(fact("Display modes", display_detection()));

    let mut nvidia = Check::Missing("not probed".into());
    let mut opengl = Check::Missing("not probed".into());
    let mut vulkan = Check::Missing("not probed".into());
    for (label, check) in inspect() {
        match label {
            "NVIDIA driver" => nvidia = check.clone(),
            "OpenGL renderer" => opengl = check.clone(),
            "Vulkan device" => vulkan = check.clone(),
            _ => {}
        }
        host.push(fact(label, check_to_detection(check)));
    }
    let health = runtime.health();
    host.push(fact(
        &format!("{} runtime", runtime.display_name()),
        if health.installed {
            Detection::Detected(health.detail.clone())
        } else {
            Detection::NotDetected(health.detail.clone())
        },
    ));

    let module = read("/proc/driver/nvidia/version");
    let (gles, vulkan_hal) = if health.running == Some(true) {
        android_renderer()
    } else {
        (
            Err(format!(
                "{} is not running: {}",
                runtime.display_name(),
                health.detail
            )),
            None,
        )
    };
    let statuses = [
        level1(&nvidia, module.as_deref()),
        level2(&opengl, &vulkan),
        level3(gles, vulkan_hal.as_deref()),
        level4_manual(),
        level5_manual(),
    ];
    let levels = statuses
        .into_iter()
        .zip(LEVEL_TITLES)
        .enumerate()
        .map(|(index, (status, title))| EvidenceLevel {
            level: index as u8 + 1,
            title,
            status,
        })
        .collect();
    ValidationReport {
        unix_seconds: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        runtime: runtime.id().into(),
        host,
        levels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_parsers_read_proc_and_hyprctl_formats() {
        let cpuinfo = "processor\t: 0\nmodel name\t: AMD Ryzen 5 8400F 6-Core Processor\n\nprocessor\t: 1\nmodel name\t: AMD Ryzen 5 8400F 6-Core Processor\n";
        assert_eq!(
            parse_cpu_model(cpuinfo).as_deref(),
            Some("AMD Ryzen 5 8400F 6-Core Processor")
        );
        assert_eq!(count_logical_cpus(cpuinfo), 2);
        assert_eq!(
            parse_mem_total_bytes("MemTotal:       16007772 kB\nMemFree: 1 kB\n"),
            Some(16_007_772 * 1024)
        );
        assert!(binderfs_supported("nodev\tsysfs\nnodev\tbinder\n"));
        assert!(!binderfs_supported("nodev\tbinderx\n"));
        let monitors = "Monitor HDMI-A-1 (ID 0):\n\t1920x1080@165.00301 at 0x0\n\tvrr: false\nMonitor DP-1 (ID 1):\n\t2560x1440@144.00000 at 1920x0\n";
        assert_eq!(
            parse_hyprctl_monitors(monitors),
            vec!["HDMI-A-1: 1920x1080@165.00301", "DP-1: 2560x1440@144.00000"]
        );
    }

    #[test]
    fn renderer_classification_never_mistakes_software_for_hardware() {
        let dumpsys = "Display 0 HWC layers:\nGLES: Google Inc., Android Emulator OpenGL ES Translator (Google SwiftShader), OpenGL ES 3.0\n";
        let gles = parse_surfaceflinger_gles(dumpsys).unwrap();
        assert_eq!(classify_renderer(&gles), RendererClass::Software);
        assert_eq!(
            classify_renderer(
                "NVIDIA Corporation, NVIDIA GeForce RTX 5060/PCIe/SSE2, OpenGL ES 3.2"
            ),
            RendererClass::Nvidia
        );
        assert_eq!(
            classify_renderer("Mesa, llvmpipe (LLVM 20, 256 bits), OpenGL ES 3.2"),
            RendererClass::Software
        );
        assert_eq!(
            classify_renderer("AMD, AMD Radeon 780M, OpenGL ES 3.2"),
            RendererClass::OtherHardware
        );
        assert_eq!(parse_surfaceflinger_gles("no renderer here\n"), None);
    }

    #[test]
    fn level1_needs_both_driver_query_and_kernel_module() {
        let ok = Check::Available("NVIDIA GeForce RTX 5060, 620.85.02".into());
        assert!(matches!(
            level1(
                &ok,
                Some("NVRM version: NVIDIA UNIX Open Kernel Module 620.85.02\n")
            ),
            LevelStatus::Verified(_)
        ));
        assert!(matches!(level1(&ok, None), LevelStatus::NotVerified(_)));
        assert!(matches!(
            level1(&Check::Failed("NVIDIA-SMI has failed".into()), None),
            LevelStatus::Failed(_)
        ));
    }

    #[test]
    fn level2_is_never_verified_by_enumeration_alone() {
        let gl = Check::Available("OpenGL renderer string: NVIDIA GeForce RTX 5060".into());
        let vk = Check::Available("NVIDIA GeForce RTX 5060 (discrete GPU)".into());
        let status = level2(&gl, &vk);
        let LevelStatus::NotVerified(detail) = status else {
            panic!("enumeration must not verify level 2: {status:?}");
        };
        assert!(detail.contains("no render test"));
        assert!(matches!(
            level2(&gl, &Check::Failed("vulkaninfo crashed".into())),
            LevelStatus::Failed(_)
        ));
    }

    #[test]
    fn level3_requires_an_nvidia_renderer_reported_by_android() {
        assert!(matches!(
            level3(Err("Waydroid is not running".into()), None),
            LevelStatus::NotVerified(_)
        ));
        assert!(matches!(
            level3(Ok("Google SwiftShader".into()), None),
            LevelStatus::Failed(_)
        ));
        let LevelStatus::Verified(detail) = level3(
            Ok("NVIDIA Corporation, NVIDIA GeForce RTX 5060, OpenGL ES 3.2".into()),
            Some("nvidia"),
        ) else {
            panic!("expected verified");
        };
        assert!(detail.contains("not a rendering test"));
        assert!(detail.contains("ro.hardware.vulkan=nvidia"));
    }

    fn sample_report() -> ValidationReport {
        ValidationReport {
            unix_seconds: 1_700_000_000,
            runtime: "waydroid".into(),
            host: vec![fact(
                "NVIDIA driver",
                Detection::Detected("NVIDIA GeForce RTX 5060, 620.85.02".into()),
            )],
            levels: [
                LevelStatus::Verified("driver loaded".into()),
                level2(
                    &Check::Available("NVIDIA".into()),
                    &Check::Available("NVIDIA".into()),
                ),
                LevelStatus::NotVerified("not running".into()),
                level4_manual(),
                level5_manual(),
            ]
            .into_iter()
            .zip(LEVEL_TITLES)
            .enumerate()
            .map(|(index, (status, title))| EvidenceLevel {
                level: index as u8 + 1,
                title,
                status,
            })
            .collect(),
        }
    }

    #[test]
    fn report_separates_detection_from_verification() {
        let text = sample_report().render();
        let detected = text.find("DETECTED HOST HARDWARE").unwrap();
        let levels = text.find("RUNTIME CAPABILITY EVIDENCE LEVELS").unwrap();
        assert!(detected < levels);
        // The GPU appears as detected, not verified, in the host section.
        let host_section = &text[detected..levels];
        assert!(host_section.contains("[DETECTED] NVIDIA driver"));
        assert!(!host_section.contains("VERIFIED"));
        assert!(text.contains("Level 2 [NOT VERIFIED]"));
        assert!(text.contains("Level 4 [MANUAL CHECK REQUIRED]"));
        assert!(text.contains("Level 5 [MANUAL CHECK REQUIRED]"));
        assert!(text.contains("Summary: 1 of 5 evidence levels verified."));
    }

    #[test]
    fn operator_answers_are_labelled_manual_and_skip_changes_nothing() {
        let mut report = sample_report();
        report.record_operator_answer(4, OperatorAnswer::Skip, "");
        assert!(matches!(
            report.levels[3].status,
            LevelStatus::ManualCheckRequired(_)
        ));
        report.record_operator_answer(4, OperatorAnswer::Yes, "one match, de_map");
        let text = report.render();
        assert!(text.contains("Level 4 [OPERATOR REPORTED (manual)]"));
        assert!(text.contains("Note: one match, de_map"));
        // Operator answers never count as verified.
        assert!(text.contains("Summary: 1 of 5 evidence levels verified."));
        report.record_operator_answer(4, OperatorAnswer::No, "");
        assert!(matches!(report.levels[3].status, LevelStatus::Failed(_)));
        assert_eq!(parse_operator_answer(" YES\n"), OperatorAnswer::Yes);
        assert_eq!(parse_operator_answer("n"), OperatorAnswer::No);
        assert_eq!(parse_operator_answer("maybe"), OperatorAnswer::Skip);
    }

    #[test]
    fn report_is_saved_with_timestamped_name() {
        let directory = std::env::temp_dir().join(format!(
            "suprabbys-validate-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = sample_report().save_in(&directory).unwrap();
        assert_eq!(path.file_name().unwrap(), "validate-1700000000.txt");
        assert!(fs::read_to_string(&path).unwrap().contains("Summary:"));
        fs::remove_dir_all(directory).unwrap();
    }
}
