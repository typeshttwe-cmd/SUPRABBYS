//! Physical input devices: discovery from `/proc/bus/input/devices`, raw
//! `struct input_event` reading and exclusive grabs (`EVIOCGRAB`).
//!
//! Reading `/dev/input/event*` needs membership in the `input` group (or a
//! logind ACL); SUPRABBYS never changes permissions itself.

use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::{
        fd::{AsRawFd, RawFd},
        unix::fs::OpenOptionsExt,
    },
    path::PathBuf,
};

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;
pub const EV_MSC: u16 = 0x04;
pub const SYN_REPORT: u16 = 0;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL_HI_RES: u16 = 0x0b;
pub const REL_HWHEEL_HI_RES: u16 = 0x0c;

/// `_IOW('E', 0x90, int)`.
const EVIOCGRAB: libc::c_ulong = 0x4004_4590;

/// Size of `struct input_event` on 64-bit Linux: timeval (16) + u16 + u16 + i32.
pub const INPUT_EVENT_SIZE: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

pub fn decode_event(bytes: &[u8]) -> Option<InputEvent> {
    if bytes.len() < INPUT_EVENT_SIZE {
        return None;
    }
    Some(InputEvent {
        kind: u16::from_ne_bytes([bytes[16], bytes[17]]),
        code: u16::from_ne_bytes([bytes[18], bytes[19]]),
        value: i32::from_ne_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]),
    })
}

pub fn encode_event(kind: u16, code: u16, value: i32) -> [u8; INPUT_EVENT_SIZE] {
    let mut bytes = [0u8; INPUT_EVENT_SIZE];
    bytes[16..18].copy_from_slice(&kind.to_ne_bytes());
    bytes[18..20].copy_from_slice(&code.to_ne_bytes());
    bytes[20..24].copy_from_slice(&value.to_ne_bytes());
    bytes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Keyboard,
    Mouse,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DeviceInfo {
    pub name: String,
    pub event: String,
    pub kind: DeviceKind,
}

impl DeviceInfo {
    pub fn path(&self) -> PathBuf {
        PathBuf::from("/dev/input").join(&self.event)
    }
}

/// Bit `bit` of a `B: KEY=...` style bitmap (space-separated hex longs,
/// most significant first).
pub fn bitmap_has(bitmap: &str, bit: usize) -> bool {
    let words: Vec<&str> = bitmap.split_whitespace().collect();
    let bits_per_word = 64;
    let index = bit / bits_per_word;
    if index >= words.len() {
        return false;
    }
    let word = words[words.len() - 1 - index];
    u64::from_str_radix(word, 16).is_ok_and(|w| w & (1u64 << (bit % bits_per_word)) != 0)
}

/// Name prefix of SUPRABBYS's own virtual devices; never read back.
pub const VIRTUAL_PREFIX: &str = "SUPRABBYS ";

/// Keyboards and mice listed in `/proc/bus/input/devices`.
pub fn parse_devices(text: &str) -> Vec<DeviceInfo> {
    let mut devices = Vec::new();
    for block in text.split("\n\n") {
        let mut name = String::new();
        let mut event = None;
        let (mut ev, mut key, mut rel) = (String::new(), String::new(), String::new());
        for line in block.lines() {
            if let Some(v) = line.strip_prefix("N: Name=") {
                name = v.trim().trim_matches('"').trim().to_owned();
            } else if let Some(v) = line.strip_prefix("H: Handlers=") {
                event = v
                    .split_whitespace()
                    .find(|h| h.starts_with("event"))
                    .map(str::to_owned);
            } else if let Some(v) = line.strip_prefix("B: EV=") {
                ev = v.trim().to_owned();
            } else if let Some(v) = line.strip_prefix("B: KEY=") {
                key = v.trim().to_owned();
            } else if let Some(v) = line.strip_prefix("B: REL=") {
                rel = v.trim().to_owned();
            }
        }
        let Some(event) = event else { continue };
        if name.starts_with(VIRTUAL_PREFIX) {
            continue;
        }
        let has_key = bitmap_has(&ev, EV_KEY as usize);
        let has_rel = bitmap_has(&ev, EV_REL as usize);
        let kind = if has_rel
            && bitmap_has(&rel, REL_X as usize)
            && bitmap_has(&rel, REL_Y as usize)
            && bitmap_has(&key, super::keys::BTN_LEFT as usize)
        {
            DeviceKind::Mouse
        } else if has_key
            && [16usize, 17, 30, 31, 57] // Q W A S SPACE: a typing keyboard
                .iter()
                .all(|k| bitmap_has(&key, *k))
        {
            DeviceKind::Keyboard
        } else {
            DeviceKind::Other
        };
        devices.push(DeviceInfo { name, event, kind });
    }
    devices
}

pub fn list_devices() -> Result<Vec<DeviceInfo>, String> {
    let text = std::fs::read_to_string("/proc/bus/input/devices")
        .map_err(|e| format!("Cannot read /proc/bus/input/devices: {e}"))?;
    Ok(parse_devices(&text))
}

/// An opened physical device (non-blocking).
pub struct Device {
    pub info: DeviceInfo,
    file: File,
    grabbed: bool,
    pending: Vec<u8>,
}

impl Device {
    pub fn open(info: DeviceInfo) -> Result<Self, String> {
        let path = info.path();
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    format!(
                        "No permission to read {} ({}): add your user to the `input` group",
                        path.display(),
                        info.name
                    )
                } else {
                    format!("Cannot open {}: {e}", path.display())
                }
            })?;
        Ok(Self {
            info,
            file,
            grabbed: false,
            pending: Vec::new(),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// Exclusive grab: while held, no other client (the compositor included)
    /// receives this device's events. Closing the device releases it.
    pub fn set_grab(&mut self, grab: bool) -> Result<(), String> {
        if self.grabbed == grab {
            return Ok(());
        }
        // SAFETY: EVIOCGRAB takes an int argument by value; fd is open.
        let rc = unsafe { libc::ioctl(self.fd(), EVIOCGRAB as _, grab as libc::c_int) };
        if rc != 0 {
            return Err(format!(
                "Could not {} {}: {}",
                if grab { "capture" } else { "release" },
                self.info.name,
                io::Error::last_os_error()
            ));
        }
        self.grabbed = grab;
        Ok(())
    }

    pub fn grabbed(&self) -> bool {
        self.grabbed
    }

    /// Every complete event currently readable. `Err` means the device is
    /// gone (unplugged).
    pub fn read_events(&mut self) -> Result<Vec<InputEvent>, String> {
        let mut buffer = [0u8; INPUT_EVENT_SIZE * 64];
        loop {
            match self.file.read(&mut buffer) {
                Ok(0) => return Err(format!("{} closed", self.info.name)),
                Ok(n) => self.pending.extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("{}: {e}", self.info.name)),
            }
        }
        let (chunks, _) = self.pending.as_chunks::<INPUT_EVENT_SIZE>();
        let whole = chunks.len() * INPUT_EVENT_SIZE;
        let events = chunks.iter().filter_map(|c| decode_event(c)).collect();
        self.pending.drain(..whole);
        Ok(events)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.set_grab(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICES: &str = "I: Bus=0003 Vendor=258a Product=002a Version=0110\nN: Name=\"Gaming Keyboard\"\nP: Phys=usb-0000:0a:00.0-2/input0\nH: Handlers=sysrq kbd leds event7 \nB: PROP=0\nB: EV=120013\nB: KEY=1000000000007 ff9f207ac14057ff febeffdfffefffff fffffffffffffffe\nB: MSC=10\n\nI: Bus=0003 Vendor=1ea7 Product=0064 Version=0110\nN: Name=\"       2.4G Wireless Mouse\"\nH: Handlers=event2 mouse0 \nB: PROP=0\nB: EV=17\nB: KEY=1f0000 0 0 0 0\nB: REL=1943\nB: MSC=10\n\nI: Bus=0019 Vendor=0000 Product=0001 Version=0000\nN: Name=\"Power Button\"\nH: Handlers=kbd event0 \nB: EV=3\nB: KEY=10000000000000 0\n\nN: Name=\"SUPRABBYS Touch\"\nH: Handlers=event30\nB: EV=b\n";

    #[test]
    fn classifies_keyboards_mice_and_skips_own_devices() {
        let devices = parse_devices(DEVICES);
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[0].kind, DeviceKind::Keyboard);
        assert_eq!(devices[0].event, "event7");
        assert_eq!(devices[1].kind, DeviceKind::Mouse);
        assert_eq!(devices[1].name, "2.4G Wireless Mouse");
        assert_eq!(devices[2].kind, DeviceKind::Other);
        assert_eq!(devices[1].path(), PathBuf::from("/dev/input/event2"));
    }

    #[test]
    fn bitmaps_index_from_least_significant_word() {
        assert!(bitmap_has("1f0000 0 0 0 0", 0x110));
        assert!(!bitmap_has("1f0000 0 0 0 0", 0x10f));
        assert!(bitmap_has("1943", 0) && bitmap_has("1943", 1) && bitmap_has("1943", 8));
        assert!(!bitmap_has("1943", 2));
        assert!(!bitmap_has("", 3));
    }

    #[test]
    fn events_encode_and_decode() {
        let bytes = encode_event(EV_REL, REL_X, -7);
        assert_eq!(
            decode_event(&bytes),
            Some(InputEvent {
                kind: EV_REL,
                code: REL_X,
                value: -7
            })
        );
        assert_eq!(decode_event(&bytes[..10]), None);
    }
}
