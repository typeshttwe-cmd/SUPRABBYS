//! Waydroid runtime adapter: status parsing, session lifecycle, logs and app
//! listing. Waydroid 1.6.3 behaviour is documented next to the code.

use super::{Runtime, RuntimeHealth};
use crate::adb::adb_devices_from_text;
use crate::android::{
    ensure_connected, parse_waydroid_app_list, validate_apk_path, waydroid_output_error,
    AndroidApp, Device,
};
use crate::log;
use crate::paths::state_directory;
use crate::process::{checked_output, command_exists, run, run_timeout};
use serde::Serialize;
use std::{
    env, fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuntimeStatus {
    pub installed: bool,
    /// `Some(false)` when Waydroid reports it has not been initialized
    /// (`waydroid init` never ran); `None` when the state is unknown.
    pub initialized: Option<bool>,
    pub session: Option<String>,
    /// Container IPv4 address reported by `waydroid status` while a session
    /// runs (read by Waydroid from its dnsmasq lease file).
    pub ip_address: Option<String>,
    pub container: Option<String>,
    pub adb_devices: Vec<String>,
    pub adb_error: Option<String>,
    pub detail: String,
}

pub fn waydroid(args: &[&str]) -> Result<Output, String> {
    if !command_exists("waydroid") {
        return Err("Waydroid is not installed (missing `waydroid` executable)".into());
    }
    checked_output(run("waydroid", args), "waydroid")
}

pub fn parse_runtime_status(
    text: &str,
    installed: bool,
    adb_devices: Vec<String>,
) -> RuntimeStatus {
    // Waydroid prints "Key:\tValue" lines. Match the exact key so that
    // "Session user:" can never be mistaken for "Session:".
    let field = |name: &str| {
        text.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == name).then(|| value.trim().to_owned())
        })
    };
    let session = field("Session");
    let container = field("Container");
    let ip_address = field("IP address")
        .filter(|value| value.parse::<Ipv4Addr>().is_ok())
        .filter(|_| is_running(session.as_deref()));
    let query_failed = text
        .lines()
        .find(|line| line.starts_with("Status query failed:"));
    let not_initialized = text
        .lines()
        .any(|line| line.trim_start().starts_with(WAYDROID_NOT_INITIALIZED));
    let initialized = if !installed || not_initialized {
        Some(false)
    } else if query_failed.is_some() || session.is_none() {
        None
    } else {
        Some(true)
    };
    let detail = if !installed {
        "Waydroid is not installed".into()
    } else if let Some(error) = query_failed {
        error.to_owned()
    } else if not_initialized {
        "Waydroid is installed but not initialized (run `sudo waydroid init` once to set up the Android image)".into()
    } else if session
        .as_deref()
        .is_some_and(|value| value.eq_ignore_ascii_case("running"))
    {
        "Android session is running".into()
    } else {
        "Android session is stopped or unavailable".into()
    };
    RuntimeStatus {
        installed,
        initialized,
        session,
        ip_address,
        container,
        adb_devices,
        adb_error: None,
        detail,
    }
}

/// Text Waydroid prints (with exit code 0) for every action, `status`
/// included, until `waydroid init` has run.
pub const WAYDROID_NOT_INITIALIZED: &str = "Waydroid is not initialized";

fn is_running(session: Option<&str>) -> bool {
    session.is_some_and(|value| value.eq_ignore_ascii_case("running"))
}

impl RuntimeStatus {
    pub fn session_running(&self) -> bool {
        is_running(self.session.as_deref())
    }
}

/// Runs `waydroid status` and returns its output, or a
/// "Status query failed: ..." line that `parse_runtime_status` understands.
fn waydroid_status_text(program: &str) -> String {
    match run(program, &["status"]) {
        Ok(output) if output.status.success() => format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Ok(output) => {
            let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if error.is_empty() {
                format!(
                    "Status query failed: waydroid exited with {}",
                    output.status
                )
            } else {
                format!("Status query failed: {error}")
            }
        }
        Err(error) => format!("Status query failed: {error}"),
    }
}

/// Waydroid state only, without querying ADB. Cheaper; used for polling.
pub fn waydroid_session_status() -> RuntimeStatus {
    let installed = command_exists("waydroid");
    let text = if installed {
        waydroid_status_text("waydroid")
    } else {
        String::new()
    };
    parse_runtime_status(&text, installed, Vec::new())
}

pub fn runtime_status() -> RuntimeStatus {
    let mut status = waydroid_session_status();
    attach_adb_devices(&mut status);
    status
}

/// Adds the ready ADB devices (or the ADB error) to a Waydroid status.
fn attach_adb_devices(status: &mut RuntimeStatus) {
    let (devices, adb_error) = if command_exists("adb") {
        match run("adb", &["devices"]) {
            Ok(output) if output.status.success() => (
                adb_devices_from_text(&String::from_utf8_lossy(&output.stdout)),
                None,
            ),
            Ok(output) => (
                Vec::new(),
                Some(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
            ),
            Err(error) => (Vec::new(), Some(error)),
        }
    } else {
        (Vec::new(), Some("ADB is not installed".into()))
    };
    status.adb_devices = devices;
    status.adb_error = adb_error.filter(|error| !error.is_empty());
}

/// The labelled lines the CLI `status` command prints for a Waydroid status.
pub fn status_lines(status: &RuntimeStatus) -> Vec<(String, String)> {
    let mut lines = vec![
        (
            "Waydroid".to_owned(),
            if status.installed {
                "installed"
            } else {
                "not installed"
            }
            .to_owned(),
        ),
        (
            "Initialized".to_owned(),
            match status.initialized {
                Some(true) => "yes",
                Some(false) => "no",
                None => "unknown",
            }
            .to_owned(),
        ),
        (
            "Session".to_owned(),
            status.session.as_deref().unwrap_or("unknown").to_owned(),
        ),
    ];
    if let Some(ip) = status.ip_address.as_deref() {
        lines.push(("Container IP".to_owned(), ip.to_owned()));
    }
    lines.push((
        "Container".to_owned(),
        status.container.as_deref().unwrap_or("unknown").to_owned(),
    ));
    lines.push((
        "ADB".to_owned(),
        if status.adb_devices.is_empty() {
            "no connected Android device".to_owned()
        } else {
            status.adb_devices.join(", ")
        },
    ));
    if let Some(error) = status.adb_error.as_deref() {
        lines.push(("ADB detail".to_owned(), error.to_owned()));
    }
    lines.push(("Health".to_owned(), status.detail.clone()));
    lines
}

/// Where the output of a SUPRABBYS-started `waydroid session start` goes:
/// `$XDG_STATE_HOME/suprabbys/waydroid-session.log` (or `~/.local/state/...`).
pub fn session_log_path() -> Result<PathBuf, String> {
    Ok(state_directory()?
        .join("suprabbys")
        .join("waydroid-session.log"))
}

/// How long `start_waydroid_session` waits for Waydroid to report RUNNING.
pub const SESSION_START_TIMEOUT: Duration = Duration::from_secs(30);

/// Starts a Waydroid session without blocking for its lifetime.
///
/// `waydroid session start` does not return while the session is alive: after
/// asking the container service to start, it runs a GLib main loop until the
/// session stops (Waydroid 1.6.3 `tools/actions/session_manager.py`). It also
/// stops the container on SIGINT/SIGTERM/SIGHUP. So the process is spawned
/// detached from our stdio, in its own process group (a Ctrl+C in the
/// terminal that launched SUPRABBYS does not reach it), with output appended
/// to `session_log_path()`. Readiness is then polled with `waydroid status`.
/// The session deliberately outlives SUPRABBYS, as with Waydroid's own
/// launchers; `waydroid session stop` ends it.
pub fn start_waydroid_session(timeout: Duration) -> Result<String, String> {
    if !command_exists("waydroid") {
        return Err("Waydroid is not installed (missing `waydroid` executable)".into());
    }
    start_session_with("waydroid", &session_log_path()?, timeout)
}

/// `start_waydroid_session` with the Waydroid program and log path supplied,
/// so tests can drive it with a fake `waydroid`.
fn start_session_with(
    waydroid: &str,
    log_path: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let status = || parse_runtime_status(&waydroid_status_text(waydroid), true, Vec::new());
    let before = status();
    if before.initialized == Some(false) {
        return Err(before.detail);
    }
    if before.session_running() {
        return Ok("Waydroid session is already running.".into());
    }

    if let Some(directory) = log_path.parent() {
        fs::create_dir_all(directory)
            .map_err(|error| format!("Could not create {}: {error}", directory.display()))?;
    }
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|error| format!("Could not open {}: {error}", log_path.display()))?;
    let start_offset = log.metadata().map(|meta| meta.len()).unwrap_or(0);

    let mut command = Command::new(waydroid);
    command
        .args(["session", "start"])
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not run waydroid session start: {error}"))?;
    let pid = child.id();

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                // The starter exited: either another starter won a race and
                // the session is up, or the start failed.
                if status().session_running() {
                    return Ok("Waydroid session is running.".into());
                }
                let output = read_log_since(log_path, start_offset);
                return Err(format!(
                    "waydroid session start exited ({exit}) before the session became ready.{}",
                    if output.is_empty() {
                        String::new()
                    } else {
                        format!("\n{output}")
                    }
                ));
            }
            Ok(None) => {}
            Err(error) => return Err(format!("Could not check waydroid session start: {error}")),
        }
        if status().session_running() {
            reap_in_background(child);
            return Ok(format!(
                "Waydroid session started (pid {pid}). Session output: {}",
                log_path.display()
            ));
        }
        if Instant::now() >= deadline {
            reap_in_background(child);
            return Ok(format!(
                "Waydroid session start is still in progress after {}s (pid {pid}). Refresh the status shortly; output: {}",
                timeout.as_secs(),
                log_path.display()
            ));
        }
        thread::sleep(Duration::from_millis(750));
    }
}

/// Waits for a long-lived child on a helper thread so it never lingers as a
/// zombie in the desktop process. When the CLI exits first, init adopts it.
fn reap_in_background(mut child: Child) {
    thread::spawn(move || {
        let _ = child.wait();
    });
}

/// The last lines written to the session log after `offset`.
fn read_log_since(path: &Path, offset: u64) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let start = usize::try_from(offset).unwrap_or(0).min(bytes.len());
    let text = String::from_utf8_lossy(&bytes[start..]);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

pub fn waydroid_logs() -> Result<Output, String> {
    let log_path = env::var_os("SUPRABBYS_WAYDROID_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/waydroid/waydroid.log"));
    if !log_path.is_file() {
        return Err(format!(
            "Waydroid log file was not found at {}",
            log_path.display()
        ));
    }
    let path = log_path.to_string_lossy().into_owned();
    let output = run("tail", &["-n", "100", &path])?;
    checked_output(Ok(output), "tail")
}

pub fn installed_android_apps() -> Result<String, String> {
    let output = waydroid(&["app", "list"])?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// [`Runtime`] adapter for Waydroid (LXC container sharing the host kernel).
pub struct WaydroidRuntime {
    program: String,
    session_log: Option<PathBuf>,
}

impl Default for WaydroidRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl WaydroidRuntime {
    /// Uses the `waydroid` executable from `PATH` and the default session log.
    pub fn new() -> Self {
        Self {
            program: "waydroid".into(),
            session_log: None,
        }
    }

    /// Uses a specific `waydroid` program and session log (tests use a fake).
    #[cfg(test)]
    fn with_program(program: &Path, session_log: PathBuf) -> Self {
        Self {
            program: program.to_string_lossy().into_owned(),
            session_log: Some(session_log),
        }
    }

    fn program_available(&self) -> bool {
        if self.program.contains('/') {
            Path::new(&self.program).is_file()
        } else {
            command_exists(&self.program)
        }
    }

    fn require_installed(&self) -> Result<(), String> {
        if self.program_available() {
            Ok(())
        } else {
            Err("Waydroid is not installed (missing `waydroid` executable)".into())
        }
    }

    /// Runs `waydroid <args>` with a deadline and treats Waydroid's
    /// exit-0 error lines as failures.
    fn waydroid_checked(&self, args: &[&str], timeout: Duration) -> Result<String, String> {
        self.require_installed()?;
        let output = checked_output(run_timeout(&self.program, args, timeout), "waydroid")?;
        let text = process_text(&output);
        match waydroid_output_error(&text) {
            Some(error) => Err(format!("waydroid {}: {error}", args.join(" "))),
            None => Ok(text),
        }
    }

    /// App and prop commands start a *foreground* session when none runs
    /// (`maybeLaunchLater`), which would block indefinitely. Require a
    /// running session first.
    fn require_running(&self) -> Result<RuntimeStatus, String> {
        self.require_installed()?;
        let status = self.session_status();
        if status.initialized == Some(false) {
            return Err(status.detail);
        }
        if !status.session_running() {
            return Err("The Android session is not running. Start Android first.".into());
        }
        Ok(status)
    }

    /// Sets an Android property through Waydroid's platform service
    /// (`waydroid prop set`, no root). Used for documented
    /// `persist.waydroid.*` options.
    pub fn set_prop(&self, key: &str, value: &str) -> Result<(), String> {
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        {
            return Err(format!("Invalid property name: {key:?}"));
        }
        self.require_running()?;
        self.waydroid_checked(&["prop", "set", key, value], Duration::from_secs(20))?;
        Ok(())
    }

    pub fn get_prop(&self, key: &str) -> Result<String, String> {
        self.require_running()?;
        Ok(self
            .waydroid_checked(&["prop", "get", key], Duration::from_secs(20))?
            .trim()
            .to_owned())
    }

    fn session_status(&self) -> RuntimeStatus {
        let installed = self.program_available();
        let text = if installed {
            waydroid_status_text(&self.program)
        } else {
            String::new()
        };
        parse_runtime_status(&text, installed, Vec::new())
    }
}

/// Text of a successful child process: stdout followed by stderr.
fn process_text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

impl Runtime for WaydroidRuntime {
    fn id(&self) -> &'static str {
        "waydroid"
    }

    fn display_name(&self) -> &'static str {
        "Waydroid"
    }

    fn health(&self) -> RuntimeHealth {
        let status = self.session_status();
        RuntimeHealth {
            runtime: self.id().into(),
            installed: status.installed,
            configured: status.initialized,
            running: status.session.is_some().then(|| status.session_running()),
            detail: status.detail,
        }
    }

    fn status_report(&self) -> (Vec<(String, String)>, bool) {
        let mut status = self.session_status();
        attach_adb_devices(&mut status);
        let running = status.installed && status.session_running();
        (status_lines(&status), running)
    }

    fn start(&self) -> Result<String, String> {
        self.require_installed()?;
        let log = match &self.session_log {
            Some(path) => path.clone(),
            None => session_log_path()?,
        };
        start_session_with(&self.program, &log, SESSION_START_TIMEOUT)
    }

    fn stop(&self) -> Result<String, String> {
        self.require_installed()?;
        let output = checked_output(run(&self.program, &["session", "stop"]), "waydroid")?;
        let text = process_text(&output);
        let text = text.trim();
        Ok(if text.is_empty() {
            "Waydroid session stopped.".into()
        } else {
            format!("Waydroid session stopped.\n{text}")
        })
    }

    fn logs(&self) -> Result<String, String> {
        waydroid_logs().map(|output| process_text(&output))
    }

    fn installed_apps(&self) -> Result<String, String> {
        self.require_installed()?;
        let output = checked_output(run(&self.program, &["app", "list"]), "waydroid")?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn device(&self) -> Result<Device, String> {
        let status = self.require_running()?;
        let ip = status.ip_address.ok_or(
            "Waydroid is running but reports no container IP address yet (network still starting?)",
        )?;
        ensure_connected(&format!("{ip}:5555"))
    }

    fn apps(&self) -> Result<Vec<AndroidApp>, String> {
        self.require_running()?;
        let text = self.waydroid_checked(&["app", "list"], Duration::from_secs(30))?;
        Ok(parse_waydroid_app_list(&text))
    }

    /// `waydroid app install` copies the APK into the user's Waydroid data
    /// directory and installs it through the platform service: no ADB needed.
    fn install_apk(&self, path: &Path) -> Result<String, String> {
        validate_apk_path(path)?;
        self.require_running()?;
        let path_text = path.to_string_lossy().into_owned();
        let result = self
            .waydroid_checked(&["app", "install", &path_text], Duration::from_secs(600))
            .map(|_| format!("Installed {}.", path.display()));
        log::logged("runtime", &format!("install {}", path.display()), result)
    }

    fn launch_app(&self, package: &str) -> Result<String, String> {
        if !crate::perf::valid_package_name(package) {
            return Err(format!("Invalid Android package name: {package:?}"));
        }
        self.require_running()?;
        let result = self
            .waydroid_checked(&["app", "launch", package], Duration::from_secs(30))
            .map(|_| format!("Launched {package}."));
        log::logged("runtime", &format!("launch {package}"), result)
    }

    fn uninstall_app(&self, package: &str) -> Result<String, String> {
        if !crate::perf::valid_package_name(package) {
            return Err(format!("Invalid Android package name: {package:?}"));
        }
        self.require_running()?;
        let result = self
            .waydroid_checked(&["app", "remove", package], Duration::from_secs(120))
            .map(|_| format!("Uninstalled {package}."));
        log::logged("runtime", &format!("uninstall {package}"), result)
    }

    fn set_runtime_property(&self, key: &str, value: &str) -> Result<(), String> {
        log::logged(
            "runtime",
            &format!("prop set {key}={value}"),
            self.set_prop(key, value),
        )
    }

    fn get_runtime_property(&self, key: &str) -> Result<String, String> {
        self.get_prop(key)
    }

    fn show_display(&self) -> Result<String, String> {
        self.require_running()?;
        let result = self
            .waydroid_checked(&["show-full-ui"], Duration::from_secs(20))
            .map(|_| "Android display window shown.".to_owned());
        log::logged("runtime", "show-full-ui", result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_waydroid_status_without_inventing_running_state() {
        let status = parse_runtime_status(
            "Session: RUNNING\nContainer: RUNNING\n",
            true,
            vec!["waydroid".into()],
        );
        assert_eq!(status.session.as_deref(), Some("RUNNING"));
        assert_eq!(status.detail, "Android session is running");
        let stopped =
            parse_runtime_status("Session: STOPPED\nContainer: STOPPED\n", true, Vec::new());
        assert_eq!(stopped.detail, "Android session is stopped or unavailable");
    }

    // ---- Waydroid status (fixtures are verbatim Waydroid 1.6.3 output) ----

    #[test]
    fn waydroid_not_initialized_is_reported_accurately() {
        let status = parse_runtime_status(
            "Waydroid is not initialized, run \"waydroid init\"\n",
            true,
            Vec::new(),
        );
        assert_eq!(status.initialized, Some(false));
        assert_eq!(status.session, None);
        assert!(!status.session_running());
        assert!(
            status.detail.contains("not initialized"),
            "{}",
            status.detail
        );
        assert!(!status.detail.contains("stopped or unavailable"));
    }

    #[test]
    fn waydroid_running_output_yields_session_container_and_ip() {
        let text = "Session:\tRUNNING\nContainer:\tRUNNING\nVendor type:\tMAINLINE\nIP address:\t192.168.240.112\nSession user:\tteo(1000)\nWayland display:\twayland-1\n";
        let status = parse_runtime_status(text, true, Vec::new());
        assert_eq!(status.initialized, Some(true));
        assert_eq!(status.session.as_deref(), Some("RUNNING"));
        assert_eq!(status.container.as_deref(), Some("RUNNING"));
        assert_eq!(status.ip_address.as_deref(), Some("192.168.240.112"));
        assert_eq!(status.detail, "Android session is running");
    }

    #[test]
    fn session_user_line_is_not_read_as_session_state() {
        // Older parser used starts_with("Session"), which matched this line.
        let status = parse_runtime_status("Session user:\tteo(1000)\n", true, Vec::new());
        assert_eq!(status.session, None);
        assert_eq!(status.initialized, None);
    }

    #[test]
    fn waydroid_stopped_and_unknown_ip_have_no_address() {
        let stopped = parse_runtime_status(
            "Session:\tSTOPPED\nVendor type:\tMAINLINE\n",
            true,
            Vec::new(),
        );
        assert_eq!(stopped.initialized, Some(true));
        assert_eq!(stopped.ip_address, None);
        assert_eq!(stopped.detail, "Android session is stopped or unavailable");
        let unknown = parse_runtime_status(
            "Session:\tRUNNING\nContainer:\tRUNNING\nIP address:\tUNKNOWN\n",
            true,
            Vec::new(),
        );
        assert_eq!(unknown.ip_address, None);
        let malformed = parse_runtime_status(
            "Session:\tRUNNING\nIP address:\t1.2.3.4; rm -rf /\n",
            true,
            Vec::new(),
        );
        assert_eq!(malformed.ip_address, None);
    }

    #[test]
    fn failed_or_missing_waydroid_leaves_initialization_unknown_or_false() {
        let failed = parse_runtime_status("Status query failed: dbus error\n", true, Vec::new());
        assert_eq!(failed.initialized, None);
        assert_eq!(failed.detail, "Status query failed: dbus error");
        let missing = parse_runtime_status("", false, Vec::new());
        assert_eq!(missing.initialized, Some(false));
        assert_eq!(missing.detail, "Waydroid is not installed");
    }

    // ---- Session start (driven by a fake `waydroid` shell script) ----

    /// Creates a temp dir holding an executable fake `waydroid`. `mode`:
    /// - "ok": `session start` marks the session RUNNING, then blocks (like
    ///   the real one) until the test directory is removed.
    /// - "fail": prints Waydroid's container error and exits 0, as 1.6.3 does.
    /// - "hang": blocks without the session ever becoming RUNNING.
    /// - "uninit": every action prints the not-initialized message.
    fn fake_waydroid(mode: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!(
            "suprabbys-fake-waydroid-{mode}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let script = format!(
            r#"#!/bin/sh
dir="$(dirname "$0")"
mode="{mode}"
if [ "$mode" = uninit ]; then echo 'Waydroid is not initialized, run "waydroid init"'; exit 0; fi
case "$1" in
  status)
    if [ -f "$dir/running" ]; then printf 'Session:\tRUNNING\nContainer:\tRUNNING\nVendor type:\tMAINLINE\nIP address:\t192.168.240.112\n'
    else printf 'Session:\tSTOPPED\nVendor type:\tMAINLINE\n'; fi ;;
  session)
    awk '{{print $5}}' /proc/$$/stat > "$dir/pgid"; echo $$ > "$dir/pid"
    case "$mode" in
      ok) touch "$dir/running"; echo "session started"; while [ -d "$dir" ]; do sleep 0.1; done ;;
      fail) echo "[12:00:00] WayDroid container is not listening" >&2; exit 0 ;;
      hang) while [ -d "$dir" ]; do sleep 0.1; done ;;
    esac ;;
esac
"#
        );
        let path = dir.join("waydroid");
        fs::write(&path, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    fn own_pgid() -> String {
        fs::read_to_string("/proc/self/stat")
            .unwrap()
            .rsplit(')')
            .next()
            .unwrap()
            .split_whitespace()
            .nth(2)
            .unwrap()
            .to_owned()
    }

    #[test]
    fn session_start_returns_once_running_without_waiting_for_exit() {
        let dir = fake_waydroid("ok");
        let started = Instant::now();
        let result = start_session_with(
            dir.join("waydroid").to_str().unwrap(),
            &dir.join("session.log"),
            Duration::from_secs(10),
        );
        let elapsed = started.elapsed();
        let message = result.unwrap();
        assert!(
            message.starts_with("Waydroid session started (pid "),
            "{message}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "returned after {elapsed:?}"
        );
        // Still alive (blocking, like the real session) and in its own process group.
        let pid = fs::read_to_string(dir.join("pid"))
            .unwrap()
            .trim()
            .to_owned();
        let pgid = fs::read_to_string(dir.join("pgid"))
            .unwrap()
            .trim()
            .to_owned();
        assert!(Path::new(&format!("/proc/{pid}")).exists());
        assert_eq!(pgid, pid, "starter should lead its own process group");
        assert_ne!(pgid, own_pgid());
        assert!(fs::read_to_string(dir.join("session.log"))
            .unwrap()
            .contains("session started"));
        fs::remove_dir_all(&dir).unwrap(); // lets the fake session exit
    }

    #[test]
    fn session_start_reports_early_exit_with_waydroid_output() {
        let dir = fake_waydroid("fail");
        let error = start_session_with(
            dir.join("waydroid").to_str().unwrap(),
            &dir.join("session.log"),
            Duration::from_secs(10),
        )
        .unwrap_err();
        assert!(error.contains("exited"), "{error}");
        assert!(
            error.contains("WayDroid container is not listening"),
            "{error}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn session_start_times_out_without_blocking_forever() {
        let dir = fake_waydroid("hang");
        let started = Instant::now();
        let message = start_session_with(
            dir.join("waydroid").to_str().unwrap(),
            &dir.join("session.log"),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(message.contains("still in progress"), "{message}");
        assert!(started.elapsed() < Duration::from_secs(6));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn session_start_refuses_uninitialized_waydroid_without_spawning() {
        let dir = fake_waydroid("uninit");
        let error = start_session_with(
            dir.join("waydroid").to_str().unwrap(),
            &dir.join("session.log"),
            Duration::from_secs(5),
        )
        .unwrap_err();
        assert!(error.contains("not initialized"), "{error}");
        assert!(
            !dir.join("pid").exists(),
            "session start must not be attempted"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    // ---- Runtime trait (driven by the fake `waydroid`) ----

    #[test]
    fn runtime_trait_reports_uninitialized_waydroid_and_refuses_start() {
        let dir = fake_waydroid("uninit");
        let runtime = WaydroidRuntime::with_program(&dir.join("waydroid"), dir.join("s.log"));
        let health = runtime.health();
        assert_eq!(health.runtime, "waydroid");
        assert!(health.installed);
        assert_eq!(health.configured, Some(false));
        assert_eq!(health.running, None);
        assert!(runtime.start().unwrap_err().contains("not initialized"));
        assert!(!dir.join("pid").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn runtime_trait_starts_and_reports_running_session() {
        let dir = fake_waydroid("ok");
        let runtime = WaydroidRuntime::with_program(&dir.join("waydroid"), dir.join("s.log"));
        assert_eq!(runtime.health().running, Some(false));
        assert!(runtime
            .start()
            .unwrap()
            .starts_with("Waydroid session started"));
        let health = runtime.health();
        assert_eq!(health.configured, Some(true));
        assert_eq!(health.running, Some(true));
        let (lines, running) = runtime.status_report();
        assert!(running);
        assert!(lines.contains(&("Session".into(), "RUNNING".into())));
        assert!(lines.contains(&("Container IP".into(), "192.168.240.112".into())));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn runtime_trait_reports_missing_waydroid_without_running_it() {
        let runtime = WaydroidRuntime::with_program(
            Path::new("/nonexistent/suprabbys/waydroid"),
            PathBuf::from("/nonexistent/s.log"),
        );
        let health = runtime.health();
        assert!(!health.installed);
        assert_eq!(health.running, None);
        assert!(runtime.start().unwrap_err().contains("not installed"));
        assert!(runtime.stop().unwrap_err().contains("not installed"));
        let (lines, running) = runtime.status_report();
        assert!(!running);
        assert_eq!(lines[0], ("Waydroid".into(), "not installed".into()));
    }

    #[test]
    fn status_lines_match_cli_format_and_hide_absent_fields() {
        let status = parse_runtime_status("Session:\tSTOPPED\n", true, Vec::new());
        let keys: Vec<String> = status_lines(&status).into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            keys,
            [
                "Waydroid",
                "Initialized",
                "Session",
                "Container",
                "ADB",
                "Health"
            ]
        );
    }
}
