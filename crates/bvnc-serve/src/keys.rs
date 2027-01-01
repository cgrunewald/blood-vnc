//! Keysyms: X11's numbers for keys, which VNC uses.
#![cfg_attr(target_os = "macos", allow(dead_code))]

#[cfg(target_os = "macos")]
/// The character that a keysym stands for, if it is one.
pub fn character(keysym: u32) -> Option<char> {
    match keysym {
        0x20..=0x7e | 0xa0..=0xff => char::from_u32(keysym),
        0x0100_0100..=0x0110_ffff => char::from_u32(keysym - 0x0100_0000),
        // The euro sign has an older number of its own, and so have the keys of the number pad.
        0x20ac => Some('€'),
        0xffaa..=0xffb9 => char::from_u32(keysym - 0xff80),
        _ => None,
    }
}

/// Shift, Control, Caps Lock, Meta, Alt, Super, Hyper, and the one for a third level.
pub fn is_modifier(keysym: u32) -> bool {
    matches!(keysym, 0xffe1..=0xffee | 0xfe03)
}

pub fn is_shift(keysym: u32) -> bool {
    matches!(keysym, 0xffe1 | 0xffe2)
}
