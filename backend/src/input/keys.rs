//! Linux input key/button codes (`linux/input-event-codes.h`) and the names
//! used for them in key-mapping profiles.

pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
pub const BTN_SIDE: u16 = 0x113;
pub const BTN_EXTRA: u16 = 0x114;
pub const BTN_TOUCH: u16 = 0x14a;
pub const BTN_TOOL_FINGER: u16 = 0x145;

pub const KEY_ESC: u16 = 1;
pub const KEY_LEFTCTRL: u16 = 29;
pub const KEY_LEFTALT: u16 = 56;
pub const KEY_RIGHTCTRL: u16 = 97;
pub const KEY_RIGHTALT: u16 = 100;
pub const KEY_F12: u16 = 88;

/// Wheel directions are mapped as pseudo keys so a profile can bind them.
pub const WHEEL_UP: u16 = 0x2f0;
pub const WHEEL_DOWN: u16 = 0x2f1;

const NAMES: &[(&str, u16)] = &[
    ("ESC", 1),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("0", 11),
    ("MINUS", 12),
    ("EQUAL", 13),
    ("BACKSPACE", 14),
    ("TAB", 15),
    ("Q", 16),
    ("W", 17),
    ("E", 18),
    ("R", 19),
    ("T", 20),
    ("Y", 21),
    ("U", 22),
    ("I", 23),
    ("O", 24),
    ("P", 25),
    ("LEFTBRACE", 26),
    ("RIGHTBRACE", 27),
    ("ENTER", 28),
    ("LEFTCTRL", 29),
    ("A", 30),
    ("S", 31),
    ("D", 32),
    ("F", 33),
    ("G", 34),
    ("H", 35),
    ("J", 36),
    ("K", 37),
    ("L", 38),
    ("SEMICOLON", 39),
    ("APOSTROPHE", 40),
    ("GRAVE", 41),
    ("LEFTSHIFT", 42),
    ("BACKSLASH", 43),
    ("Z", 44),
    ("X", 45),
    ("C", 46),
    ("V", 47),
    ("B", 48),
    ("N", 49),
    ("M", 50),
    ("COMMA", 51),
    ("DOT", 52),
    ("SLASH", 53),
    ("RIGHTSHIFT", 54),
    ("LEFTALT", 56),
    ("SPACE", 57),
    ("CAPSLOCK", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("F11", 87),
    ("F12", 88),
    ("RIGHTCTRL", 97),
    ("RIGHTALT", 100),
    ("HOME", 102),
    ("UP", 103),
    ("PAGEUP", 104),
    ("LEFT", 105),
    ("RIGHT", 106),
    ("END", 107),
    ("DOWN", 108),
    ("PAGEDOWN", 109),
    ("INSERT", 110),
    ("DELETE", 111),
    ("MOUSE_LEFT", BTN_LEFT),
    ("MOUSE_RIGHT", BTN_RIGHT),
    ("MOUSE_MIDDLE", BTN_MIDDLE),
    ("MOUSE_BACK", BTN_SIDE),
    ("MOUSE_FORWARD", BTN_EXTRA),
    ("WHEEL_UP", WHEEL_UP),
    ("WHEEL_DOWN", WHEEL_DOWN),
];

/// Code for a profile key name (case-insensitive), e.g. `W`, `SPACE`,
/// `MOUSE_LEFT`.
pub fn code(name: &str) -> Option<u16> {
    let upper = name.trim().to_ascii_uppercase();
    NAMES.iter().find(|(n, _)| *n == upper).map(|(_, c)| *c)
}

pub fn name(code: u16) -> Option<&'static str> {
    NAMES.iter().find(|(_, c)| *c == code).map(|(n, _)| *n)
}

/// Every bindable name, for the key-mapping editor.
pub fn all_names() -> Vec<&'static str> {
    NAMES.iter().map(|(n, _)| *n).collect()
}

pub fn is_mouse_button(code: u16) -> bool {
    (BTN_LEFT..=BTN_EXTRA).contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_are_unique() {
        for (n, c) in NAMES {
            assert_eq!(code(n), Some(*c));
            assert_eq!(name(*c), Some(*n));
        }
        assert_eq!(code(" w "), Some(17));
        assert_eq!(code("nope"), None);
        let mut codes: Vec<u16> = NAMES.iter().map(|(_, c)| *c).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), NAMES.len());
    }
}
