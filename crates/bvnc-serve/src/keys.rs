//! Keysyms: X11's numbers for keys, which VNC uses.

/// Shift, Control, Caps Lock, Meta, Alt, Super, Hyper, and the one for a third level.
pub fn is_modifier(keysym: u32) -> bool {
    matches!(keysym, 0xffe1..=0xffee | 0xfe03)
}

pub fn is_shift(keysym: u32) -> bool {
    matches!(keysym, 0xffe1 | 0xffe2)
}
