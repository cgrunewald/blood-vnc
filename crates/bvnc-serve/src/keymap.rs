//! A keyboard of our own for Wayland: an American one, with room for what it lacks.
use crate::keys::is_shift;
use std::collections::HashMap;
use std::fmt::Write;

/// Codes as Linux numbers keys, with what they give alone and with Shift.
const ROWS: [(u32, &str, &str); 4] = [(2, "1234567890-=", "!@#$%^&*()_+"), (16, "qwertyuiop[]", "QWERTYUIOP{}"), (30, "asdfghjkl;'`", "ASDFGHJKL:\"~"), (43, "\\zxcvbnm,./", "|ZXCVBNM<>?")];
const NAMED: [(u32, u32, &str); 49] = [
    (1, 0xff1b, "Escape"), (14, 0xff08, "BackSpace"), (15, 0xff09, "Tab"), (28, 0xff0d, "Return"), (29, 0xffe3, "Control_L"), (42, 0xffe1, "Shift_L"), (54, 0xffe2, "Shift_R"), (55, 0xffaa, "KP_Multiply"),
    (56, 0xffe9, "Alt_L"), (57, 0x20, "space"), (70, 0xff14, "Scroll_Lock"), (71, 0xffb7, "KP_7"), (72, 0xffb8, "KP_8"), (73, 0xffb9, "KP_9"), (74, 0xffad, "KP_Subtract"), (75, 0xffb4, "KP_4"),
    (76, 0xffb5, "KP_5"), (77, 0xffb6, "KP_6"), (78, 0xffab, "KP_Add"), (79, 0xffb1, "KP_1"), (80, 0xffb2, "KP_2"), (81, 0xffb3, "KP_3"), (82, 0xffb0, "KP_0"), (83, 0xffae, "KP_Decimal"), (96, 0xff8d, "KP_Enter"),
    (97, 0xffe4, "Control_R"), (98, 0xffaf, "KP_Divide"), (99, 0xff61, "Print"), (100, 0xffea, "Alt_R"), (102, 0xff50, "Home"), (103, 0xff52, "Up"), (104, 0xff55, "Prior"), (105, 0xff51, "Left"), (106, 0xff53, "Right"),
    (107, 0xff57, "End"), (108, 0xff54, "Down"), (109, 0xff56, "Next"), (110, 0xff63, "Insert"), (111, 0xffff, "Delete"), (119, 0xff13, "Pause"), (125, 0xffeb, "Super_L"), (126, 0xffec, "Super_R"), (127, 0xff67, "Menu"),
    (113, 0x1008_ff12, "XF86AudioMute"), (114, 0x1008_ff11, "XF86AudioLowerVolume"), (115, 0x1008_ff13, "XF86AudioRaiseVolume"), (163, 0x1008_ff17, "XF86AudioNext"), (164, 0x1008_ff14, "XF86AudioPlay"), (165, 0x1008_ff16, "XF86AudioPrev"),
];
/// Codes for what the keyboard lacks.
const SPARE: std::ops::Range<u32> = 200..239;
const SHIFT: u32 = 1;

pub struct Keys {
    /// From a keysym to its code and whether it needs Shift, if that matters.
    known: HashMap<u32, (u32, Option<bool>)>,
    lent: Vec<u32>,
    next: usize,
    down: HashMap<u32, u32>,
}

/// What to do for a key.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub code: u32,
    pub new_keymap: bool,
    /// The modifiers to have just for this key.
    pub mods_for_it: Option<u32>,
    pub mods_changed: bool,
}

fn function(n: u32) -> u32 {
    match n {
        1..=10 => 58 + n,
        11 | 12 => 76 + n,
        _ => 170 + n,
    }
}

/// Meta counts as Super, and the key for a third level as Alt: there is none here.
fn same(keysym: u32) -> u32 {
    match keysym {
        0xffe7 => 0xffeb,
        0xffe8 => 0xffec,
        0xfe03 => 0xffea,
        0xfe20 => 0xff09,
        k => k,
    }
}

impl Keys {
    pub fn new() -> Keys {
        let mut known = HashMap::new();
        for (first, plain, shifted) in ROWS {
            for (i, (p, s)) in plain.chars().zip(shifted.chars()).enumerate() {
                known.insert(p as u32, (first + i as u32, Some(false)));
                known.insert(s as u32, (first + i as u32, Some(true)));
            }
        }
        NAMED.iter().for_each(|(code, sym, _)| _ = known.insert(*sym, (*code, None)));
        (1..=24).for_each(|n| _ = known.insert(0xffbd + n, (function(n), None)));
        Keys { known, lent: vec![], next: 0, down: HashMap::new() }
    }

    pub fn mods(&self) -> u32 {
        self.down.keys().map(|k| match k {
            0xffe1 | 0xffe2 => SHIFT,
            0xffe3 | 0xffe4 => 4,
            0xffe9 | 0xffea => 8,
            0xffeb | 0xffec => 64,
            _ => 0,
        }).fold(0, |a, b| a | b)
    }

    pub fn press(&mut self, keysym: u32) -> Option<Hit> {
        let keysym = same(keysym);
        // Letters come as they are meant, so Caps Lock and Num Lock have nothing to do here.
        if matches!(keysym, 0xffe5 | 0xffe6 | 0xff7f) {
            return None;
        }
        let (mut new_keymap, before) = (false, self.mods());
        let (code, wants) = match self.known.get(&keysym) {
            Some(k) => *k,
            None => {
                new_keymap = true;
                (self.lend(keysym)?, None)
            }
        };
        self.down.insert(keysym, code);
        let mods = self.mods();
        let right = match wants {
            Some(true) => mods | SHIFT,
            Some(false) => mods & !SHIFT,
            None => mods,
        };
        Some(Hit { code, new_keymap, mods_for_it: (right != mods).then_some(right), mods_changed: mods != before || is_shift(keysym) })
    }

    pub fn release(&mut self, keysym: u32) -> Option<Hit> {
        let before = self.mods();
        let code = self.down.remove(&same(keysym))?;
        Some(Hit { code, new_keymap: false, mods_for_it: None, mods_changed: self.mods() != before })
    }

    fn lend(&mut self, keysym: u32) -> Option<u32> {
        let free = |k: &u32| !self.down.contains_key(k);
        let at = if self.lent.len() < SPARE.len() { self.lent.len() } else { (0..SPARE.len()).map(|i| (self.next + i) % SPARE.len()).find(|i| free(&self.lent[*i]))? };
        if at == self.lent.len() {
            self.lent.push(keysym);
        } else {
            self.known.remove(&std::mem::replace(&mut self.lent[at], keysym));
        }
        self.next = (at + 1) % SPARE.len();
        let code = SPARE.start + at as u32;
        self.known.insert(keysym, (code, None));
        Some(code)
    }

    /// For libxkbcommon and, through Xwayland, xkbcomp.
    pub fn keymap(&self) -> String {
        let mut keys: Vec<(u32, String)> = vec![];
        for (first, plain, shifted) in ROWS {
            keys.extend(plain.chars().zip(shifted.chars()).enumerate().map(|(i, (p, s))| (first + i as u32, format!("U{:04X}, U{:04X}", p as u32, s as u32))));
        }
        keys.extend(NAMED.iter().map(|(code, _, name)| (*code, (*name).to_owned())));
        keys.extend((1..=24).map(|n| (function(n), format!("F{n}"))));
        keys.extend(self.lent.iter().enumerate().map(|(i, k)| (SPARE.start + i as u32, match *k {
            0x0100_0000.. if *k < 0x0111_0000 => format!("U{:04X}", k - 0x0100_0000),
            0x20..=0xff => format!("U{k:04X}"),
            _ => format!("0x{k:x}"),
        })));
        let (mut codes, mut symbols) = (String::new(), String::new());
        for (code, s) in keys {
            _ = writeln!(codes, "<I{code}> = {};", code + 8);
            _ = writeln!(symbols, "key <I{code}> {{ [ {s} ] }};");
        }
        format!(
            "xkb_keymap {{\nxkb_keycodes \"bvnc\" {{\nminimum = 8;\nmaximum = 255;\n{codes}}};\nxkb_types \"bvnc\" {{ include \"complete\" }};\nxkb_compatibility \"bvnc\" {{ include \"complete\" }};\n\
             xkb_symbols \"bvnc\" {{\nname[group1] = \"bvnc\";\n{symbols}modifier_map Shift {{ <I42>, <I54> }};\nmodifier_map Control {{ <I29>, <I97> }};\nmodifier_map Mod1 {{ <I56>, <I100> }};\nmodifier_map Mod4 {{ <I125>, <I126> }};\n}};\n}};\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_clients_send_them() {
        let mut k = Keys::new();
        let hit = |code, mods_for_it, mods_changed| Some(Hit { code, new_keymap: false, mods_for_it, mods_changed });
        assert_eq!(k.press('a' as u32), hit(30, None, false));
        assert_eq!(k.release('a' as u32), hit(30, None, false));
        assert_eq!(k.press('A' as u32), hit(30, Some(SHIFT), false), "without Shift");
        k.release('A' as u32);
        assert_eq!(k.press(0xffe1), hit(42, None, true));
        assert_eq!(k.mods(), SHIFT);
        assert_eq!(k.press('?' as u32), hit(53, None, false));
        assert_eq!(k.press('1' as u32), hit(2, Some(0), false), "Shift kept for a key that is its own here");
        assert_eq!(k.release(0xffe1), hit(42, None, true));
        assert_eq!(k.press(0xffe5), None);
        assert_eq!(k.release(0xffe5), None);
    }

    #[test]
    fn what_it_lacks_is_lent() {
        let mut k = Keys::new();
        let euro = k.press(0x0100_20ac).unwrap();
        assert!(euro.new_keymap && SPARE.contains(&euro.code));
        assert!(k.keymap().contains("[ U20AC ]"));
        k.release(0x0100_20ac);
        assert!(!k.press(0x0100_20ac).unwrap().new_keymap, "it stays");
        for c in 0..60 {
            k.press(0x0100_4e00 + c).unwrap();
            k.release(0x0100_4e00 + c);
        }
        assert_eq!(k.press(0x0100_20ac).unwrap().code, euro.code, "one that is held is not taken away");
        assert_eq!(k.lent.len(), SPARE.len());
    }

    #[test]
    fn no_code_twice() {
        let all: Vec<u32> = ROWS.iter().flat_map(|r| (0..r.1.len() as u32).map(|i| r.0 + i)).chain(NAMED.iter().map(|n| n.0)).chain((1..=24).map(function)).collect();
        let one: std::collections::HashSet<_> = all.iter().collect();
        assert_eq!(one.len(), all.len());
    }
}
