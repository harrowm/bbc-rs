//! PC keys to BBC keyboard matrix codes, by *physical position* (so SHIFT+1 is still the key
//! labelled `1`, whatever it types on the PC).
//!
//! The BBC's shifted symbols are not the same as a PC's, so the mapping is positional: the key
//! where the BBC has `-` is the PC's `-`, the BBC's `^` is the PC's `=`, `@` is the backtick, and
//! so on. F1-F10 are the BBC's f0-f9; End is COPY; Backspace is DELETE; Insert is the BBC's `_`.

use eframe::egui::Key;

use crate::machine::keyboard as k;

/// The matrix code for a host key, or `None` if it has no BBC equivalent.
pub fn matrix_code(key: Key) -> Option<u8> {
    use Key::*;
    Some(match key {
        A => 0x41,
        B => 0x64,
        C => 0x52,
        D => 0x32,
        E => 0x22,
        F => 0x43,
        G => 0x53,
        H => 0x54,
        I => 0x25,
        J => 0x45,
        K => 0x46,
        L => 0x56,
        M => 0x65,
        N => 0x55,
        O => 0x36,
        P => 0x37,
        Q => 0x10,
        R => 0x33,
        S => 0x51,
        T => 0x23,
        U => 0x35,
        V => 0x63,
        W => 0x21,
        X => 0x42,
        Y => 0x44,
        Z => 0x61,
        Num0 => 0x27,
        Num1 => 0x30,
        Num2 => 0x31,
        Num3 => 0x11,
        Num4 => 0x12,
        Num5 => 0x13,
        Num6 => 0x34,
        Num7 => 0x24,
        Num8 => 0x15,
        Num9 => 0x26,
        Minus => 0x17,
        Equals => 0x18,
        Backslash => 0x78,
        Backtick => 0x47,
        OpenBracket => 0x38,
        CloseBracket => 0x58,
        Semicolon => 0x57,
        Quote => 0x48,
        Comma => 0x66,
        Period => 0x67,
        Slash => 0x68,
        Insert => 0x28,
        Space => k::SPACE,
        Enter => k::RETURN,
        Tab => k::TAB,
        Backspace => k::DELETE,
        Escape => k::ESCAPE,
        CapsLock => k::CAPS_LOCK,
        End => k::COPY,
        ArrowLeft => k::LEFT,
        ArrowRight => k::RIGHT,
        ArrowUp => k::UP,
        ArrowDown => k::DOWN,
        F1 => 0x20,
        F2 => 0x71,
        F3 => 0x72,
        F4 => 0x73,
        F5 => 0x14,
        F6 => 0x74,
        F7 => 0x75,
        F8 => 0x16,
        F9 => 0x76,
        F10 => 0x77,
        _ => return None,
    })
}

/// Does this key type a character on the host (so the character, not the position, can decide)?
pub fn produces_text(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        A | B
            | C
            | D
            | E
            | F
            | G
            | H
            | I
            | J
            | K
            | L
            | M
            | N
            | O
            | P
            | Q
            | R
            | S
            | T
            | U
            | V
            | W
            | X
            | Y
            | Z
            | Num0
            | Num1
            | Num2
            | Num3
            | Num4
            | Num5
            | Num6
            | Num7
            | Num8
            | Num9
            | Minus
            | Equals
            | Backslash
            | Backtick
            | OpenBracket
            | CloseBracket
            | Semicolon
            | Quote
            | Comma
            | Period
            | Slash
            | Space
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_map_to_the_bbc_matrix() {
        assert_eq!(matrix_code(Key::A), Some(0x41));
        assert_eq!(matrix_code(Key::Z), Some(0x61));
        assert_eq!(matrix_code(Key::Space), Some(k::SPACE));
        assert_eq!(matrix_code(Key::Enter), Some(k::RETURN));
    }

    #[test]
    fn every_mapped_key_has_a_distinct_code() {
        let keys = [
            Key::A,
            Key::B,
            Key::C,
            Key::D,
            Key::E,
            Key::F,
            Key::G,
            Key::H,
            Key::I,
            Key::J,
            Key::K,
            Key::L,
            Key::M,
            Key::N,
            Key::O,
            Key::P,
            Key::Q,
            Key::R,
            Key::S,
            Key::T,
            Key::U,
            Key::V,
            Key::W,
            Key::X,
            Key::Y,
            Key::Z,
            Key::Num0,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Minus,
            Key::Equals,
            Key::Backslash,
            Key::Backtick,
            Key::OpenBracket,
            Key::CloseBracket,
            Key::Semicolon,
            Key::Quote,
            Key::Comma,
            Key::Period,
            Key::Slash,
            Key::Insert,
            Key::Space,
            Key::Enter,
            Key::Tab,
            Key::Backspace,
            Key::Escape,
            Key::CapsLock,
            Key::End,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::F1,
            Key::F2,
            Key::F3,
            Key::F4,
            Key::F5,
            Key::F6,
            Key::F7,
            Key::F8,
            Key::F9,
            Key::F10,
        ];
        let mut seen = std::collections::HashSet::new();
        for key in keys {
            let code = matrix_code(key).unwrap_or_else(|| panic!("{key:?} unmapped"));
            assert!(seen.insert(code), "{key:?} duplicates code {code:02X}");
        }
    }

    #[test]
    fn only_printing_keys_produce_text() {
        assert!(produces_text(Key::Num8) && produces_text(Key::Semicolon));
        assert!(
            !produces_text(Key::Enter) && !produces_text(Key::F1) && !produces_text(Key::ArrowUp)
        );
    }

    #[test]
    fn typed_symbols_map_by_character() {
        // `*` is SHIFT + the BBC's `:` key, `!` is SHIFT + 1, however the host produced them.
        assert_eq!(k::ascii_to_key('*').map(|(_, s)| s), Some(true));
        assert_eq!(
            k::ascii_to_key('!'),
            Some((matrix_code(Key::Num1).unwrap(), true))
        );
        assert_eq!(k::ascii_to_key(':').map(|(_, s)| s), Some(false));
    }

    #[test]
    fn unmapped_keys_return_none() {
        assert_eq!(matrix_code(Key::F11), None);
        assert_eq!(matrix_code(Key::PageUp), None);
    }
}
