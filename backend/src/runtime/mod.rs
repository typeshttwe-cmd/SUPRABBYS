//! Android runtimes behind one interface.
//!
//! SUPRABBYS manages an external Android runtime; it does not implement
//! Android. Each runtime (Waydroid today; a KVM-based Android Emulator
//! adapter is planned after hardware gate G0) implements [`Runtime`], and
//! callers obtain one through [`selected_runtime`] or [`runtime_by_id`]
//! instead of naming an adapter directly.
//!
//! Only adapters that exist are registered. There are no placeholder
//! runtimes: an unknown id is an error, not a stub that pretends to work.

pub mod waydroid;

use crate::android::{AndroidApp, Device};
use serde::Serialize;
use std::{env, path::Path};

pub use waydroid::WaydroidRuntime;

/// Runtime-neutral health summary. `None` means "unknown", never "no".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuntimeHealth {
    /// Registry id of the runtime, e.g. `waydroid`.
    pub runtime: String,
    /// The runtime's host tooling is present.
    pub installed: bool,
    /// One-time setup is done (Waydroid: `waydroid init` has run).
    pub configured: Option<bool>,
    /// An Android instance is currently running.
    pub running: Option<bool>,
    /// Human-readable state from the runtime's own status output.
    pub detail: String,
}

/// Operations every Android runtime adapter provides. All methods may block
/// (they run child processes); call them off UI threads.
pub trait Runtime: Send + Sync {
    /// Stable registry id, e.g. `waydroid`.
    fn id(&self) -> &'static str;
    /// Name for people, e.g. `Waydroid`.
    fn display_name(&self) -> &'static str;
    /// Cheap health query used for polling. Does not query ADB.
    fn health(&self) -> RuntimeHealth;
    /// Detailed status as labelled lines for the CLI `status` command.
    /// The second element is `true` when the Android instance is running.
    fn status_report(&self) -> (Vec<(String, String)>, bool);
    /// Starts an Android instance and returns once it is ready or start-up is
    /// known to be in progress. Never installs or initializes anything.
    fn start(&self) -> Result<String, String>;
    /// Stops the Android instance.
    fn stop(&self) -> Result<String, String>;
    /// Recent runtime log text.
    fn logs(&self) -> Result<String, String>;
    /// Installed Android applications as reported by the runtime.
    fn installed_apps(&self) -> Result<String, String>;

    /// The running instance as a ready ADB device, (re)connecting if needed.
    /// Fails when no instance is running.
    fn device(&self) -> Result<Device, String>;
    /// Installed applications, parsed.
    fn apps(&self) -> Result<Vec<AndroidApp>, String>;
    /// Installs or updates an APK from a host path.
    fn install_apk(&self, path: &Path) -> Result<String, String> {
        self.device()?.install_apk(path)
    }
    /// Starts an installed application.
    fn launch_app(&self, package: &str) -> Result<String, String> {
        self.device()?.launch(package)
    }
    /// Force-stops an application.
    fn stop_app(&self, package: &str) -> Result<String, String> {
        self.device()?.force_stop(package)
    }
    /// Removes an application and its data.
    fn uninstall_app(&self, package: &str) -> Result<String, String> {
        self.device()?.uninstall(package)
    }
    /// Shows the runtime's Android display window (the gaming surface).
    fn show_display(&self) -> Result<String, String>;
    /// Sets a runtime-level display/compositor property (Waydroid:
    /// `persist.waydroid.*` through `waydroid prop set`). An empty value
    /// clears it. Runtimes without such properties report it unsupported.
    fn set_runtime_property(&self, key: &str, _value: &str) -> Result<(), String> {
        Err(format!(
            "{} does not support the runtime property {key}",
            self.display_name()
        ))
    }
    /// Reads a runtime-level property; empty when unset.
    fn get_runtime_property(&self, key: &str) -> Result<String, String> {
        Err(format!(
            "{} does not support the runtime property {key}",
            self.display_name()
        ))
    }
}

/// Environment variable that selects the runtime by id.
pub const RUNTIME_ENV: &str = "SUPRABBYS_RUNTIME";
/// Runtime used when [`RUNTIME_ENV`] is unset or empty.
pub const DEFAULT_RUNTIME: &str = "waydroid";
/// Ids of every implemented runtime adapter.
pub const RUNTIME_IDS: &[&str] = &["waydroid"];

/// Returns the adapter for `id`, or an error listing the implemented ones.
pub fn runtime_by_id(id: &str) -> Result<Box<dyn Runtime>, String> {
    match id.trim().to_ascii_lowercase().as_str() {
        "waydroid" => Ok(Box::new(WaydroidRuntime::new())),
        other => Err(format!(
            "Unknown Android runtime '{other}'. Implemented runtimes: {}",
            RUNTIME_IDS.join(", ")
        )),
    }
}

/// The runtime named by `$SUPRABBYS_RUNTIME`, or [`DEFAULT_RUNTIME`].
pub fn selected_runtime() -> Result<Box<dyn Runtime>, String> {
    let requested = env::var(RUNTIME_ENV).ok();
    runtime_by_id(selected_runtime_id(requested.as_deref()))
}

fn selected_runtime_id(requested: Option<&str>) -> &str {
    requested
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or(DEFAULT_RUNTIME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_returns_only_implemented_runtimes() {
        for id in RUNTIME_IDS {
            assert_eq!(runtime_by_id(id).unwrap().id(), *id);
        }
        assert_eq!(runtime_by_id(" Waydroid ").unwrap().id(), "waydroid");
        let error = runtime_by_id("bluestacks").err().unwrap();
        assert!(error.contains("Unknown Android runtime"), "{error}");
        assert!(error.contains("waydroid"), "{error}");
    }

    #[test]
    fn selection_defaults_to_waydroid_only_when_unset_or_blank() {
        assert_eq!(selected_runtime_id(None), "waydroid");
        assert_eq!(selected_runtime_id(Some("  ")), "waydroid");
        assert_eq!(selected_runtime_id(Some("avd")), "avd");
    }
}
