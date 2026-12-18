//! The keyboard matrix: 10 columns by 8 rows, scanned through the system VIA's port A.
//!
//! A key's *code* is `row << 4 | column` (`INKEY(-n)` uses `code + 1`). Software scanning writes a
//! code to port A and reads bit 7 back (set if that key is down). With the addressable latch's
//! keyboard bit set the hardware auto-scans columns 1-9 and raises CA2 when any key is down there.
//! Row 0, columns 2-9, are the configuration links; they read as "open" (not pressed), which gives
//! MODE 7 and the default disc timing.
//!
//! [`ascii_to_key`] maps a typed character to a key and whether SHIFT is needed (UK layout).

use serde::{Deserialize, Serialize};

pub const SHIFT: u8 = 0x00;
pub const CTRL: u8 = 0x01;
pub const RETURN: u8 = 0x49;
pub const SPACE: u8 = 0x62;
pub const ESCAPE: u8 = 0x70;
pub const DELETE: u8 = 0x59;
pub const TAB: u8 = 0x60;
pub const CAPS_LOCK: u8 = 0x40;
pub const SHIFT_LOCK: u8 = 0x50;
pub const LEFT: u8 = 0x19;
pub const RIGHT: u8 = 0x79;
pub const UP: u8 = 0x39;
pub const DOWN: u8 = 0x29;
pub const COPY: u8 = 0x69;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Keyboard {
    down: Vec<bool>,
}

impl Keyboard {
    pub fn new() -> Self {
        Keyboard {
            down: vec![false; 128],
        }
    }

    pub fn set(&mut self, code: u8, pressed: bool) {
        self.down[(code & 0x7F) as usize] = pressed;
    }

    pub fn pressed(&self, code: u8) -> bool {
        self.down[(code & 0x7F) as usize]
    }

    /// Is any key down in rows 1..=7 (what auto-scan looks at; row 0 is SHIFT, CTRL and the links)?
    pub fn any_key(&self) -> bool {
        (0..128u8).any(|code| code >= 0x10 && code & 0x0F <= 9 && self.down[code as usize])
    }

    /// Is any key down in rows 1..=7 of `column`? (What the keyboard reports through CA2 while
    /// the MOS is scanning a column at a time with auto-scan off.)
    pub fn any_in_column(&self, column: u8) -> bool {
        (1..8u8).any(|row| self.down[(row << 4 | (column & 0x0F)) as usize])
    }

    pub fn release_all(&mut self) {
        self.down.iter_mut().for_each(|d| *d = false);
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

/// Key code for a letter or name on the unshifted layout (the code that produces `c` with no SHIFT).
fn unshifted(c: char) -> Option<u8> {
    Some(match c {
        'a' => 0x41,
        'b' => 0x64,
        'c' => 0x52,
        'd' => 0x32,
        'e' => 0x22,
        'f' => 0x43,
        'g' => 0x53,
        'h' => 0x54,
        'i' => 0x25,
        'j' => 0x45,
        'k' => 0x46,
        'l' => 0x56,
        'm' => 0x65,
        'n' => 0x55,
        'o' => 0x36,
        'p' => 0x37,
        'q' => 0x10,
        'r' => 0x33,
        's' => 0x51,
        't' => 0x23,
        'u' => 0x35,
        'v' => 0x63,
        'w' => 0x21,
        'x' => 0x42,
        'y' => 0x44,
        'z' => 0x61,
        '0' => 0x27,
        '1' => 0x30,
        '2' => 0x31,
        '3' => 0x11,
        '4' => 0x12,
        '5' => 0x13,
        '6' => 0x34,
        '7' => 0x24,
        '8' => 0x15,
        '9' => 0x26,
        '-' => 0x17,
        '^' => 0x18,
        '\\' => 0x78,
        '@' => 0x47,
        '[' => 0x38,
        '_' => 0x28,
        ';' => 0x57,
        ':' => 0x48,
        ']' => 0x58,
        ',' => 0x66,
        '.' => 0x67,
        '/' => 0x68,
        ' ' => SPACE,
        '\n' | '\r' => RETURN,
        '\t' => TAB,
        _ => return None,
    })
}

/// Map a typed character to (key code, shift needed).
pub fn ascii_to_key(c: char) -> Option<(u8, bool)> {
    if c.is_ascii_uppercase() {
        return unshifted(c.to_ascii_lowercase()).map(|k| (k, true));
    }
    if let Some(k) = unshifted(c) {
        return Some((k, false));
    }
    let base = match c {
        '!' => '1',
        '"' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '&' => '6',
        '\'' => '7',
        '(' => '8',
        ')' => '9',
        '=' => '-',
        '~' => '^',
        '|' => '\\',
        '+' => ';',
        '*' => ':',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '{' => '[',
        '}' => ']',
        '£' => '_',
        _ => return None,
    };
    unshifted(base).map(|k| (k, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_down_and_up() {
        let mut k = Keyboard::new();
        assert!(!k.pressed(0x41));
        k.set(0x41, true);
        assert!(k.pressed(0x41));
        k.set(0x41, false);
        assert!(!k.pressed(0x41));
    }

    #[test]
    fn auto_scan_ignores_row_zero() {
        let mut k = Keyboard::new();
        k.set(SHIFT, true);
        k.set(CTRL, true);
        assert!(!k.any_key(), "row 0 is SHIFT/CTRL");
        k.set(0x41, true); // A: row 4, column 1
        assert!(k.any_key());
        assert!(k.any_in_column(1));
        assert!(!k.any_in_column(2));
        k.release_all();
        assert!(!k.any_key());
    }

    #[test]
    fn inkey_numbers_match_known_keys() {
        // INKEY(-n) tests code n-1.
        assert_eq!(unshifted('a').unwrap() + 1, 66);
        assert_eq!(unshifted('z').unwrap() + 1, 98);
        assert_eq!(SPACE + 1, 99);
        assert_eq!(ESCAPE + 1, 113);
        assert_eq!(unshifted('q').unwrap() + 1, 17);
        assert_eq!(RETURN + 1, 74);
    }

    #[test]
    fn every_typable_key_has_a_unique_code() {
        let mut seen = std::collections::HashSet::new();
        for c in "abcdefghijklmnopqrstuvwxyz0123456789-^\\@[_;:],./ ".chars() {
            assert!(seen.insert(unshifted(c).unwrap()), "{c}");
        }
    }

    #[test]
    fn ascii_mapping_uses_shift_where_the_bbc_does() {
        assert_eq!(ascii_to_key('a'), Some((0x41, false)));
        assert_eq!(ascii_to_key('A'), Some((0x41, true)));
        assert_eq!(ascii_to_key('"'), Some((0x31, true)));
        assert_eq!(ascii_to_key('*'), Some((0x48, true)));
        assert_eq!(ascii_to_key('+'), Some((0x57, true)));
        assert_eq!(ascii_to_key('\n'), Some((RETURN, false)));
        assert_eq!(ascii_to_key('\u{1}'), None);
    }
}
