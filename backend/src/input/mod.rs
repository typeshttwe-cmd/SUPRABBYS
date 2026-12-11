//! Keyboard and mouse to touch mapping.
//!
//! Method: physical devices are read from evdev and, while the player has
//! captured input, grabbed exclusively; bound keys and mouse motion become
//! multi-touch on a virtual uinput touchscreen that the compositor routes to
//! the Android window, which Waydroid forwards to Android as touch input.
//! No ADB round trip and no Android-side component are involved, so latency
//! is one compositor frame plus Waydroid's own input path. Nothing inside
//! Android or the game is modified.

pub mod evdev;
pub mod keymap;
pub mod keys;
pub mod session;
pub mod uinput;

pub use keymap::{standoff2_template, Control, KeyMap, Mapper, TouchOp};
pub use session::{InputSession, InputStatus};
