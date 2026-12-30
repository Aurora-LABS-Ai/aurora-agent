//! A GPUI keystroke as the key events Chromium expects on Windows. Typed text
//! (any layout, any input method) does not come through here: it arrives as
//! text and is committed.
use cef::{KeyEvent, KeyEventType};

const SHIFT: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;

#[derive(Clone, Copy, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

impl Modifiers {
    pub fn flags(self) -> u32 {
        (if self.shift { SHIFT } else { 0 })
            | (if self.control { CONTROL } else { 0 })
            | (if self.alt { ALT } else { 0 })
    }
}

/// The Windows virtual-key code of a key by GPUI's name for it.
pub fn key_code(key: &str) -> Option<i32> {
    let code = match key {
        "backspace" => 8,
        "tab" => 9,
        "enter" => 13,
        "escape" => 27,
        "space" => 32,
        "pageup" => 33,
        "pagedown" => 34,
        "end" => 35,
        "home" => 36,
        "left" => 37,
        "up" => 38,
        "right" => 39,
        "down" => 40,
        "insert" => 45,
        "delete" => 46,
        ";" => 186,
        "=" => 187,
        "," => 188,
        "-" => 189,
        "." => 190,
        "/" => 191,
        "`" => 192,
        "[" => 219,
        "\\" => 220,
        "]" => 221,
        "'" => 222,
        _ => {
            if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<i32>().ok()) {
                return (1..=12).contains(&n).then_some(111 + n);
            }
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as i32,
                _ => return None,
            }
        }
    };
    Some(code)
}

fn event(kind: KeyEventType, code: i32, character: u16, modifiers: u32) -> KeyEvent {
    KeyEvent {
        size: std::mem::size_of::<cef::sys::_cef_key_event_t>(),
        type_: kind,
        modifiers,
        windows_key_code: code,
        native_key_code: 0,
        is_system_key: i32::from(modifiers & ALT != 0 && modifiers & CONTROL == 0),
        character,
        unmodified_character: character,
        focus_on_editable_field: 0,
    }
}

/// Key down, and the character for Enter and Tab, which pages expect.
pub fn down(key: &str, modifiers: Modifiers) -> Vec<KeyEvent> {
    let Some(code) = key_code(key) else { return Vec::new(); };
    let flags = modifiers.flags();
    let mut events = vec![event(KeyEventType::RAWKEYDOWN, code, 0, flags)];
    if key == "enter" && !modifiers.control && !modifiers.alt {
        events.push(event(KeyEventType::CHAR, code, 13, flags));
    }
    events
}

pub fn up(key: &str, modifiers: Modifiers) -> Option<KeyEvent> {
    key_code(key).map(|code| event(KeyEventType::KEYUP, code, 0, modifiers.flags()))
}

#[cfg(test)]
mod tests {
    use super::key_code;

    #[test]
    fn keys_have_windows_codes() {
        assert_eq!((key_code("a"), key_code("7"), key_code("enter"), key_code("f5")), (Some(65), Some(55), Some(13), Some(116)));
        assert_eq!((key_code("ওয়"), key_code("é"), key_code("f13")), (None, None, None));
    }
}
