//! The bytes the keyboard, a paste and the mouse send to the program in the terminal, as xterm does.
//! Text typed normally arrives through the view's text input instead; keys here cover what text
//! cannot: named keys, and Control combinations. Command is never here: it belongs to the app.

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

/// The terminal modes that change what input sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: arrows, Home and End send `ESC O x` instead of `ESC [ x`.
    pub app_cursor: bool,
    /// The program wants pastes wrapped in `ESC [200~` and `ESC [201~`.
    pub bracketed_paste: bool,
    /// What mouse events the program asked for.
    pub mouse: MouseMode,
    /// Mouse reports as `ESC [<b;x;yM` (1006) rather than the old byte form.
    pub sgr_mouse: bool,
    /// The old byte form with UTF-8 coordinates (1005), so columns past 223 still fit.
    pub utf8_mouse: bool,
    /// A full-screen program (`vim`, `less`) owns the screen; it has no scrollback.
    pub alt_screen: bool,
    /// On the full screen without mouse reporting, the wheel sends arrow keys (1007).
    pub alternate_scroll: bool,
    /// The program asked for the kitty keyboard protocol (`CSI > 1 u`, as pi, Claude Code and
    /// Codex do): it tells Shift-Enter from Enter, Ctrl-I from Tab.
    pub disambiguate: bool,
}

/// The mouse events a program asked to receive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseMode {
    /// None: the mouse selects text.
    #[default]
    Off,
    /// Presses and releases (1000).
    Click,
    /// And movement while a button is held (1002).
    Drag,
    /// And all movement (1003).
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press(MouseButton),
    Release(MouseButton),
    /// Movement with a button held.
    Drag(MouseButton),
    /// Movement with no button held.
    Move,
}

/// A mouse event over a cell, with the cell's line and column from the top left of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub action: MouseAction,
    pub line: usize,
    pub column: usize,
    pub mods: Mods,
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

    // The kitty keyboard protocol, when asked for: Escape, and Enter, Tab, Backspace and Control
    // combinations that xterm sends alike, as `CSI key ; modifier u`. Unmodified Enter, Tab and
    // Backspace stay as xterm's, as the protocol says.
    if modes.disambiguate {
        let code = match key {
            Key::Escape => Some(27),
            Key::Enter if modified => Some(13),
            Key::Tab if modified => Some(9),
            Key::Backspace if modified => Some(127),
            Key::Char(c) if mods.ctrl => Some(u32::from(c)),
            _ => None,
        };
        if let Some(code) = code {
            return match modified {
                true => bytes(&format!("\x1b[{code};{modifier}u")),
                false => bytes(&format!("\x1b[{code}u")),
            };
        }
    }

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

/// The kitty keyboard protocol's flags Atelier honours: disambiguate (1). Not release events (2),
/// alternate keys (4), every key as an escape (8) or associated text (16).
pub const KITTY_FLAGS: u16 = 1;

/// A reply the emulator writes back to a program, told only what Atelier honours: asked which
/// keyboard flags are on (`CSI ? u`), the emulator answers with those pushed, so `CSI ? 7 u` says
/// `CSI ? 1 u`. Any other reply as it is.
pub fn honest_reply(text: String) -> String {
    let flags = text.strip_prefix("\x1b[?").and_then(|rest| rest.strip_suffix('u'));
    match flags.and_then(|flags| flags.parse::<u16>().ok()) {
        Some(flags) => format!("\x1b[?{}u", flags & KITTY_FLAGS),
        None => text,
    }
}

/// macOS's line-editing keys, as Terminal.app, iTerm, cmux and VS Code send them, which shells and
/// programs like Claude Code and pi read: ⌥← / ⌥→ a word back and forward (`ESC b` / `ESC f`),
/// ⌘← / ⌘→ the line's start and end (`⌃A` / `⌃E`), ⌘⌫ deletes to the line's start (`⌃U`). (⌥⌫,
/// a word back, is `encode`'s meta Backspace.) Only with that one modifier held.
pub fn line_editing(key: Key, option: bool, command: bool) -> Option<&'static [u8]> {
    match (key, option, command) {
        (Key::Left, true, false) => Some(b"\x1bb"),
        (Key::Right, true, false) => Some(b"\x1bf"),
        (Key::Left, false, true) => Some(b"\x01"),
        (Key::Right, false, true) => Some(b"\x05"),
        (Key::Backspace, false, true) => Some(b"\x15"),
        _ => None,
    }
}

/// The bytes a paste sends.
pub fn paste(text: &str, modes: Modes) -> Vec<u8> {
    if modes.bracketed_paste {
        // No escape byte from the clipboard reaches the program: a pasted `ESC [201~` would end the
        // paste early and let the rest run as typed commands.
        return [b"\x1b[200~".as_slice(), text.replace('\x1b', "").as_bytes(), b"\x1b[201~"].concat();
    }
    text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
}

/// The bytes reporting a mouse event, or `None` when the program did not ask for it (the mouse then
/// selects text) or the cell is too far right for the encoding in use.
pub fn mouse(event: MouseEvent, modes: Modes) -> Option<Vec<u8>> {
    let wanted = match (event.action, modes.mouse) {
        (_, MouseMode::Off) => false,
        // A wheel has no release to report.
        (MouseAction::Release(MouseButton::WheelUp | MouseButton::WheelDown), _) => false,
        (MouseAction::Press(_) | MouseAction::Release(_), _) => true,
        (MouseAction::Drag(_), MouseMode::Drag | MouseMode::Motion) => true,
        (MouseAction::Move, MouseMode::Motion) => true,
        _ => false,
    };
    if !wanted {
        return None;
    }

    let button = |button| match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    let base = match event.action {
        MouseAction::Press(b) => button(b),
        // The old form cannot say which button was released.
        MouseAction::Release(b) if modes.sgr_mouse => button(b),
        MouseAction::Release(_) => 3,
        MouseAction::Drag(b) => 32 + button(b),
        MouseAction::Move => 32 + 3,
    };
    let mods = event.mods;
    let code = base + 4 * u32::from(mods.shift) + 8 * u32::from(mods.alt) + 16 * u32::from(mods.ctrl);

    if modes.sgr_mouse {
        let end = if matches!(event.action, MouseAction::Release(_)) { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", event.column + 1, event.line + 1).into_bytes());
    }
    let coordinate = |n: usize| -> Option<Vec<u8>> {
        let value = 32 + n + 1;
        match modes.utf8_mouse {
            true => char::from_u32(u32::try_from(value).ok()?).map(|c| c.to_string().into_bytes()),
            false => u8::try_from(value).ok().map(|byte| vec![byte]),
        }
    };
    let mut bytes = b"\x1b[M".to_vec();
    bytes.push(u8::try_from(32 + code).ok()?);
    bytes.extend(coordinate(event.column)?);
    bytes.extend(coordinate(event.line)?);
    Some(bytes)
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
    const NORMAL: Modes = Modes {
        app_cursor: false,
        bracketed_paste: false,
        mouse: MouseMode::Off,
        sgr_mouse: false,
        utf8_mouse: false,
        alt_screen: false,
        alternate_scroll: false,
        disambiguate: false,
    };
    const APP: Modes = Modes { app_cursor: true, ..NORMAL };
    const KITTY: Modes = Modes { disambiguate: true, ..NORMAL };

    #[test]
    fn a_program_that_asks_for_kitty_keys_tells_modified_enter_tab_backspace_and_escape_apart() {
        assert_eq!(sends(Key::Enter, SHIFT, KITTY).as_deref(), Some("\x1b[13;2u"), "pi's new line");
        assert_eq!(sends(Key::Enter, ALT, KITTY).as_deref(), Some("\x1b[13;3u"));
        assert_eq!(sends(Key::Enter, CTRL, KITTY).as_deref(), Some("\x1b[13;5u"));
        assert_eq!(sends(Key::Tab, SHIFT, KITTY).as_deref(), Some("\x1b[9;2u"));
        assert_eq!(sends(Key::Backspace, CTRL, KITTY).as_deref(), Some("\x1b[127;5u"));
        assert_eq!(sends(Key::Backspace, ALT, KITTY).as_deref(), Some("\x1b[127;3u"));
        assert_eq!(sends(Key::Escape, NONE, KITTY).as_deref(), Some("\x1b[27u"));
        assert_eq!(sends(Key::Escape, SHIFT, KITTY).as_deref(), Some("\x1b[27;2u"));
        // Unmodified, as ever: a shell left in the mode by a program that crashed still runs `reset`.
        assert_eq!(sends(Key::Enter, NONE, KITTY).as_deref(), Some("\r"));
        assert_eq!(sends(Key::Tab, NONE, KITTY).as_deref(), Some("\t"));
        assert_eq!(sends(Key::Backspace, NONE, KITTY).as_deref(), Some("\x7f"));
        assert_eq!(sends(Key::Enter, SHIFT, NORMAL).as_deref(), Some("\r"), "not asked: as xterm");
    }

    #[test]
    fn the_keyboard_flags_said_are_only_those_honoured() {
        assert_eq!(honest_reply("\x1b[?7u".into()), "\x1b[?1u");
        assert_eq!(honest_reply("\x1b[?31u".into()), "\x1b[?1u");
        assert_eq!(honest_reply("\x1b[?6u".into()), "\x1b[?0u");
        assert_eq!(honest_reply("\x1b[?0u".into()), "\x1b[?0u");
        assert_eq!(honest_reply("\x1b[?1;2c".into()), "\x1b[?1;2c", "not about keys: as it is");
        assert_eq!(honest_reply("\x1b[?u".into()), "\x1b[?u");
    }

    #[test]
    fn a_program_that_asks_for_kitty_keys_has_control_combinations_by_their_key() {
        assert_eq!(sends(Key::Char('c'), CTRL, KITTY).as_deref(), Some("\x1b[99;5u"));
        assert_eq!(sends(Key::Char('a'), CTRL_SHIFT, KITTY).as_deref(), Some("\x1b[97;6u"));
        assert_eq!(sends(Key::Char(' '), CTRL, KITTY).as_deref(), Some("\x1b[32;5u"));
        let ctrl_alt = Mods { alt: true, ..CTRL };
        assert_eq!(sends(Key::Char('x'), ctrl_alt, KITTY).as_deref(), Some("\x1b[120;7u"));
        // Text, arrows and function keys are as they were.
        assert_eq!(sends(Key::Char('a'), SHIFT, KITTY), None);
        assert_eq!(sends(Key::Up, CTRL, KITTY).as_deref(), Some("\x1b[1;5A"));
        assert_eq!(sends(Key::F(5), NONE, KITTY).as_deref(), Some("\x1b[15~"));
    }

    fn sends(key: Key, mods: Mods, modes: Modes) -> Option<String> {
        encode(key, mods, modes).map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn the_caret_keys_are_macos_s() {
        assert_eq!(line_editing(Key::Left, true, false), Some(&b"\x1bb"[..]), "a word back");
        assert_eq!(line_editing(Key::Right, true, false), Some(&b"\x1bf"[..]), "a word forward");
        assert_eq!(line_editing(Key::Left, false, true), Some(&b"\x01"[..]), "the line's start");
        assert_eq!(line_editing(Key::Right, false, true), Some(&b"\x05"[..]), "the line's end");
        assert_eq!(line_editing(Key::Backspace, false, true), Some(&b"\x15"[..]), "delete to the line's start");
        assert_eq!(line_editing(Key::Left, true, true), None, "both held: the app's (focus a pane)");
        assert_eq!(line_editing(Key::Up, true, false), None);
        assert_eq!(line_editing(Key::Left, false, false), None);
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

    fn pasted(text: &str, modes: Modes) -> String {
        String::from_utf8(paste(text, modes)).unwrap()
    }

    #[test]
    fn a_plain_paste_sends_line_endings_as_return() {
        assert_eq!(pasted("a\nb\r\nc", NORMAL), "a\rb\rc");
    }

    #[test]
    fn a_bracketed_paste_is_wrapped_and_cannot_break_out() {
        let bracketed = Modes { bracketed_paste: true, ..NORMAL };
        assert_eq!(pasted("ls\n", bracketed), "\x1b[200~ls\n\x1b[201~");
        // A pasted end marker would let the rest run as typed commands: no escape survives.
        assert_eq!(pasted("x\x1b[201~rm -rf ~\n", bracketed), "\x1b[200~x[201~rm -rf ~\n\x1b[201~");
    }

    fn report(action: MouseAction, line: usize, column: usize, mods: Mods, modes: Modes) -> Option<String> {
        mouse(MouseEvent { action, line, column, mods }, modes)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    const LEFT: MouseButton = MouseButton::Left;

    #[test]
    fn without_mouse_mode_nothing_is_reported() {
        assert_eq!(report(MouseAction::Press(LEFT), 0, 0, NONE, NORMAL), None);
    }

    #[test]
    fn sgr_reports_presses_releases_and_wheel() {
        let sgr = Modes { mouse: MouseMode::Click, sgr_mouse: true, ..NORMAL };
        assert_eq!(report(MouseAction::Press(LEFT), 4, 9, NONE, sgr).as_deref(), Some("\x1b[<0;10;5M"));
        assert_eq!(report(MouseAction::Release(LEFT), 4, 9, NONE, sgr).as_deref(), Some("\x1b[<0;10;5m"));
        assert_eq!(report(MouseAction::Press(MouseButton::Right), 0, 0, NONE, sgr).as_deref(), Some("\x1b[<2;1;1M"));
        assert_eq!(report(MouseAction::Press(MouseButton::WheelUp), 0, 0, NONE, sgr).as_deref(), Some("\x1b[<64;1;1M"));
        assert_eq!(
            report(MouseAction::Press(MouseButton::WheelDown), 0, 0, NONE, sgr).as_deref(),
            Some("\x1b[<65;1;1M")
        );
        assert_eq!(report(MouseAction::Press(LEFT), 0, 0, CTRL_SHIFT, sgr).as_deref(), Some("\x1b[<20;1;1M"));
    }

    #[test]
    fn movement_is_reported_only_in_the_modes_that_ask_for_it() {
        let modes = |mouse| Modes { mouse, sgr_mouse: true, ..NORMAL };
        assert_eq!(report(MouseAction::Drag(LEFT), 1, 1, NONE, modes(MouseMode::Click)), None);
        assert_eq!(
            report(MouseAction::Drag(LEFT), 1, 1, NONE, modes(MouseMode::Drag)).as_deref(),
            Some("\x1b[<32;2;2M")
        );
        assert_eq!(report(MouseAction::Move, 1, 1, NONE, modes(MouseMode::Drag)), None);
        assert_eq!(report(MouseAction::Move, 1, 1, NONE, modes(MouseMode::Motion)).as_deref(), Some("\x1b[<35;2;2M"));
    }

    #[test]
    fn the_old_byte_form_and_its_limits() {
        let old = Modes { mouse: MouseMode::Click, ..NORMAL };
        assert_eq!(report(MouseAction::Press(LEFT), 0, 0, NONE, old).as_deref(), Some("\x1b[M !!"));
        assert_eq!(report(MouseAction::Release(LEFT), 0, 0, NONE, old).as_deref(), Some("\x1b[M#!!"));
        // Past column 223 the old form cannot say where; UTF-8 coordinates can.
        assert_eq!(report(MouseAction::Press(LEFT), 0, 300, NONE, old), None);
        let utf8 = Modes { utf8_mouse: true, ..old };
        assert_eq!(report(MouseAction::Press(LEFT), 0, 300, NONE, utf8).as_deref(), Some("\x1b[M \u{14d}!"));
    }
}
