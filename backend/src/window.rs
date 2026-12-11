//! Gaming-window control on Hyprland.
//!
//! Wayland clients cannot place, pin or fullscreen *other* clients, so the
//! Android display window (Waydroid's own Wayland surface, which SUPRABBYS
//! does not re-encode or copy, to keep its latency and cost at zero) and the
//! SUPRABBYS toolbar window are arranged through Hyprland's IPC (`hyprctl`).
//!
//! Hyprland 0.57 uses Lua for dispatchers: `hyprctl dispatch <expr>` runs
//! `hl.dispatch(<expr>)` and answers `ok` even when the target window does
//! not exist (checked on this host). So every operation looks the window up
//! first and re-reads its state afterwards to confirm the change.

use crate::process::{command_exists, run_timeout};
use serde::{Deserialize, Serialize};
use std::{env, thread, time::Duration};

const HYPRCTL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRef {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub address: String,
    #[serde(default)]
    pub mapped: bool,
    #[serde(default)]
    pub at: [i32; 2],
    #[serde(default)]
    pub size: [i32; 2],
    #[serde(default)]
    pub workspace: Option<WorkspaceRef>,
    #[serde(default)]
    pub floating: bool,
    #[serde(default)]
    pub monitor: i64,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub initial_class: String,
    #[serde(default)]
    pub initial_title: String,
    #[serde(default)]
    pub pid: i64,
    #[serde(default)]
    pub pinned: bool,
    /// 0 none, 1 maximized, 2 fullscreen (Hyprland's numbering).
    #[serde(default)]
    pub fullscreen: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub id: i64,
    pub name: String,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub refresh_rate: f64,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub transform: i64,
}

fn one() -> f64 {
    1.0
}

impl Monitor {
    /// Size in logical (layout) pixels, the unit window geometry uses.
    pub fn logical_size(&self) -> (i32, i32) {
        let (w, h) = if self.transform % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        (
            (w as f64 / scale).round() as i32,
            (h as f64 / scale).round() as i32,
        )
    }
}

/// A rectangle in Hyprland layout coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Client {
    pub fn rect(&self) -> Rect {
        Rect {
            x: self.at[0],
            y: self.at[1],
            width: self.size[0],
            height: self.size[1],
        }
    }
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen == 2
    }
}

pub fn parse_clients(json: &str) -> Result<Vec<Client>, String> {
    serde_json::from_str(json).map_err(|e| format!("Unexpected `hyprctl clients -j` output: {e}"))
}

pub fn parse_monitors(json: &str) -> Result<Vec<Monitor>, String> {
    serde_json::from_str(json).map_err(|e| format!("Unexpected `hyprctl monitors -j` output: {e}"))
}

/// The Android display window. Waydroid's full-UI surface uses the Wayland
/// app id `Waydroid`; in multi-window mode each app is `waydroid.<package>`.
pub fn is_android_window(client: &Client) -> bool {
    let class = client.class.to_ascii_lowercase();
    let initial = client.initial_class.to_ascii_lowercase();
    client.mapped
        && (class == "waydroid"
            || initial == "waydroid"
            || class.starts_with("waydroid.")
            || initial.starts_with("waydroid."))
}

pub const TOOLBAR_TITLE: &str = "SUPRABBYS Toolbar";

pub fn find_android_window(clients: &[Client]) -> Option<&Client> {
    // Prefer the full-UI window over per-app windows.
    clients
        .iter()
        .filter(|c| is_android_window(c))
        .min_by_key(|c| {
            if c.class.eq_ignore_ascii_case("waydroid") {
                0
            } else {
                1
            }
        })
}

pub fn find_toolbar(clients: &[Client], pid: u32) -> Option<&Client> {
    clients
        .iter()
        .find(|c| c.mapped && c.title == TOOLBAR_TITLE && c.pid == pid as i64)
}

/// Placement of the game window and the toolbar on one monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub game: Rect,
    pub toolbar: Rect,
}

/// Lays out a windowed game area of the requested aspect ratio, as large as
/// fits (or exactly `requested` when given and it fits), with the toolbar
/// docked to its right edge. Both are centred on the monitor as one block,
/// inside `margin` pixels.
pub fn windowed_layout(
    monitor: (i32, i32, i32, i32),
    aspect: (u32, u32),
    requested: Option<(i32, i32)>,
    toolbar_width: i32,
    margin: i32,
) -> Result<Layout, String> {
    let (mx, my, mw, mh) = monitor;
    if aspect.0 == 0 || aspect.1 == 0 {
        return Err("Aspect ratio must be positive".into());
    }
    let avail_w = mw - 2 * margin - toolbar_width;
    let avail_h = mh - 2 * margin;
    if avail_w < 160 || avail_h < 120 {
        return Err("Monitor is too small for a windowed game area".into());
    }
    let (ax, ay) = (aspect.0 as i64, aspect.1 as i64);
    let fit = |w: i64, h: i64| -> (i32, i32) {
        // Largest w×h with w:h = ax:ay inside (w, h).
        if w * ay <= h * ax {
            (w as i32, (w * ay / ax) as i32)
        } else {
            ((h * ax / ay) as i32, h as i32)
        }
    };
    let (gw, gh) = match requested {
        Some((w, h)) if w > 0 && h > 0 && w <= avail_w && h <= avail_h => (w, h),
        Some((w, h)) if w > 0 && h > 0 => fit(avail_w.min(w) as i64, avail_h.min(h) as i64),
        _ => fit(avail_w as i64, avail_h as i64),
    };
    let block_w = gw + toolbar_width;
    let gx = mx + (mw - block_w) / 2;
    let gy = my + (mh - gh) / 2;
    Ok(Layout {
        game: Rect {
            x: gx,
            y: gy,
            width: gw,
            height: gh,
        },
        toolbar: Rect {
            x: gx + gw,
            y: gy,
            width: toolbar_width,
            height: gh,
        },
    })
}

/// The toolbar strip along the right edge of the monitor, used while the
/// game is fullscreen (the toolbar floats over it).
pub fn fullscreen_toolbar(monitor: (i32, i32, i32, i32), toolbar_width: i32, height: i32) -> Rect {
    let (mx, my, mw, mh) = monitor;
    let height = height.min(mh);
    Rect {
        x: mx + mw - toolbar_width,
        y: my + (mh - height) / 2,
        width: toolbar_width,
        height,
    }
}

/// A Lua string literal for an address taken from `hyprctl clients`.
fn window_selector(address: &str) -> Result<String, String> {
    let hex = address.strip_prefix("0x").unwrap_or(address);
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("Invalid window address {address:?}"));
    }
    Ok(format!("\"address:0x{hex}\""))
}

pub fn available() -> bool {
    env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && command_exists("hyprctl")
}

fn require() -> Result<(), String> {
    if available() {
        Ok(())
    } else {
        Err("Window control needs Hyprland (HYPRLAND_INSTANCE_SIGNATURE unset or hyprctl missing). Other compositors: arrange the Android window manually.".into())
    }
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    require()?;
    let output = run_timeout("hyprctl", args, HYPRCTL_TIMEOUT)?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "hyprctl {} failed: {}",
            args.first().unwrap_or(&""),
            text.trim()
        ));
    }
    Ok(text)
}

fn expect_ok(what: &str, text: String) -> Result<(), String> {
    if text.trim() == "ok" {
        Ok(())
    } else {
        Err(format!("Hyprland rejected {what}: {}", text.trim()))
    }
}

fn dispatch(expr: &str) -> Result<(), String> {
    expect_ok(expr, hyprctl(&["dispatch", expr])?)
}

pub fn clients() -> Result<Vec<Client>, String> {
    parse_clients(&hyprctl(&["-j", "clients"])?)
}

pub fn monitors() -> Result<Vec<Monitor>, String> {
    parse_monitors(&hyprctl(&["-j", "monitors"])?)
}

fn client_by_address(address: &str) -> Result<Client, String> {
    clients()?
        .into_iter()
        .find(|c| c.address == address)
        .ok_or_else(|| format!("Window {address} is gone"))
}

pub fn android_window() -> Result<Option<Client>, String> {
    Ok(find_android_window(&clients()?).cloned())
}

pub fn monitor_of(client: &Client) -> Result<Monitor, String> {
    monitors()?
        .into_iter()
        .find(|m| m.id == client.monitor)
        .ok_or_else(|| "The window's monitor was not found".into())
}

/// Re-reads the window until `check` holds (Hyprland applies some changes
/// asynchronously), failing with `what` otherwise.
fn confirm(address: &str, what: &str, check: impl Fn(&Client) -> bool) -> Result<Client, String> {
    for _ in 0..10 {
        let client = client_by_address(address)?;
        if check(&client) {
            return Ok(client);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "Hyprland accepted the request but the window did not change: {what}"
    ))
}

pub fn set_floating(address: &str, floating: bool) -> Result<(), String> {
    let current = client_by_address(address)?;
    if current.floating == floating {
        return Ok(());
    }
    let action = if floating { "set" } else { "unset" };
    dispatch(&format!(
        "hl.dsp.window.float({{ action = \"{action}\", window = {} }})",
        window_selector(address)?
    ))?;
    confirm(address, "floating", |c| c.floating == floating).map(|_| ())
}

pub fn set_fullscreen(address: &str, fullscreen: bool) -> Result<(), String> {
    let current = client_by_address(address)?;
    if current.is_fullscreen() == fullscreen {
        return Ok(());
    }
    dispatch(&format!(
        "hl.dsp.window.fullscreen({{ mode = \"fullscreen\", action = \"toggle\", window = {} }})",
        window_selector(address)?
    ))?;
    confirm(address, "fullscreen", |c| c.is_fullscreen() == fullscreen).map(|_| ())
}

pub fn set_pinned(address: &str, pinned: bool) -> Result<(), String> {
    let current = client_by_address(address)?;
    if current.pinned == pinned {
        return Ok(());
    }
    dispatch(&format!(
        "hl.dsp.window.pin({{ action = \"toggle\", window = {} }})",
        window_selector(address)?
    ))?;
    confirm(address, "pin", |c| c.pinned == pinned).map(|_| ())
}

/// Moves and resizes a floating window to `rect` (layout pixels).
pub fn place(address: &str, rect: Rect) -> Result<(), String> {
    set_floating(address, true)?;
    let selector = window_selector(address)?;
    dispatch(&format!(
        "hl.dsp.window.resize({{ x = {}, y = {}, window = {selector} }})",
        rect.width, rect.height
    ))?;
    dispatch(&format!(
        "hl.dsp.window.move({{ x = {}, y = {}, window = {selector} }})",
        rect.x, rect.y
    ))?;
    confirm(address, "position/size", |c| {
        (c.at[0] - rect.x).abs() <= 2
            && (c.at[1] - rect.y).abs() <= 2
            && (c.size[0] - rect.width).abs() <= 2
            && (c.size[1] - rect.height).abs() <= 2
    })
    .map(|_| ())
}

pub fn focus(address: &str) -> Result<(), String> {
    client_by_address(address)?;
    dispatch(&format!(
        "hl.dsp.focus({{ window = {} }})",
        window_selector(address)?
    ))
}

/// Address of the focused window, if any.
pub fn active_window_address() -> Result<Option<String>, String> {
    let text = hyprctl(&["-j", "activewindow"])?;
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    Ok(value
        .get("address")
        .and_then(|a| a.as_str())
        .map(str::to_owned))
}

/// Hyprland's device name for an input device name (lowercase, spaces to
/// dashes), as `hyprctl devices` lists it.
pub fn hyprland_device_name(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace(' ', "-")
}

/// Binds a touch device to one output for this Hyprland run, so touches
/// land on the monitor showing the Android window.
pub fn map_touch_device(device_name: &str, output: &str) -> Result<(), String> {
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let device = hyprland_device_name(device_name);
    if !ok(&device) || !ok(output) {
        return Err(format!(
            "Invalid device or output name: {device_name:?} / {output:?}"
        ));
    }
    let expr = format!("hl.device({{ name = \"{device}\", output = \"{output}\" }})");
    expect_ok("touch device output", hyprctl(&["eval", &expr])?)
}

/// Per-window tearing (`immediate`): frames are presented without waiting
/// for vblank when the compositor allows tearing. Lowers latency, may tear.
pub fn set_immediate(address: &str, on: bool) -> Result<(), String> {
    window_selector(address)?;
    let regex = format!("address:{address}");
    expect_ok(
        "setprop immediate",
        hyprctl(&["setprop", &regex, "immediate", if on { "1" } else { "0" }])?,
    )
}

pub fn get_immediate(address: &str) -> Result<bool, String> {
    window_selector(address)?;
    let regex = format!("address:{address}");
    Ok(hyprctl(&["getprop", &regex, "immediate"])?.trim() == "true")
}

/// Reads `general:allow_tearing` (runtime value).
pub fn tearing_allowed() -> Result<bool, String> {
    let text = hyprctl(&["getoption", "general:allow_tearing"])?;
    Ok(text
        .lines()
        .any(|l| l.trim() == "bool: true" || l.trim() == "int: 1"))
}

/// Sets `general:allow_tearing` for this Hyprland run only. It is not
/// written to the user's config and a config reload restores the configured
/// value.
pub fn set_tearing_allowed(on: bool) -> Result<(), String> {
    let expr = format!("hl.config({{ general = {{ allow_tearing = {on} }} }})");
    expect_ok("allow_tearing", hyprctl(&["eval", &expr])?)?;
    if tearing_allowed()? == on {
        Ok(())
    } else {
        Err("Hyprland did not apply general:allow_tearing".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENTS: &str = r#"[{"address":"0x5600aa","mapped":true,"hidden":false,"at":[0,0],"size":[1920,1080],
      "workspace":{"id":1,"name":"1"},"floating":false,"monitor":0,"class":"Waydroid","title":"Waydroid",
      "initialClass":"Waydroid","initialTitle":"Waydroid","pid":4242,"xwayland":false,"pinned":false,"fullscreen":2},
      {"address":"0x5600bb","mapped":true,"at":[1500,100],"size":[360,800],"workspace":{"id":1,"name":"1"},
      "floating":true,"monitor":0,"class":"suprabbys-desktop","title":"SUPRABBYS Toolbar","initialClass":"x",
      "initialTitle":"x","pid":77,"pinned":true,"fullscreen":0,"futureField":[1,2]}]"#;

    #[test]
    fn clients_parse_and_find_android_and_toolbar_windows() {
        let clients = parse_clients(CLIENTS).unwrap();
        let android = find_android_window(&clients).unwrap();
        assert_eq!(android.address, "0x5600aa");
        assert!(android.is_fullscreen());
        assert_eq!(find_toolbar(&clients, 77).unwrap().address, "0x5600bb");
        assert!(find_toolbar(&clients, 78).is_none());
    }

    #[test]
    fn per_app_waydroid_windows_count_but_full_ui_wins() {
        let mut clients = parse_clients(CLIENTS).unwrap();
        clients[0].class = "waydroid.com.axlebolt.standoff2".into();
        clients[0].initial_class = clients[0].class.clone();
        assert_eq!(find_android_window(&clients).unwrap().address, "0x5600aa");
        clients[1].class = "Waydroid".into();
        clients[1].initial_class = "Waydroid".into();
        assert_eq!(find_android_window(&clients).unwrap().address, "0x5600bb");
    }

    #[test]
    fn monitors_parse_with_logical_size() {
        let text = r#"[{"id":0,"name":"HDMI-A-1","width":3840,"height":2160,"refreshRate":165.003,"x":0,"y":0,"scale":2.0,"focused":true,"transform":0}]"#;
        let monitors = parse_monitors(text).unwrap();
        assert_eq!(monitors[0].logical_size(), (1920, 1080));
        let mut rotated = monitors[0].clone();
        rotated.transform = 1;
        assert_eq!(rotated.logical_size(), (1080, 1920));
    }

    #[test]
    fn windowed_layout_fits_aspect_and_docks_toolbar() {
        let layout = windowed_layout((0, 0, 1920, 1080), (16, 9), None, 64, 24).unwrap();
        // 1920 - 2*24 - 64 = 1808 wide is the limit: 1808 x 1017.
        assert_eq!((layout.game.width, layout.game.height), (1808, 1017));
        assert_eq!(layout.game.x, 24);
        assert_eq!(layout.toolbar.x, layout.game.x + layout.game.width);
        assert_eq!(layout.toolbar.height, layout.game.height);
        // Exact requested size when it fits.
        let exact =
            windowed_layout((0, 0, 1920, 1080), (16, 9), Some((1280, 720)), 64, 24).unwrap();
        assert_eq!((exact.game.width, exact.game.height), (1280, 720));
        assert_eq!(exact.game.x, (1920 - 1344) / 2);
        // 4:3 on a wide monitor is height-limited.
        let four_three = windowed_layout((1920, 0, 1920, 1080), (4, 3), None, 64, 24).unwrap();
        assert_eq!(
            (four_three.game.width, four_three.game.height),
            (1376, 1032)
        );
        assert!(four_three.game.x >= 1920);
        assert!(windowed_layout((0, 0, 200, 100), (16, 9), None, 64, 24).is_err());
    }

    #[test]
    fn fullscreen_toolbar_hugs_right_edge() {
        let r = fullscreen_toolbar((0, 0, 1920, 1080), 360, 700);
        assert_eq!(
            r,
            Rect {
                x: 1560,
                y: 190,
                width: 360,
                height: 700
            }
        );
    }

    #[test]
    fn device_names_follow_hyprland_convention() {
        assert_eq!(hyprland_device_name("SUPRABBYS Touch"), "suprabbys-touch");
    }

    #[test]
    fn selectors_reject_anything_but_hex_addresses() {
        assert_eq!(window_selector("0x5600aa").unwrap(), "\"address:0x5600aa\"");
        assert!(window_selector("0x56\" }) os.execute(\"x").is_err());
        assert!(window_selector("").is_err());
    }
}
