//! SUPRABBYS backend library, shared by the `suprabbys` CLI and the Tauri
//! desktop launcher.
//!
//! Modules are re-exported at the crate root so that every public item keeps
//! its original path (`suprabbys_backend::runtime_status`, ...).

pub mod adb;
pub mod android;
pub mod benchmark;
pub mod cli;
pub mod diagnostics;
pub mod game;
pub mod gaming;
pub mod graphics;
pub mod input;
pub mod log;
pub mod metrics;
pub mod paths;
pub mod perf;
pub mod process;
pub mod profile;
pub mod resources;
pub mod runtime;
pub mod validate;
pub mod window;

pub use adb::{adb, adb_devices_from_text, android_info, install_apk};
pub use benchmark::append_benchmark;
pub use cli::{parse_args, BenchCapture, CliCommand, MAX_CAPTURE_SECONDS, USAGE};
pub use diagnostics::{
    inspect, inspect_details, parse_glx_renderer, parse_vulkan_devices, Check, Diagnostic,
};
pub use metrics::{
    collect_metrics, cpu_percent_from_samples, parse_nvidia_smi_csv, GpuSample, Metrics,
};
pub use process::{checked_output, command_exists, run};
pub use profile::{list_profiles, load_profile, profile_directory, save_profile, GameProfile};
pub use runtime::waydroid::{
    installed_android_apps, parse_runtime_status, runtime_status, session_log_path,
    start_waydroid_session, waydroid, waydroid_logs, waydroid_session_status, RuntimeStatus,
    SESSION_START_TIMEOUT, WAYDROID_NOT_INITIALIZED,
};
pub use runtime::{
    runtime_by_id, selected_runtime, Runtime, RuntimeHealth, WaydroidRuntime, DEFAULT_RUNTIME,
    RUNTIME_ENV, RUNTIME_IDS,
};
