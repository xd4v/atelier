//! The bytes a keystroke sends to the program in the terminal, as xterm does. Text typed normally
//! arrives through the view's text input instead; this covers what text cannot: named keys, and
//! Control combinations. Command is never here: it belongs to the app's shortcuts.

/// A key, as the view saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A character key, lowercase: `Char('c')` with Control is Ctrl-C.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F12.
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// The terminal modes that change what a key sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: arrows, Home and End send `ESC O x` instead of `ESC [ x`.
    pub app_cursor: bool,
}

/// The bytes for a keystroke, or `None` when it sends nothing (it is text, or not a terminal key).
pub fn encode(key: Key, mods: Mods, modes: Modes) -> Option<Vec<u8>> {
    let bytes = |s: &str| Some(s.as_bytes().to_vec());
    let meta = |s: &str| if mods.alt { Some([b"\x1b", s.as_bytes()].concat()) } else { bytes(s) };
    // xterm's modifier parameter: 1, plus 1 for Shift, 2 for Alt, 4 for Control.
    let modifier = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let modified = modifier > 1;
    // Arrows, Home, End and F1 to F4: `ESC [ 1 ; m x` when modified, else `ESC [ x` or `ESC O x`.
    let cursor = |final_byte: char, application: bool| {
        if modified {
            bytes(&format!("\x1b[1;{modifier}{final_byte}"))
        } else if application {
            bytes(&format!("\x1bO{final_byte}"))
        } else {
            bytes(&format!("\x1b[{final_byte}"))
        }
    };
    let tilde = |number: u8| match modified {
        true => bytes(&format!("\x1b[{number};{modifier}~")),
        false => bytes(&format!("\x1b[{number}~")),
    };

    match key {
        Key::Char(c) if mods.ctrl => control(c).map(|byte| vec![byte]),
        Key::Char(_) => None,
        Key::Enter => meta("\r"),
        Key::Tab if mods.shift => bytes("\x1b[Z"),
        Key::Tab => meta("\t"),
        Key::Backspace if mods.ctrl => bytes("\x08"),
        Key::Backspace => meta("\x7f"),
        Key::Escape => meta("\x1b"),
        Key::Up => cursor('A', modes.app_cursor),
        Key::Down => cursor('B', modes.app_cursor),
        Key::Right => cursor('C', modes.app_cursor),
        Key::Left => cursor('D', modes.app_cursor),
        Key::Home => cursor('H', modes.app_cursor),
        Key::End => cursor('F', modes.app_cursor),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => cursor((b'P' + n - 1) as char, true),
        Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n) - 5]),
        Key::F(_) => None,
    }
}

/// The control byte for a character with Control held, as xterm sends it.
fn control(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        ' ' | '@' | '2' => Some(0x00),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '/' | '_' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
    const SHIFT: Mods = Mods { shift: true, alt: false, ctrl: false };
    const ALT: Mods = Mods { shift: false, alt: true, ctrl: false };
    const CTRL: Mods = Mods { shift: false, alt: false, ctrl: true };
    const CTRL_SHIFT: Mods = Mods { shift: true, alt: false, ctrl: true };
    const NORMAL: Modes = Modes { app_cursor: false };
    const APP: Modes = Modes { app_cursor: true };

    fn sends(key: Key, mods: Mods, modes: Modes) -> Option<String> {
        encode(key, mods, modes).map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn control_letters_and_punctuation() {
        assert_eq!(sends(Key::Char('c'), CTRL, NORMAL).as_deref(), Some("\x03"));
        assert_eq!(sends(Key::Char('a'), CTRL, NORMAL).as_deref(), Some("\x01"));
        assert_eq!(sends(Key::Char('z'), CTRL, NORMAL).as_deref(), Some("\x1a"));
        assert_eq!(sends(Key::Char(' '), CTRL, NORMAL).as_deref(), Some("\x00"));
        assert_eq!(sends(Key::Char('['), CTRL, NORMAL).as_deref(), Some("\x1b"));
        assert_eq!(sends(Key::Char('\\'), CTRL, NORMAL).as_deref(), Some("\x1c"));
        assert_eq!(sends(Key::Char(']'), CTRL, NORMAL).as_deref(), Some("\x1d"));
        assert_eq!(sends(Key::Char('/'), CTRL, NORMAL).as_deref(), Some("\x1f"));
        assert_eq!(sends(Key::Char('c'), CTRL_SHIFT, NORMAL).as_deref(), Some("\x03"));
    }

    #[test]
    fn plain_characters_are_text_not_keys() {
        assert_eq!(sends(Key::Char('a'), NONE, NORMAL), None);
        assert_eq!(sends(Key::Char('A'), SHIFT, NORMAL), None);
        // Option composes characters on macOS: they arrive as text.
        assert_eq!(sends(Key::Char('o'), ALT, NORMAL), None);
        assert_eq!(sends(Key::Char('1'), CTRL, NORMAL), None);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(sends(Key::Enter, NONE, NORMAL).as_deref(), Some("\r"));
        assert_eq!(sends(Key::Enter, ALT, NORMAL).as_deref(), Some("\x1b\r"));
        assert_eq!(sends(Key::Tab, NONE, NORMAL).as_deref(), Some("\t"));
        assert_eq!(sends(Key::Tab, SHIFT, NORMAL).as_deref(), Some("\x1b[Z"));
        assert_eq!(sends(Key::Backspace, NONE, NORMAL).as_deref(), Some("\x7f"));
        assert_eq!(sends(Key::Backspace, CTRL, NORMAL).as_deref(), Some("\x08"));
        assert_eq!(sends(Key::Backspace, ALT, NORMAL).as_deref(), Some("\x1b\x7f"));
        assert_eq!(sends(Key::Escape, NONE, NORMAL).as_deref(), Some("\x1b"));
    }

    #[test]
    fn arrows_follow_the_cursor_mode() {
        assert_eq!(sends(Key::Up, NONE, NORMAL).as_deref(), Some("\x1b[A"));
        assert_eq!(sends(Key::Down, NONE, APP).as_deref(), Some("\x1bOB"));
        assert_eq!(sends(Key::Right, NONE, NORMAL).as_deref(), Some("\x1b[C"));
        assert_eq!(sends(Key::Left, NONE, APP).as_deref(), Some("\x1bOD"));
        assert_eq!(sends(Key::Home, NONE, NORMAL).as_deref(), Some("\x1b[H"));
        assert_eq!(sends(Key::End, NONE, APP).as_deref(), Some("\x1bOF"));
    }

    #[test]
    fn modified_cursor_keys_carry_the_xterm_modifier() {
        // 1 + shift 1 + alt 2 + ctrl 4, the same in either cursor mode.
        assert_eq!(sends(Key::Up, SHIFT, NORMAL).as_deref(), Some("\x1b[1;2A"));
        assert_eq!(sends(Key::Left, ALT, APP).as_deref(), Some("\x1b[1;3D"));
        assert_eq!(sends(Key::Right, CTRL, NORMAL).as_deref(), Some("\x1b[1;5C"));
        assert_eq!(sends(Key::End, CTRL_SHIFT, NORMAL).as_deref(), Some("\x1b[1;6F"));
    }

    #[test]
    fn tilde_keys() {
        assert_eq!(sends(Key::Insert, NONE, NORMAL).as_deref(), Some("\x1b[2~"));
        assert_eq!(sends(Key::Delete, NONE, NORMAL).as_deref(), Some("\x1b[3~"));
        assert_eq!(sends(Key::PageUp, NONE, NORMAL).as_deref(), Some("\x1b[5~"));
        assert_eq!(sends(Key::PageDown, SHIFT, NORMAL).as_deref(), Some("\x1b[6;2~"));
    }

    #[test]
    fn function_keys() {
        assert_eq!(sends(Key::F(1), NONE, NORMAL).as_deref(), Some("\x1bOP"));
        assert_eq!(sends(Key::F(4), NONE, NORMAL).as_deref(), Some("\x1bOS"));
        assert_eq!(sends(Key::F(2), CTRL, NORMAL).as_deref(), Some("\x1b[1;5Q"));
        assert_eq!(sends(Key::F(5), NONE, NORMAL).as_deref(), Some("\x1b[15~"));
        assert_eq!(sends(Key::F(10), NONE, NORMAL).as_deref(), Some("\x1b[21~"));
        assert_eq!(sends(Key::F(12), SHIFT, NORMAL).as_deref(), Some("\x1b[24;2~"));
        assert_eq!(sends(Key::F(13), NONE, NORMAL), None);
    }
}
