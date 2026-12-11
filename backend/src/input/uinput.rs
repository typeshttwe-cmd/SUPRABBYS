//! Virtual input devices through `/dev/uinput`:
//!
//! * a direct multi-touch screen (protocol B slots) covering one monitor,
//!   whose touches the compositor delivers to the window under them — the
//!   Android display window, which Waydroid forwards to Android as touch;
//! * a keyboard that re-emits keys the key map does not consume while the
//!   physical keyboard is grabbed, so typing and shortcuts keep working.
//!
//! Access to `/dev/uinput` comes from the logind seat ACL on this host
//! (`user:teo:rw-`); SUPRABBYS never changes it.

use super::evdev::{encode_event, EV_ABS, EV_KEY, EV_SYN, SYN_REPORT};
use super::keymap::{TouchOp, MAX_TOUCHES};
use super::keys::{BTN_TOOL_FINGER, BTN_TOUCH};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
};

const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_SET_PROPBIT: libc::c_ulong = 0x4004_556e;

const BUS_VIRTUAL: u16 = 0x06;
const INPUT_PROP_DIRECT: libc::c_int = 0x01;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

pub const TOUCH_NAME: &str = "SUPRABBYS Touch";
pub const KEYBOARD_NAME: &str = "SUPRABBYS Keyboard";

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    absinfo: InputAbsinfo,
}

fn ioctl_int(
    file: &File,
    request: libc::c_ulong,
    value: libc::c_int,
    what: &str,
) -> Result<(), String> {
    // SAFETY: the uinput set-bit requests take an int by value.
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), request as _, value) };
    if rc < 0 {
        Err(format!("uinput {what}: {}", io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

fn ioctl_ptr<T>(file: &File, request: libc::c_ulong, value: &T, what: &str) -> Result<(), String> {
    // SAFETY: `value` is a #[repr(C)] struct matching the request's size.
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), request as _, value as *const T) };
    if rc < 0 {
        Err(format!("uinput {what}: {}", io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

fn open_uinput() -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open("/dev/uinput")
        .map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied {
                "No permission to open /dev/uinput (needs the seat ACL or the `input`/`uinput` group)".to_owned()
            } else {
                format!("Cannot open /dev/uinput: {e}")
            }
        })
}

fn setup(file: &File, name: &str, product: u16) -> Result<(), String> {
    let mut raw = [0u8; 80];
    raw[..name.len().min(79)].copy_from_slice(&name.as_bytes()[..name.len().min(79)]);
    let setup = UinputSetup {
        id: InputId {
            bustype: BUS_VIRTUAL,
            vendor: 0x5355,
            product,
            version: 1,
        },
        name: raw,
        ff_effects_max: 0,
    };
    ioctl_ptr(file, UI_DEV_SETUP, &setup, "setup")?;
    ioctl_int(file, UI_DEV_CREATE, 0, "create")
}

fn abs(file: &File, code: u16, maximum: i32, resolution: i32) -> Result<(), String> {
    ioctl_int(file, UI_SET_ABSBIT, code as libc::c_int, "absbit")?;
    let setup = UinputAbsSetup {
        code,
        absinfo: InputAbsinfo {
            value: 0,
            minimum: 0,
            maximum,
            fuzz: 0,
            flat: 0,
            resolution,
        },
    };
    ioctl_ptr(file, UI_ABS_SETUP, &setup, "abs setup")
}

fn write_events(file: &mut File, events: &[(u16, u16, i32)]) -> Result<(), String> {
    let mut bytes = Vec::with_capacity(events.len() * 24);
    for &(kind, code, value) in events {
        bytes.extend_from_slice(&encode_event(kind, code, value));
    }
    file.write_all(&bytes)
        .map_err(|e| format!("uinput write: {e}"))
}

/// Converts a normalised point to device units for a `max`-sized axis.
pub fn to_units(value: f64, max: i32) -> i32 {
    (value.clamp(0.0, 1.0) * max as f64).round() as i32
}

/// Builds the evdev frames for touch operations (pure, for tests and the
/// device). `active` is the number of touches down before the batch.
pub fn touch_frames(
    ops: &[TouchOp],
    max_x: i32,
    max_y: i32,
    active: &mut [bool; MAX_TOUCHES],
    next_tracking_id: &mut i32,
) -> Vec<(u16, u16, i32)> {
    let mut events = Vec::new();
    for op in ops {
        let any_before = active.iter().any(|a| *a);
        match *op {
            TouchOp::Down { slot, x, y } if slot < MAX_TOUCHES => {
                let (ux, uy) = (to_units(x, max_x), to_units(y, max_y));
                events.push((EV_ABS, ABS_MT_SLOT, slot as i32));
                events.push((EV_ABS, ABS_MT_TRACKING_ID, *next_tracking_id));
                *next_tracking_id = (*next_tracking_id + 1) % 65_535;
                events.push((EV_ABS, ABS_MT_POSITION_X, ux));
                events.push((EV_ABS, ABS_MT_POSITION_Y, uy));
                active[slot] = true;
                if !any_before {
                    events.push((EV_KEY, BTN_TOUCH, 1));
                    events.push((EV_KEY, BTN_TOOL_FINGER, 1));
                    events.push((EV_ABS, ABS_X, ux));
                    events.push((EV_ABS, ABS_Y, uy));
                }
            }
            TouchOp::Move { slot, x, y } if slot < MAX_TOUCHES && active[slot] => {
                events.push((EV_ABS, ABS_MT_SLOT, slot as i32));
                events.push((EV_ABS, ABS_MT_POSITION_X, to_units(x, max_x)));
                events.push((EV_ABS, ABS_MT_POSITION_Y, to_units(y, max_y)));
            }
            TouchOp::Up { slot } if slot < MAX_TOUCHES && active[slot] => {
                events.push((EV_ABS, ABS_MT_SLOT, slot as i32));
                events.push((EV_ABS, ABS_MT_TRACKING_ID, -1));
                active[slot] = false;
                if !active.iter().any(|a| *a) {
                    events.push((EV_KEY, BTN_TOUCH, 0));
                    events.push((EV_KEY, BTN_TOOL_FINGER, 0));
                }
            }
            _ => continue,
        }
        // One frame per operation: a lift and re-touch of the same slot
        // (look re-centring) must not collapse into one frame.
        events.push((EV_SYN, SYN_REPORT, 0));
    }
    events
}

/// The virtual touchscreen. Its axes span one monitor in physical pixels.
pub struct TouchScreen {
    file: File,
    max_x: i32,
    max_y: i32,
    active: [bool; MAX_TOUCHES],
    next_tracking_id: i32,
}

impl TouchScreen {
    pub fn create(width_px: u32, height_px: u32) -> Result<Self, String> {
        let file = open_uinput()?;
        let (max_x, max_y) = (width_px.max(2) as i32 - 1, height_px.max(2) as i32 - 1);
        ioctl_int(&file, UI_SET_EVBIT, EV_SYN as libc::c_int, "evbit")?;
        ioctl_int(&file, UI_SET_EVBIT, EV_KEY as libc::c_int, "evbit")?;
        ioctl_int(&file, UI_SET_EVBIT, EV_ABS as libc::c_int, "evbit")?;
        ioctl_int(&file, UI_SET_KEYBIT, BTN_TOUCH as libc::c_int, "keybit")?;
        ioctl_int(
            &file,
            UI_SET_KEYBIT,
            BTN_TOOL_FINGER as libc::c_int,
            "keybit",
        )?;
        ioctl_int(&file, UI_SET_PROPBIT, INPUT_PROP_DIRECT, "propbit")?;
        // ~4 units/mm: a plausible 24" panel, so libinput accepts the size.
        abs(&file, ABS_X, max_x, 4)?;
        abs(&file, ABS_Y, max_y, 4)?;
        abs(&file, ABS_MT_SLOT, MAX_TOUCHES as i32 - 1, 0)?;
        abs(&file, ABS_MT_TRACKING_ID, 65_535, 0)?;
        abs(&file, ABS_MT_POSITION_X, max_x, 4)?;
        abs(&file, ABS_MT_POSITION_Y, max_y, 4)?;
        setup(&file, TOUCH_NAME, 1)?;
        Ok(Self {
            file,
            max_x,
            max_y,
            active: [false; MAX_TOUCHES],
            next_tracking_id: 1,
        })
    }

    pub fn apply(&mut self, ops: &[TouchOp]) -> Result<(), String> {
        let events = touch_frames(
            ops,
            self.max_x,
            self.max_y,
            &mut self.active,
            &mut self.next_tracking_id,
        );
        if events.is_empty() {
            return Ok(());
        }
        write_events(&mut self.file, &events)
    }

    pub fn active(&self) -> usize {
        self.active.iter().filter(|a| **a).count()
    }
}

impl Drop for TouchScreen {
    fn drop(&mut self) {
        let ups: Vec<TouchOp> = (0..MAX_TOUCHES).map(|slot| TouchOp::Up { slot }).collect();
        let _ = self.apply(&ups);
        // SAFETY: plain request without argument on our own fd.
        unsafe { libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY as _) };
    }
}

/// Virtual keyboard for keys the key map does not consume.
pub struct PassthroughKeyboard {
    file: File,
    down: Vec<u16>,
}

impl PassthroughKeyboard {
    pub fn create() -> Result<Self, String> {
        let file = open_uinput()?;
        ioctl_int(&file, UI_SET_EVBIT, EV_SYN as libc::c_int, "evbit")?;
        ioctl_int(&file, UI_SET_EVBIT, EV_KEY as libc::c_int, "evbit")?;
        for code in 1..=248 {
            ioctl_int(&file, UI_SET_KEYBIT, code, "keybit")?;
        }
        setup(&file, KEYBOARD_NAME, 2)?;
        Ok(Self {
            file,
            down: Vec::new(),
        })
    }

    /// value: 1 press, 0 release, 2 autorepeat.
    pub fn key(&mut self, code: u16, value: i32) -> Result<(), String> {
        if !(1..=248).contains(&code) {
            return Ok(());
        }
        match value {
            0 => self.down.retain(|c| *c != code),
            1 if !self.down.contains(&code) => self.down.push(code),
            _ => {}
        }
        write_events(
            &mut self.file,
            &[(EV_KEY, code, value), (EV_SYN, SYN_REPORT, 0)],
        )
    }

    /// Releases every key this device holds down.
    pub fn release_all(&mut self) -> Result<(), String> {
        let down = std::mem::take(&mut self.down);
        for code in down {
            write_events(
                &mut self.file,
                &[(EV_KEY, code, 0), (EV_SYN, SYN_REPORT, 0)],
            )?;
        }
        Ok(())
    }
}

impl Drop for PassthroughKeyboard {
    fn drop(&mut self) {
        let _ = self.release_all();
        // SAFETY: plain request without argument on our own fd.
        unsafe { libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY as _) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_kernel_abi() {
        assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
        assert_eq!(std::mem::size_of::<UinputAbsSetup>(), 28);
    }

    #[test]
    fn first_touch_sets_btn_touch_and_last_lift_clears_it() {
        let mut active = [false; MAX_TOUCHES];
        let mut id = 1;
        let down = touch_frames(
            &[TouchOp::Down {
                slot: 0,
                x: 0.5,
                y: 1.0,
            }],
            1919,
            1079,
            &mut active,
            &mut id,
        );
        assert_eq!(
            down,
            vec![
                (EV_ABS, ABS_MT_SLOT, 0),
                (EV_ABS, ABS_MT_TRACKING_ID, 1),
                (EV_ABS, ABS_MT_POSITION_X, 960),
                (EV_ABS, ABS_MT_POSITION_Y, 1079),
                (EV_KEY, BTN_TOUCH, 1),
                (EV_KEY, BTN_TOOL_FINGER, 1),
                (EV_ABS, ABS_X, 960),
                (EV_ABS, ABS_Y, 1079),
                (EV_SYN, SYN_REPORT, 0),
            ]
        );
        let second = touch_frames(
            &[TouchOp::Down {
                slot: 3,
                x: 0.0,
                y: 0.0,
            }],
            1919,
            1079,
            &mut active,
            &mut id,
        );
        assert!(!second.contains(&(EV_KEY, BTN_TOUCH, 1)));
        let up = touch_frames(&[TouchOp::Up { slot: 0 }], 1919, 1079, &mut active, &mut id);
        assert!(!up.contains(&(EV_KEY, BTN_TOUCH, 0)), "slot 3 still down");
        let up = touch_frames(&[TouchOp::Up { slot: 3 }], 1919, 1079, &mut active, &mut id);
        assert!(up.contains(&(EV_KEY, BTN_TOUCH, 0)));
    }

    #[test]
    fn moves_and_ups_of_inactive_slots_emit_nothing_and_ops_are_framed() {
        let mut active = [false; MAX_TOUCHES];
        let mut id = 1;
        assert!(touch_frames(
            &[
                TouchOp::Move {
                    slot: 1,
                    x: 0.2,
                    y: 0.2
                },
                TouchOp::Up { slot: 2 }
            ],
            100,
            100,
            &mut active,
            &mut id
        )
        .is_empty());
        let frames = touch_frames(
            &[
                TouchOp::Down {
                    slot: 0,
                    x: 0.1,
                    y: 0.1,
                },
                TouchOp::Up { slot: 0 },
                TouchOp::Down {
                    slot: 0,
                    x: 0.1,
                    y: 0.1,
                },
            ],
            100,
            100,
            &mut active,
            &mut id,
        );
        assert_eq!(
            frames
                .iter()
                .filter(|e| **e == (EV_SYN, SYN_REPORT, 0))
                .count(),
            3
        );
        assert_eq!(id, 3, "each touch gets a new tracking id");
    }
}
