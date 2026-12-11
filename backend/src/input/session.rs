//! A live key-mapping session.
//!
//! Two threads:
//! * the **input loop** polls the physical keyboards and mice. Released, it
//!   only watches for the capture toggle (events still reach the desktop).
//!   Captured, it grabs every keyboard and mouse exclusively, maps bound keys
//!   and mouse motion to touches on the virtual touchscreen and re-emits
//!   unbound keys through the virtual keyboard;
//! * the **supervisor** reads the Android window's geometry and focus from
//!   Hyprland twice a second and releases the capture when that window
//!   loses focus or disappears, so input can never stay trapped.
//!
//! Dropping the session (or [`InputSession::stop`]) releases every grab and
//! destroys the virtual devices; the kernel also drops grabs when the
//! process exits, whatever the cause.

use super::evdev::{
    list_devices, Device, DeviceKind, InputEvent, EV_KEY, EV_REL, EV_SYN, REL_WHEEL, REL_X, REL_Y,
    SYN_REPORT,
};
use super::keymap::{KeyMap, Mapper, TouchOp};
use super::keys::{self, WHEEL_DOWN, WHEEL_UP};
use super::uinput::{PassthroughKeyboard, TouchScreen, TOUCH_NAME};
use crate::log;
use crate::window::{self, Rect};
use serde::Serialize;
use std::{
    os::fd::RawFd,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Where the Android display is, in Hyprland layout pixels, and on which
/// monitor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Geometry {
    pub window_address: String,
    pub window: Rect,
    pub monitor_name: String,
    /// Monitor origin and size in layout pixels.
    pub monitor: Rect,
    /// Monitor scale (physical / layout).
    pub scale: f64,
    pub focused: bool,
}

impl Geometry {
    /// Android-normalised point → monitor-normalised point.
    pub fn to_monitor(&self, x: f64, y: f64) -> (f64, f64) {
        let gx = self.window.x as f64 + x * self.window.width as f64;
        let gy = self.window.y as f64 + y * self.window.height as f64;
        (
            ((gx - self.monitor.x as f64) / self.monitor.width.max(1) as f64).clamp(0.0, 1.0),
            ((gy - self.monitor.y as f64) / self.monitor.height.max(1) as f64).clamp(0.0, 1.0),
        )
    }

    /// The Android window's size in physical pixels (mouse-look scale).
    pub fn window_physical(&self) -> (u32, u32) {
        (
            (self.window.width as f64 * self.scale).round().max(1.0) as u32,
            (self.window.height as f64 * self.scale).round().max(1.0) as u32,
        )
    }

    pub fn monitor_physical(&self) -> (u32, u32) {
        (
            (self.monitor.width as f64 * self.scale).round().max(2.0) as u32,
            (self.monitor.height as f64 * self.scale).round().max(2.0) as u32,
        )
    }
}

/// Reads the Android window geometry and focus from Hyprland.
pub fn read_geometry() -> Result<Option<Geometry>, String> {
    let Some(client) = window::android_window()? else {
        return Ok(None);
    };
    let monitor = window::monitor_of(&client)?;
    let (w, h) = monitor.logical_size();
    let focused = window::active_window_address()?.as_deref() == Some(client.address.as_str());
    Ok(Some(Geometry {
        window_address: client.address.clone(),
        window: client.rect(),
        monitor_name: monitor.name.clone(),
        monitor: Rect {
            x: monitor.x,
            y: monitor.y,
            width: w,
            height: h,
        },
        scale: if monitor.scale > 0.0 {
            monitor.scale
        } else {
            1.0
        },
        focused,
    }))
}

/// Maps a batch of Android-space touch operations to monitor space.
pub fn transform_ops(ops: &[TouchOp], geometry: &Geometry) -> Vec<TouchOp> {
    ops.iter()
        .map(|op| match *op {
            TouchOp::Down { slot, x, y } => {
                let (x, y) = geometry.to_monitor(x, y);
                TouchOp::Down { slot, x, y }
            }
            TouchOp::Move { slot, x, y } => {
                let (x, y) = geometry.to_monitor(x, y);
                TouchOp::Move { slot, x, y }
            }
            up => up,
        })
        .collect()
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct InputStatus {
    pub running: bool,
    pub captured: bool,
    pub keyboards: Vec<String>,
    pub mice: Vec<String>,
    pub android_window: bool,
    pub android_focused: bool,
    pub active_touches: usize,
    pub touch_frames: u64,
    pub toggle_key: String,
    pub last_error: Option<String>,
    pub last_event: Option<String>,
}

enum Command {
    Capture,
    Release,
    SetKeyMap(KeyMap),
}

pub struct InputSession {
    status: Arc<Mutex<InputStatus>>,
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl InputSession {
    /// Opens devices and creates the virtual touchscreen for the monitor
    /// showing the Android window. Does not capture anything yet.
    pub fn start(map: KeyMap) -> Result<Self, String> {
        map.validate()?;
        let geometry =
            read_geometry()?.ok_or("No Android window is open. Show the Android display first.")?;
        let (mw, mh) = geometry.monitor_physical();
        let touch = TouchScreen::create(mw, mh)?;
        // Touches must land on the monitor that shows Android.
        if let Err(e) = window::map_touch_device(TOUCH_NAME, &geometry.monitor_name) {
            log::warn(
                "input",
                &format!(
                    "could not bind the touchscreen to {}: {e}",
                    geometry.monitor_name
                ),
            );
        }
        let keyboard = PassthroughKeyboard::create()?;
        let mut devices = Vec::new();
        for info in list_devices()? {
            if info.kind == DeviceKind::Other {
                continue;
            }
            match Device::open(info) {
                Ok(device) => devices.push(device),
                Err(e) => log::warn("input", &e),
            }
        }
        if !devices.iter().any(|d| d.info.kind == DeviceKind::Keyboard) {
            return Err("No readable keyboard found (is your user in the `input` group?)".into());
        }
        let status = Arc::new(Mutex::new(InputStatus {
            running: true,
            keyboards: names(&devices, DeviceKind::Keyboard),
            mice: names(&devices, DeviceKind::Mouse),
            android_window: true,
            android_focused: geometry.focused,
            toggle_key: map.toggle_key.clone(),
            ..Default::default()
        }));
        let shared_geometry = Arc::new(Mutex::new(Some(geometry)));
        let stop = Arc::new(AtomicBool::new(false));
        let (commands, receiver) = mpsc::channel();

        let mut threads = Vec::new();
        {
            let (status, geometry, stop, commands) = (
                status.clone(),
                shared_geometry.clone(),
                stop.clone(),
                commands.clone(),
            );
            threads.push(thread::spawn(move || {
                supervise(status, geometry, stop, commands)
            }));
        }
        {
            let (status, geometry, stop) = (status.clone(), shared_geometry, stop.clone());
            let mut state = LoopState {
                devices,
                touch,
                keyboard,
                mapper: None,
                map,
                captured: false,
                motion: (0, 0),
                status,
                geometry,
            };
            threads.push(thread::spawn(move || state.run(receiver, stop)));
        }
        log::info("input", "key-mapping session started");
        Ok(Self {
            status,
            commands,
            stop,
            threads,
        })
    }

    pub fn status(&self) -> InputStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn capture(&self) -> Result<(), String> {
        self.commands
            .send(Command::Capture)
            .map_err(|_| "Input session stopped".to_owned())
    }

    pub fn release(&self) -> Result<(), String> {
        self.commands
            .send(Command::Release)
            .map_err(|_| "Input session stopped".to_owned())
    }

    pub fn set_keymap(&self, map: KeyMap) -> Result<(), String> {
        map.validate()?;
        self.commands
            .send(Command::SetKeyMap(map))
            .map_err(|_| "Input session stopped".to_owned())
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
        log::info("input", "key-mapping session stopped");
    }
}

impl Drop for InputSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn names(devices: &[Device], kind: DeviceKind) -> Vec<String> {
    devices
        .iter()
        .filter(|d| d.info.kind == kind)
        .map(|d| d.info.name.clone())
        .collect()
}

fn set_error(status: &Mutex<InputStatus>, error: impl Into<String>) {
    let error = error.into();
    log::warn("input", &error);
    if let Ok(mut s) = status.lock() {
        s.last_error = Some(error);
    }
}

fn supervise(
    status: Arc<Mutex<InputStatus>>,
    geometry: Arc<Mutex<Option<Geometry>>>,
    stop: Arc<AtomicBool>,
    commands: Sender<Command>,
) {
    let mut next = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_millis(500);
            let read = read_geometry();
            let captured = status.lock().map(|s| s.captured).unwrap_or(false);
            match read {
                Ok(Some(g)) => {
                    let focused = g.focused;
                    if let Ok(mut s) = status.lock() {
                        s.android_window = true;
                        s.android_focused = focused;
                    }
                    if let Ok(mut slot) = geometry.lock() {
                        *slot = Some(g);
                    }
                    if captured && !focused {
                        let _ = commands.send(Command::Release);
                        set_error(&status, "Released: the Android window lost focus");
                    }
                }
                Ok(None) => {
                    if let Ok(mut s) = status.lock() {
                        s.android_window = false;
                        s.android_focused = false;
                    }
                    if let Ok(mut slot) = geometry.lock() {
                        *slot = None;
                    }
                    if captured {
                        let _ = commands.send(Command::Release);
                        set_error(&status, "Released: the Android window closed");
                    }
                }
                Err(e) => {
                    // Cannot see the window: never keep input trapped.
                    if captured {
                        let _ = commands.send(Command::Release);
                    }
                    set_error(&status, format!("Window state unavailable: {e}"));
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}

struct LoopState {
    devices: Vec<Device>,
    touch: TouchScreen,
    keyboard: PassthroughKeyboard,
    mapper: Option<Mapper>,
    map: KeyMap,
    captured: bool,
    motion: (i32, i32),
    status: Arc<Mutex<InputStatus>>,
    geometry: Arc<Mutex<Option<Geometry>>>,
}

impl LoopState {
    fn run(&mut self, commands: Receiver<Command>, stop: Arc<AtomicBool>) {
        while !stop.load(Ordering::SeqCst) {
            while let Ok(command) = commands.try_recv() {
                match command {
                    Command::Capture => self.capture(),
                    Command::Release => self.release(),
                    Command::SetKeyMap(map) => {
                        self.release();
                        self.map = map;
                        if let Ok(mut s) = self.status.lock() {
                            s.toggle_key = self.map.toggle_key.clone();
                        }
                    }
                }
            }
            let mut fds: Vec<libc::pollfd> = self
                .devices
                .iter()
                .map(|d| libc::pollfd {
                    fd: d.fd() as RawFd,
                    events: libc::POLLIN,
                    revents: 0,
                })
                .collect();
            // SAFETY: fds is a valid array of pollfd for the call's duration.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 50) };
            if ready <= 0 {
                continue;
            }
            let mut gone = Vec::new();
            for (index, fd) in fds.iter().enumerate() {
                if fd.revents == 0 {
                    continue;
                }
                match self.devices[index].read_events() {
                    Ok(events) => {
                        for event in events {
                            self.event(event);
                        }
                    }
                    Err(e) => {
                        set_error(&self.status, format!("Input device removed: {e}"));
                        gone.push(index);
                    }
                }
            }
            for index in gone.into_iter().rev() {
                self.devices.remove(index);
            }
        }
        self.release();
        if let Ok(mut s) = self.status.lock() {
            s.running = false;
        }
    }

    fn capture(&mut self) {
        if self.captured {
            return;
        }
        let geometry = self.geometry.lock().ok().and_then(|g| g.clone());
        let Some(geometry) = geometry else {
            set_error(&self.status, "Cannot capture: no Android window");
            return;
        };
        if !geometry.focused {
            set_error(
                &self.status,
                "Cannot capture: focus the Android window first",
            );
            return;
        }
        let (w, h) = geometry.window_physical();
        let mapper = match Mapper::new(self.map.clone(), w, h) {
            Ok(m) => m,
            Err(e) => return set_error(&self.status, e),
        };
        for index in 0..self.devices.len() {
            if let Err(e) = self.devices[index].set_grab(true) {
                for device in &mut self.devices {
                    let _ = device.set_grab(false);
                }
                return set_error(&self.status, e);
            }
        }
        self.mapper = Some(mapper);
        self.captured = true;
        self.motion = (0, 0);
        if let Ok(mut s) = self.status.lock() {
            s.captured = true;
            s.last_error = None;
        }
        log::info("input", "captured keyboard and mouse");
    }

    fn release(&mut self) {
        if let Some(mapper) = self.mapper.as_mut() {
            let ops = mapper.release_all();
            let _ = self.touch.apply(&ops);
        }
        let _ = self.keyboard.release_all();
        for device in &mut self.devices {
            let _ = device.set_grab(false);
        }
        let was = self.captured;
        self.mapper = None;
        self.captured = false;
        if let Ok(mut s) = self.status.lock() {
            s.captured = false;
            s.active_touches = 0;
        }
        if was {
            log::info("input", "released keyboard and mouse");
        }
    }

    fn apply(&mut self, ops: Vec<TouchOp>) {
        if ops.is_empty() {
            return;
        }
        let geometry = self.geometry.lock().ok().and_then(|g| g.clone());
        let Some(geometry) = geometry else { return };
        let ops = transform_ops(&ops, &geometry);
        if let Err(e) = self.touch.apply(&ops) {
            set_error(&self.status, e);
            return;
        }
        let active = self.touch.active();
        if let Ok(mut s) = self.status.lock() {
            s.touch_frames += ops.len() as u64;
            s.active_touches = active;
        }
    }

    fn event(&mut self, event: InputEvent) {
        let toggle = self.map.toggle_code();
        match (event.kind, self.captured) {
            (EV_KEY, false) => {
                if Some(event.code) == toggle && event.value == 1 {
                    self.capture();
                }
            }
            (EV_KEY, true) => {
                if Some(event.code) == toggle {
                    if event.value == 1 {
                        self.release();
                    }
                    return;
                }
                if let Ok(mut s) = self.status.lock() {
                    s.last_event = keys::name(event.code).map(|n| {
                        format!(
                            "{n} {}",
                            ["up", "down", "repeat"][event.value.clamp(0, 2) as usize]
                        )
                    });
                }
                let bound = self.mapper.as_ref().is_some_and(|m| m.is_bound(event.code));
                if bound {
                    if event.value == 2 {
                        return;
                    }
                    let ops = self
                        .mapper
                        .as_mut()
                        .and_then(|m| m.key(event.code, event.value == 1))
                        .unwrap_or_default();
                    self.apply(ops);
                } else if !keys::is_mouse_button(event.code) {
                    if let Err(e) = self.keyboard.key(event.code, event.value) {
                        set_error(&self.status, e);
                    }
                }
            }
            (EV_REL, true) => match event.code {
                REL_X => self.motion.0 += event.value,
                REL_Y => self.motion.1 += event.value,
                REL_WHEEL if event.value != 0 => {
                    let code = if event.value > 0 {
                        WHEEL_UP
                    } else {
                        WHEEL_DOWN
                    };
                    if let Some(mapper) = self.mapper.as_mut() {
                        let mut ops = mapper.key(code, true).unwrap_or_default();
                        ops.extend(mapper.key(code, false).unwrap_or_default());
                        self.apply(ops);
                    }
                }
                _ => {}
            },
            (EV_SYN, true) if event.code == SYN_REPORT => {
                let (dx, dy) = std::mem::take(&mut self.motion);
                if dx != 0 || dy != 0 {
                    let ops = self
                        .mapper
                        .as_mut()
                        .map(|m| m.motion(dx, dy))
                        .unwrap_or_default();
                    self.apply(ops);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry() -> Geometry {
        Geometry {
            window_address: "0x1".into(),
            window: Rect {
                x: 1950,
                y: 100,
                width: 1280,
                height: 720,
            },
            monitor_name: "DP-2".into(),
            monitor: Rect {
                x: 1920,
                y: 0,
                width: 1920,
                height: 1080,
            },
            scale: 1.5,
            focused: true,
        }
    }

    #[test]
    fn android_points_map_into_the_window_on_its_monitor() {
        let g = geometry();
        let (x, y) = g.to_monitor(0.0, 0.0);
        assert!((x - 30.0 / 1920.0).abs() < 1e-9 && (y - 100.0 / 1080.0).abs() < 1e-9);
        let (x, y) = g.to_monitor(1.0, 1.0);
        assert!((x - 1310.0 / 1920.0).abs() < 1e-9 && (y - 820.0 / 1080.0).abs() < 1e-9);
        assert_eq!(g.window_physical(), (1920, 1080));
        assert_eq!(g.monitor_physical(), (2880, 1620));
    }

    #[test]
    fn transform_keeps_slots_and_ups() {
        let ops = transform_ops(
            &[
                TouchOp::Down {
                    slot: 4,
                    x: 0.5,
                    y: 0.5,
                },
                TouchOp::Up { slot: 4 },
            ],
            &geometry(),
        );
        assert!(matches!(ops[0], TouchOp::Down { slot: 4, .. }));
        assert_eq!(ops[1], TouchOp::Up { slot: 4 });
    }
}

/// Live checks on real hardware. Run explicitly:
/// `cargo test --offline -p suprabbys-backend live_ -- --ignored --nocapture`.
/// They create and destroy virtual devices but never emit touches or keys
/// and never grab physical devices.
#[cfg(test)]
mod live {
    use super::super::evdev::{list_devices, DeviceKind};
    use super::super::uinput::{PassthroughKeyboard, TouchScreen, KEYBOARD_NAME, TOUCH_NAME};
    use std::{thread, time::Duration};

    #[test]
    #[ignore]
    fn live_devices_classify_and_virtual_devices_register() {
        let devices = list_devices().unwrap();
        for d in &devices {
            if d.kind != DeviceKind::Other {
                println!("{:?}: {} ({})", d.kind, d.name, d.event);
            }
        }
        assert!(
            devices.iter().any(|d| d.kind == DeviceKind::Keyboard),
            "no keyboard classified"
        );
        assert!(
            devices.iter().any(|d| d.kind == DeviceKind::Mouse),
            "no mouse classified"
        );
        let touch = TouchScreen::create(1920, 1080).unwrap();
        let keyboard = PassthroughKeyboard::create().unwrap();
        thread::sleep(Duration::from_millis(300));
        let proc = std::fs::read_to_string("/proc/bus/input/devices").unwrap();
        assert!(proc.contains(TOUCH_NAME) && proc.contains(KEYBOARD_NAME));
        let hypr = std::process::Command::new("hyprctl")
            .args(["-j", "devices"])
            .output()
            .unwrap();
        let hypr = String::from_utf8_lossy(&hypr.stdout);
        println!(
            "hyprland sees touch device: {}",
            hypr.contains("suprabbys-touch")
        );
        drop(touch);
        drop(keyboard);
        thread::sleep(Duration::from_millis(300));
        let proc = std::fs::read_to_string("/proc/bus/input/devices").unwrap();
        assert!(
            !proc.contains(TOUCH_NAME) && !proc.contains(KEYBOARD_NAME),
            "virtual devices not destroyed"
        );
    }
}
