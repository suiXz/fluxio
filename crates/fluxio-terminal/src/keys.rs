use alacritty_terminal::term::TermMode;

/// Keys held with another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

impl Modifiers {
    /// How xterm counts them.
    fn code(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.control)
    }
}

/// A pressed key: its name, like `a`, `enter` or `pageup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key<'a> {
    pub name: &'a str,
    pub held: Modifiers,
}

impl Key<'_> {
    /// What the shell receives, or none when the key only types its text.
    pub(crate) fn bytes(self, mode: TermMode) -> Option<Vec<u8>> {
        let held = self.held;
        let after_escape = |bytes: &[u8]| match held.alt {
            true => [b"\x1b", bytes].concat(),
            false => bytes.to_vec(),
        };
        let plain = match self.name {
            "enter" => Some(after_escape(b"\r")),
            "escape" => Some(after_escape(b"\x1b")),
            "backspace" if held.control => Some(after_escape(b"\x08")),
            "backspace" => Some(after_escape(b"\x7f")),
            "tab" if held.shift => Some(b"\x1b[Z".to_vec()),
            "tab" => Some(after_escape(b"\t")),
            "space" if held.control => Some(after_escape(b"\0")),
            _ => None,
        };
        plain
            .or_else(|| self.moving(mode))
            .or_else(|| self.letter().map(|letter| after_escape(&letter)))
    }

    /// Arrows and the like.
    fn moving(self, mode: TermMode) -> Option<Vec<u8>> {
        let code = self.held.code();
        let letter = match self.name {
            "up" => 'A',
            "down" => 'B',
            "right" => 'C',
            "left" => 'D',
            "home" => 'H',
            "end" => 'F',
            "f1" => 'P',
            "f2" => 'Q',
            "f3" => 'R',
            "f4" => 'S',
            _ => return self.numbered(),
        };
        let function = self.name.starts_with('f');
        let text = match code {
            1 if function || mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{letter}"),
            1 => format!("\x1b[{letter}"),
            _ => format!("\x1b[1;{code}{letter}"),
        };
        Some(text.into_bytes())
    }

    fn numbered(self) -> Option<Vec<u8>> {
        let number = match self.name {
            "insert" => 2,
            "delete" => 3,
            "pageup" => 5,
            "pagedown" => 6,
            "f5" => 15,
            "f6" => 17,
            "f7" => 18,
            "f8" => 19,
            "f9" => 20,
            "f10" => 21,
            "f11" => 23,
            "f12" => 24,
            _ => return None,
        };
        let text = match self.held.code() {
            1 => format!("\x1b[{number}~"),
            code => format!("\x1b[{number};{code}~"),
        };
        Some(text.into_bytes())
    }

    /// A letter held with Ctrl or Alt.
    fn letter(self) -> Option<Vec<u8>> {
        let mut letters = self.name.chars();
        let letter = letters.next().filter(|_| letters.next().is_none())?;
        if self.held.control {
            let code = match letter.to_ascii_lowercase() {
                letter @ 'a'..='z' => letter as u8 - b'a' + 1,
                '@' => 0,
                '[' => 0x1b,
                '\\' => 0x1c,
                ']' => 0x1d,
                '^' => 0x1e,
                '_' | '/' => 0x1f,
                _ => return None,
            };
            return Some(vec![code]);
        }
        let letter = match self.held.shift {
            true => letter.to_uppercase().collect(),
            false => letter.to_string(),
        };
        self.held.alt.then(|| letter.into_bytes())
    }
}

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// What the mouse does, for the programs that ask for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mouse {
    Press(Button),
    Release(Button),
    /// Moved with this button held.
    Drag(Button),
}

impl Mouse {
    /// What the program receives, or none when it did not ask for it.
    pub(crate) fn bytes(self, column: usize, row: usize, mode: TermMode) -> Option<Vec<u8>> {
        let (Self::Press(button) | Self::Release(button) | Self::Drag(button)) = self;
        let dragged = matches!(self, Self::Drag(_));
        let wanted = match dragged {
            true => TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
            false => TermMode::MOUSE_MODE,
        };
        if !mode.intersects(wanted) {
            return None;
        }
        let number: u8 = match button {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            Button::WheelUp => 64,
            Button::WheelDown => 65,
        };
        let number = number + if dragged { 32 } else { 0 };
        let released = matches!(self, Self::Release(_));
        if mode.contains(TermMode::SGR_MOUSE) {
            let end = if released { 'm' } else { 'M' };
            let text = format!("\x1b[<{number};{};{}{end}", column + 1, row + 1);
            return Some(text.into_bytes());
        }
        // The old way counts from 32, in one byte.
        let place = |at: usize| u8::try_from(at + 33).ok();
        let number = if released { 3 } else { number };
        let end = [32 + number, place(column)?, place(row)?];
        Some([b"\x1b[M".as_slice(), &end].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys as they are written: `ctrl-alt-a`.
    fn sent(keys: &str, mode: TermMode) -> Option<String> {
        let mut parts = keys.split('-').rev();
        let name = parts.next().unwrap();
        let mut held = Modifiers::default();
        for part in parts {
            match part {
                "ctrl" => held.control = true,
                "alt" => held.alt = true,
                "shift" => held.shift = true,
                other => panic!("{other}"),
            }
        }
        let bytes = Key { name, held }.bytes(mode)?;
        Some(String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn keys_are_sent_as_xterm_does() {
        let keys = [
            ("enter", "\r"),
            ("alt-enter", "\x1b\r"),
            ("backspace", "\x7f"),
            ("tab", "\t"),
            ("shift-tab", "\x1b[Z"),
            ("up", "\x1b[A"),
            ("ctrl-right", "\x1b[1;5C"),
            ("shift-alt-left", "\x1b[1;4D"),
            ("home", "\x1b[H"),
            ("f1", "\x1bOP"),
            ("f5", "\x1b[15~"),
            ("shift-f5", "\x1b[15;2~"),
            ("delete", "\x1b[3~"),
            ("pageup", "\x1b[5~"),
            ("ctrl-c", "\x03"),
            ("ctrl-r", "\x12"),
            ("ctrl-space", "\0"),
            ("ctrl-[", "\x1b"),
            ("alt-b", "\x1bb"),
            ("shift-alt-b", "\x1bB"),
            ("ctrl-alt-b", "\x1b\x02"),
        ];
        for (key, bytes) in keys {
            assert_eq!(sent(key, TermMode::NONE).as_deref(), Some(bytes), "{key}");
        }
        for key in ["a", "shift-a", "é", "space", "ctrl-1", "ctrl-="] {
            assert_eq!(sent(key, TermMode::NONE), None, "{key}");
        }
    }

    #[test]
    fn arrows_change_when_a_program_asks() {
        assert_eq!(sent("up", TermMode::APP_CURSOR).unwrap(), "\x1bOA");
        assert_eq!(sent("ctrl-up", TermMode::APP_CURSOR).unwrap(), "\x1b[1;5A");
    }

    #[test]
    fn the_mouse_is_told_the_new_way_and_the_old_one() {
        let press = Mouse::Press(Button::Left);
        let mode = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(press.bytes(2, 3, TermMode::NONE), None);
        assert_eq!(press.bytes(2, 3, mode).unwrap(), b"\x1b[M #$");
        let new = mode | TermMode::SGR_MOUSE;
        assert_eq!(press.bytes(2, 3, new).unwrap(), b"\x1b[<0;3;4M");
        let release = Mouse::Release(Button::Left);
        assert_eq!(release.bytes(2, 3, new).unwrap(), b"\x1b[<0;3;4m");
        // Moves are only for those that ask.
        assert_eq!(Mouse::Drag(Button::Left).bytes(2, 3, new), None);
        let moves = new | TermMode::MOUSE_DRAG;
        let drag = Mouse::Drag(Button::Left).bytes(2, 3, moves);
        assert_eq!(drag.unwrap(), b"\x1b[<32;3;4M");
    }
}
