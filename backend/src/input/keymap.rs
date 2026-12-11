//! Key-mapping profiles and the engine that turns keyboard/mouse events into
//! multi-touch operations.
//!
//! Positions are normalised to the Android display (0..1 on each axis), so
//! one profile works at any resolution. The engine is pure: it receives key
//! and relative-motion events and returns touch operations, which the input
//! session writes to a virtual touchscreen.

use super::keys;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Touch points the virtual touchscreen offers (multi-touch slots).
pub const MAX_TOUCHES: usize = 10;

fn default_span() -> f64 {
    0.22
}
fn default_sensitivity() -> f64 {
    1.0
}
fn default_toggle() -> String {
    "F12".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Control {
    /// Touch-and-hold at a point while the key is held (buttons: fire, jump,
    /// crouch, reload, scope...).
    Tap {
        key: String,
        x: f64,
        y: f64,
        #[serde(default)]
        label: String,
    },
    /// Four keys drive one touch around a virtual stick's centre.
    Joystick {
        up: String,
        down: String,
        left: String,
        right: String,
        x: f64,
        y: f64,
        /// Stick travel as a fraction of the display width.
        radius: f64,
        #[serde(default)]
        label: String,
    },
    /// Relative mouse motion drags a touch from an anchor point (camera).
    /// The touch is lifted and re-placed at the anchor when it travels more
    /// than `span` (fraction of the display) from it.
    Look {
        x: f64,
        y: f64,
        #[serde(default = "default_span")]
        span: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyMap {
    #[serde(default)]
    pub controls: Vec<Control>,
    /// Mouse-look multiplier: at 1.0 one mouse count moves the look touch by
    /// one display pixel.
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f64,
    #[serde(default)]
    pub invert_y: bool,
    /// Key that captures and releases the mouse and keyboard.
    #[serde(default = "default_toggle")]
    pub toggle_key: String,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self {
            controls: Vec::new(),
            sensitivity: 1.0,
            invert_y: false,
            toggle_key: default_toggle(),
        }
    }
}

fn in_unit(v: f64) -> bool {
    v.is_finite() && (0.0..=1.0).contains(&v)
}

fn key_code(name: &str, what: &str) -> Result<u16, String> {
    keys::code(name).ok_or_else(|| format!("{what}: unknown key '{name}'"))
}

impl KeyMap {
    /// Checks positions, key names, duplicate bindings and touch budget.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.sensitivity.is_finite() && (0.01..=20.0).contains(&self.sensitivity)) {
            return Err("Mouse sensitivity must be between 0.01 and 20".into());
        }
        let toggle = key_code(&self.toggle_key, "Capture toggle")?;
        if keys::is_mouse_button(toggle) {
            return Err("The capture toggle must be a keyboard key".into());
        }
        let mut bound: BTreeMap<u16, String> = BTreeMap::new();
        bound.insert(toggle, "capture toggle".into());
        let mut bind = |name: &str, what: &str| -> Result<(), String> {
            let code = key_code(name, what)?;
            if let Some(previous) = bound.insert(code, what.to_owned()) {
                return Err(format!("Key {name} is bound twice ({previous} and {what})"));
            }
            Ok(())
        };
        let mut looks = 0;
        for (index, control) in self.controls.iter().enumerate() {
            let what = format!("control {}", index + 1);
            match control {
                Control::Tap { key, x, y, .. } => {
                    if !in_unit(*x) || !in_unit(*y) {
                        return Err(format!("{what}: position must be within the display"));
                    }
                    bind(key, &what)?;
                }
                Control::Joystick {
                    up,
                    down,
                    left,
                    right,
                    x,
                    y,
                    radius,
                    ..
                } => {
                    if !in_unit(*x) || !in_unit(*y) {
                        return Err(format!("{what}: position must be within the display"));
                    }
                    if !(radius.is_finite() && *radius > 0.0 && *radius <= 0.5) {
                        return Err(format!("{what}: joystick radius must be in (0, 0.5]"));
                    }
                    for key in [up, down, left, right] {
                        bind(key, &what)?;
                    }
                }
                Control::Look { x, y, span } => {
                    looks += 1;
                    if !in_unit(*x) || !in_unit(*y) {
                        return Err(format!("{what}: position must be within the display"));
                    }
                    if !(span.is_finite() && *span >= 0.02 && *span <= 0.5) {
                        return Err(format!("{what}: look span must be in [0.02, 0.5]"));
                    }
                }
            }
        }
        if looks > 1 {
            return Err("Only one mouse-look control is allowed".into());
        }
        let taps = self
            .controls
            .iter()
            .filter(|c| matches!(c, Control::Tap { .. }))
            .count();
        let simultaneous = taps
            + looks
            + self
                .controls
                .iter()
                .filter(|c| matches!(c, Control::Joystick { .. }))
                .count();
        if simultaneous > MAX_TOUCHES {
            return Err(format!(
                "At most {MAX_TOUCHES} touch controls are supported"
            ));
        }
        Ok(())
    }

    pub fn toggle_code(&self) -> Option<u16> {
        keys::code(&self.toggle_key)
    }
}

/// One operation on the virtual touchscreen, in normalised display
/// coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchOp {
    Down { slot: usize, x: f64, y: f64 },
    Move { slot: usize, x: f64, y: f64 },
    Up { slot: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Default)]
struct StickState {
    held: BTreeSet<Dir>,
    slot: Option<usize>,
}

#[derive(Debug, Default)]
struct LookState {
    slot: Option<usize>,
    x: f64,
    y: f64,
}

enum Binding {
    Tap { control: usize },
    Stick { control: usize, dir: Dir },
}

/// Stateful key/mouse → touch engine for one capture session.
pub struct Mapper {
    map: KeyMap,
    bindings: BTreeMap<u16, Binding>,
    width_px: f64,
    height_px: f64,
    used: [bool; MAX_TOUCHES],
    tap_slots: BTreeMap<usize, usize>,
    sticks: BTreeMap<usize, StickState>,
    look: LookState,
    look_control: Option<usize>,
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

impl Mapper {
    /// `width_px`/`height_px`: the Android display size, used to convert
    /// mouse counts to display fractions and to keep sticks circular.
    pub fn new(map: KeyMap, width_px: u32, height_px: u32) -> Result<Self, String> {
        map.validate()?;
        let mut bindings = BTreeMap::new();
        let mut look_control = None;
        for (index, control) in map.controls.iter().enumerate() {
            match control {
                Control::Tap { key, .. } => {
                    bindings.insert(
                        keys::code(key).unwrap_or_default(),
                        Binding::Tap { control: index },
                    );
                }
                Control::Joystick {
                    up,
                    down,
                    left,
                    right,
                    ..
                } => {
                    for (key, dir) in [
                        (up, Dir::Up),
                        (down, Dir::Down),
                        (left, Dir::Left),
                        (right, Dir::Right),
                    ] {
                        bindings.insert(
                            keys::code(key).unwrap_or_default(),
                            Binding::Stick {
                                control: index,
                                dir,
                            },
                        );
                    }
                }
                Control::Look { .. } => look_control = Some(index),
            }
        }
        Ok(Self {
            map,
            bindings,
            width_px: width_px.max(1) as f64,
            height_px: height_px.max(1) as f64,
            used: [false; MAX_TOUCHES],
            tap_slots: BTreeMap::new(),
            sticks: BTreeMap::new(),
            look: LookState::default(),
            look_control,
        })
    }

    pub fn set_display_size(&mut self, width_px: u32, height_px: u32) {
        self.width_px = width_px.max(1) as f64;
        self.height_px = height_px.max(1) as f64;
    }

    /// Whether `code` is consumed by the profile (otherwise it is passed
    /// through to Android as a normal key).
    pub fn is_bound(&self, code: u16) -> bool {
        self.bindings.contains_key(&code)
    }

    fn allocate(&mut self) -> Option<usize> {
        let slot = self.used.iter().position(|u| !*u)?;
        self.used[slot] = true;
        Some(slot)
    }

    fn free(&mut self, slot: usize) {
        if slot < MAX_TOUCHES {
            self.used[slot] = false;
        }
    }

    /// A key or mouse-button event (`pressed` false on release). Returns
    /// `None` when the key is not bound, so the caller can pass it through.
    /// Autorepeat must be filtered by the caller.
    pub fn key(&mut self, code: u16, pressed: bool) -> Option<Vec<TouchOp>> {
        let binding = self.bindings.get(&code)?;
        let mut ops = Vec::new();
        match *binding {
            Binding::Tap { control } => {
                let Control::Tap { x, y, .. } = self.map.controls[control] else {
                    return Some(ops);
                };
                if pressed {
                    if !self.tap_slots.contains_key(&control) {
                        if let Some(slot) = self.allocate() {
                            self.tap_slots.insert(control, slot);
                            ops.push(TouchOp::Down { slot, x, y });
                        }
                    }
                } else if let Some(slot) = self.tap_slots.remove(&control) {
                    self.free(slot);
                    ops.push(TouchOp::Up { slot });
                }
            }
            Binding::Stick { control, dir } => {
                let Control::Joystick { x, y, radius, .. } = self.map.controls[control] else {
                    return Some(ops);
                };
                let mut state = self.sticks.remove(&control).unwrap_or_default();
                if pressed {
                    state.held.insert(dir);
                } else {
                    state.held.remove(&dir);
                }
                if state.held.is_empty() {
                    if let Some(slot) = state.slot.take() {
                        self.free(slot);
                        ops.push(TouchOp::Up { slot });
                    }
                } else {
                    let axis = |a: Dir, b: Dir| -> f64 {
                        (state.held.contains(&b) as i32 - state.held.contains(&a) as i32) as f64
                    };
                    let (mut dx, mut dy) = (axis(Dir::Left, Dir::Right), axis(Dir::Up, Dir::Down));
                    if dx != 0.0 && dy != 0.0 {
                        dx *= std::f64::consts::FRAC_1_SQRT_2;
                        dy *= std::f64::consts::FRAC_1_SQRT_2;
                    }
                    // radius is in display widths; scale y so the stick is circular in pixels.
                    let tx = clamp01(x + dx * radius);
                    let ty = clamp01(y + dy * radius * self.width_px / self.height_px);
                    match state.slot {
                        Some(slot) => ops.push(TouchOp::Move { slot, x: tx, y: ty }),
                        None => {
                            if let Some(slot) = self.allocate() {
                                state.slot = Some(slot);
                                ops.push(TouchOp::Down { slot, x, y });
                                ops.push(TouchOp::Move { slot, x: tx, y: ty });
                            }
                        }
                    }
                }
                self.sticks.insert(control, state);
            }
        }
        Some(ops)
    }

    /// Relative mouse motion in device counts.
    pub fn motion(&mut self, dx: i32, dy: i32) -> Vec<TouchOp> {
        let mut ops = Vec::new();
        let Some(index) = self.look_control else {
            return ops;
        };
        let Control::Look { x: ax, y: ay, span } = self.map.controls[index] else {
            return ops;
        };
        let sens = self.map.sensitivity;
        let dy = if self.map.invert_y { -dy } else { dy };
        let nx = dx as f64 * sens / self.width_px;
        let ny = dy as f64 * sens / self.height_px;
        if nx == 0.0 && ny == 0.0 {
            return ops;
        }
        let slot = match self.look.slot {
            Some(slot) => slot,
            None => {
                let Some(slot) = self.allocate() else {
                    return ops;
                };
                self.look = LookState {
                    slot: Some(slot),
                    x: ax,
                    y: ay,
                };
                ops.push(TouchOp::Down { slot, x: ax, y: ay });
                slot
            }
        };
        let (mut x, mut y) = (self.look.x + nx, self.look.y + ny);
        let span_y = span * self.width_px / self.height_px;
        if (x - ax).abs() > span || (y - ay).abs() > span_y || !in_unit(x) || !in_unit(y) {
            // Out of travel: lift, re-place at the anchor, continue from there.
            ops.push(TouchOp::Up { slot });
            ops.push(TouchOp::Down { slot, x: ax, y: ay });
            x = clamp01(ax + nx);
            y = clamp01(ay + ny);
        }
        self.look.x = x;
        self.look.y = y;
        ops.push(TouchOp::Move { slot, x, y });
        ops
    }

    /// Lifts every touch (capture released, window lost focus, shutdown).
    pub fn release_all(&mut self) -> Vec<TouchOp> {
        let mut ops = Vec::new();
        for (slot, used) in self.used.iter().enumerate() {
            if *used {
                ops.push(TouchOp::Up { slot });
            }
        }
        self.used = [false; MAX_TOUCHES];
        self.tap_slots.clear();
        self.sticks.clear();
        self.look = LookState::default();
        ops
    }

    pub fn active_touches(&self) -> usize {
        self.used.iter().filter(|u| **u).count()
    }
}

/// A starting profile for Standoff 2's default control layout at 16:9.
/// Positions are approximate and meant to be adjusted in the editor; they
/// are not read from the game.
pub fn standoff2_template() -> KeyMap {
    let tap = |key: &str, x: f64, y: f64, label: &str| Control::Tap {
        key: key.into(),
        x,
        y,
        label: label.into(),
    };
    KeyMap {
        controls: vec![
            Control::Joystick {
                up: "W".into(),
                down: "S".into(),
                left: "A".into(),
                right: "D".into(),
                x: 0.16,
                y: 0.72,
                radius: 0.07,
                label: "Move".into(),
            },
            Control::Look {
                x: 0.68,
                y: 0.45,
                span: 0.2,
            },
            tap("MOUSE_LEFT", 0.86, 0.60, "Fire"),
            tap("MOUSE_RIGHT", 0.93, 0.42, "Scope"),
            tap("SPACE", 0.91, 0.78, "Jump"),
            tap("LEFTCTRL", 0.82, 0.86, "Crouch"),
            tap("R", 0.79, 0.30, "Reload"),
            tap("1", 0.42, 0.92, "Weapon 1"),
            tap("2", 0.50, 0.92, "Weapon 2"),
        ],
        sensitivity: 1.0,
        invert_y: false,
        toggle_key: "F12".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapper() -> Mapper {
        Mapper::new(standoff2_template(), 1920, 1080).unwrap()
    }

    #[test]
    fn template_validates_and_round_trips_through_json() {
        let map = standoff2_template();
        map.validate().unwrap();
        let json = serde_json::to_string(&map).unwrap();
        assert!(json.contains("\"kind\":\"joystick\""));
        assert_eq!(serde_json::from_str::<KeyMap>(&json).unwrap(), map);
    }

    #[test]
    fn validation_rejects_bad_profiles() {
        let mut map = standoff2_template();
        map.controls.push(Control::Tap {
            key: "W".into(),
            x: 0.5,
            y: 0.5,
            label: String::new(),
        });
        assert!(map.validate().unwrap_err().contains("bound twice"));
        let mut map = standoff2_template();
        map.controls.push(Control::Tap {
            key: "F12".into(),
            x: 0.5,
            y: 0.5,
            label: String::new(),
        });
        assert!(map.validate().unwrap_err().contains("capture toggle"));
        let mut map = standoff2_template();
        map.controls.push(Control::Tap {
            key: "Q".into(),
            x: 1.5,
            y: 0.5,
            label: String::new(),
        });
        assert!(map.validate().is_err());
        let mut map = standoff2_template();
        map.controls.push(Control::Look {
            x: 0.5,
            y: 0.5,
            span: 0.2,
        });
        assert!(map.validate().unwrap_err().contains("one mouse-look"));
        let mut map = standoff2_template();
        map.sensitivity = 0.0;
        assert!(map.validate().is_err());
        let mut map = standoff2_template();
        map.toggle_key = "MOUSE_LEFT".into();
        assert!(map.validate().is_err());
    }

    #[test]
    fn tap_holds_one_touch_until_release_and_ignores_repeat_press() {
        let mut m = mapper();
        let fire = keys::BTN_LEFT;
        assert_eq!(
            m.key(fire, true).unwrap(),
            vec![TouchOp::Down {
                slot: 0,
                x: 0.86,
                y: 0.60
            }]
        );
        assert!(m.key(fire, true).unwrap().is_empty());
        assert_eq!(m.key(fire, false).unwrap(), vec![TouchOp::Up { slot: 0 }]);
        assert_eq!(m.active_touches(), 0);
        assert!(
            m.key(keys::code("Q").unwrap(), true).is_none(),
            "unbound keys pass through"
        );
    }

    #[test]
    fn joystick_moves_one_touch_and_normalises_diagonals() {
        let mut m = mapper();
        let w = keys::code("W").unwrap();
        let d = keys::code("D").unwrap();
        let ops = m.key(w, true).unwrap();
        assert_eq!(
            ops[0],
            TouchOp::Down {
                slot: 0,
                x: 0.16,
                y: 0.72
            }
        );
        let TouchOp::Move { x, y, .. } = ops[1] else {
            panic!()
        };
        assert!((x - 0.16).abs() < 1e-9);
        assert!((y - (0.72 - 0.07 * 1920.0 / 1080.0)).abs() < 1e-9);
        let ops = m.key(d, true).unwrap();
        let TouchOp::Move { slot, x, y } = ops[0] else {
            panic!("{ops:?}")
        };
        assert_eq!(slot, 0);
        let (px, py) = ((x - 0.16) * 1920.0, (0.72 - y) * 1080.0);
        let length = (px * px + py * py).sqrt();
        assert!(
            (length - 0.07 * 1920.0).abs() < 0.01,
            "diagonal keeps stick radius: {length}"
        );
        m.key(w, false).unwrap();
        assert_eq!(m.key(d, false).unwrap(), vec![TouchOp::Up { slot: 0 }]);
    }

    #[test]
    fn opposite_keys_hold_the_stick_centred() {
        let mut m = mapper();
        m.key(keys::code("A").unwrap(), true);
        let ops = m.key(keys::code("D").unwrap(), true).unwrap();
        assert_eq!(
            ops,
            vec![TouchOp::Move {
                slot: 0,
                x: 0.16,
                y: 0.72
            }]
        );
    }

    #[test]
    fn look_drags_from_anchor_and_recentres_at_span() {
        let mut m = mapper();
        let ops = m.motion(96, 0);
        assert_eq!(
            ops[0],
            TouchOp::Down {
                slot: 0,
                x: 0.68,
                y: 0.45
            }
        );
        let TouchOp::Move { x, .. } = ops[1] else {
            panic!()
        };
        assert!((x - (0.68 + 96.0 / 1920.0)).abs() < 1e-9);
        // Keep moving right past the 0.2 span: lift and re-place.
        let mut recentred = false;
        for _ in 0..10 {
            let ops = m.motion(96, 0);
            if ops.contains(&TouchOp::Up { slot: 0 }) {
                assert_eq!(
                    ops[1],
                    TouchOp::Down {
                        slot: 0,
                        x: 0.68,
                        y: 0.45
                    }
                );
                recentred = true;
            }
        }
        assert!(recentred);
        assert_eq!(m.active_touches(), 1);
        assert!(m.motion(0, 0).is_empty());
    }

    #[test]
    fn fire_while_moving_and_looking_uses_separate_slots() {
        let mut m = mapper();
        m.key(keys::code("W").unwrap(), true);
        m.motion(10, 5);
        let ops = m.key(keys::BTN_LEFT, true).unwrap();
        assert_eq!(
            ops,
            vec![TouchOp::Down {
                slot: 2,
                x: 0.86,
                y: 0.60
            }]
        );
        assert_eq!(m.active_touches(), 3);
        let released = m.release_all();
        assert_eq!(released.len(), 3);
        assert_eq!(m.active_touches(), 0);
        // After release, a new look starts again from the anchor.
        assert_eq!(
            m.motion(1, 0)[0],
            TouchOp::Down {
                slot: 0,
                x: 0.68,
                y: 0.45
            }
        );
    }

    #[test]
    fn sensitivity_and_inversion_scale_look() {
        let mut map = standoff2_template();
        map.sensitivity = 2.0;
        map.invert_y = true;
        let mut m = Mapper::new(map, 1920, 1080).unwrap();
        let ops = m.motion(0, 54);
        let TouchOp::Move { y, .. } = ops[1] else {
            panic!()
        };
        assert!((y - (0.45 - 0.1)).abs() < 1e-9);
    }
}
