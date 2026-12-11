//! Android Debug Bridge access: device listing, properties, APK install.

use crate::process::{checked_output, command_exists, run};
use std::{path::Path, process::Output};

pub fn adb(args: &[&str]) -> Result<Output, String> {
    if !command_exists("adb") {
        return Err("Android Debug Bridge is not installed (missing `adb` executable)".into());
    }
    checked_output(run("adb", args), "adb")
}

pub fn adb_devices_from_text(text: &str) -> Vec<String> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            (state == "device").then(|| serial.to_owned())
        })
        .collect()
}

pub fn android_info() -> Result<String, String> {
    let output = adb(&["shell", "getprop"])?;
    let props = String::from_utf8_lossy(&output.stdout);
    let wanted = [
        "ro.product.model",
        "ro.build.version.release",
        "ro.build.version.sdk",
        "ro.product.cpu.abi",
    ];
    let selected: Vec<&str> = props
        .lines()
        .filter(|line| wanted.iter().any(|key| line.contains(key)))
        .collect();
    if selected.is_empty() {
        Err("ADB responded, but Android properties were not returned".into())
    } else {
        Ok(selected.join("\n"))
    }
}

pub fn install_apk(path: &Path) -> Result<Output, String> {
    if !path.is_file() {
        return Err(format!(
            "APK file does not exist or is not a regular file: {}",
            path.display()
        ));
    }
    if !path
        .extension()
        .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("apk"))
    {
        return Err(format!("Expected an .apk file: {}", path.display()));
    }
    let path = path.to_string_lossy().into_owned();
    adb(&["install", &path])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_list_omits_offline_and_unauthorized_devices() {
        let output = "List of devices attached\nwaydroid device\nusb offline\nphone unauthorized\n";
        assert_eq!(
            adb_devices_from_text(output),
            vec![String::from("waydroid")]
        );
    }
}
