// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A key of the desktop's as it is written.

use std::fmt;

use crate::shortcut::{self, Named, Shortcut};

/// A key that no app's shortcut can be, and a key of the desktop's can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// `Print`.
    Print,
    /// `NumLock`.
    NumLock,
    /// `VolumeUp`.
    VolumeUp,
    /// `VolumeDown`.
    VolumeDown,
    /// `Mute`.
    Mute,
    /// `PlayPause`.
    PlayPause,
    /// `NextTrack`.
    NextTrack,
    /// `PreviousTrack`.
    PreviousTrack,
    /// `BrightnessUp`.
    BrightnessUp,
    /// `BrightnessDown`.
    BrightnessDown,
    /// `BrightnessCycle`, of a keyboard with one brightness key.
    BrightnessCycle,
    /// `BrightnessZero`, the least there is.
    BrightnessZero,
    /// `Touchpad`, a laptop's key that turns its touchpad off.
    Touchpad,
    /// `Sleep`.
    Sleep,
}

impl Special {
    /// Every one of them.
    pub const ALL: [Special; 14] = [
        Special::Print,
        Special::NumLock,
        Special::VolumeUp,
        Special::VolumeDown,
        Special::Mute,
        Special::PlayPause,
        Special::NextTrack,
        Special::PreviousTrack,
        Special::BrightnessUp,
        Special::BrightnessDown,
        Special::BrightnessCycle,
        Special::BrightnessZero,
        Special::Touchpad,
        Special::Sleep,
    ];

    /// Whether the key is for one thing whatever is held with it, as the
    /// keys for the volume are.
    #[must_use]
    pub fn is_media(self) -> bool {
        !matches!(self, Special::Print | Special::NumLock)
    }

    /// The key named `name`, in either case.
    fn named(name: &str) -> Option<Special> {
        Special::ALL.into_iter().find(|special| special.to_string().eq_ignore_ascii_case(name))
    }
}

impl fmt::Display for Special {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// The key that is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// None: Super is pressed and let go alone.
    Alone,
    /// The key of this digit's place in the row over the letters.
    Digit(u8),
    /// The key above Tab, by its place too: it is written as what it types
    /// on the `us` layout.
    AboveTab,
    /// The key that types the character, in lower case where it has one.
    Character(char),
    /// A named key.
    Named(Named),
    /// One that only the desktop has.
    Special(Special),
}

/// A key with what is held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// Whether Super is held.
    pub logo: bool,
    /// Whether Ctrl is.
    pub ctrl: bool,
    /// Whether Alt is.
    pub alt: bool,
    /// Whether Shift is; none for a character with no case, which the
    /// layout types with Shift or without.
    pub shift: Option<bool>,
    /// The key.
    pub key: Key,
}

impl Keys {
    /// The keys `written` writes; none if it writes none, or more than one
    /// press.
    #[must_use]
    pub fn read(written: &str) -> Option<Keys> {
        let written: String = written.chars().filter(|letter| *letter != ' ').collect();
        if ["super", "meta"].iter().any(|name| written.eq_ignore_ascii_case(name)) {
            let (ctrl, alt, shift) = (false, false, Some(false));
            return Some(Keys { logo: true, ctrl, alt, shift, key: Key::Alone });
        }
        let at = written.rfind('+').map_or(0, |at| at + 1);
        let (held, name) = written.split_at(at);
        let digit = || {
            let digit = name.parse::<u8>().ok().filter(|_| name.len() == 1);
            digit.map(Key::Digit)
        };
        let above_tab = || (name == "`").then_some(Key::AboveTab);
        let own = Special::named(name).map(Key::Special).or_else(digit).or_else(above_tab);
        let shortcut = match own {
            // The reader of an app's shortcuts reads what is held, with a
            // key it knows and takes Shift with.
            Some(_) => Shortcut::parse(&format!("{held}F1")),
            None => Shortcut::parse(&written),
        }
        .ok()?;
        let key = own.unwrap_or(match shortcut.key {
            shortcut::Key::Named(named) => Key::Named(named),
            shortcut::Key::Character(character) => Key::Character(character),
        });
        let shift = shortcut.key.takes_shift().then_some(shortcut.modifiers.shift);
        let held = shortcut.modifiers;
        Some(Keys { logo: held.logo, ctrl: held.control, alt: held.alt, shift, key })
    }

    /// Whether a press could be either of the two.
    #[must_use]
    pub fn clashes(self, other: Keys) -> bool {
        let shift = self.shift.zip(other.shift).is_none_or(|(one, other)| one == other);
        let held = |keys: Keys| (keys.logo, keys.ctrl, keys.alt);
        shift && self.key == other.key && held(self) == held(other)
    }

    /// Whether nothing is typed with the keys: Ctrl, Alt or Super is held,
    /// or the key is a function key or one that types nothing anywhere.
    #[must_use]
    pub fn types_nothing(self) -> bool {
        let held = self.logo || self.ctrl || self.alt;
        let function = matches!(self.key, Key::Named(Named::F(_)));
        held || function || matches!(self.key, Key::Special(special) if special != Special::NumLock)
    }
}

impl fmt::Display for Keys {
    /// As the desktop writes them: `Super+Ctrl+D`, `Ctrl+Alt+Shift+R`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.key == Key::Alone {
            return f.write_str("Super");
        }
        let held = [(self.logo, "Super+"), (self.ctrl, "Ctrl+"), (self.alt, "Alt+")];
        for (_, name) in held.into_iter().filter(|(on, _)| *on) {
            f.write_str(name)?;
        }
        if self.shift == Some(true) {
            f.write_str("Shift+")?;
        }
        match self.key {
            Key::Alone => Ok(()),
            Key::Digit(digit) => write!(f, "{digit}"),
            Key::AboveTab => f.write_str("`"),
            Key::Character(character) => write!(f, "{}", character.to_uppercase()),
            Key::Named(Named::F(number)) => write!(f, "F{number}"),
            Key::Named(named) => write!(f, "{named:?}"),
            Key::Special(special) => write!(f, "{special}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(written: &str) -> Keys {
        Keys::read(written).unwrap_or_else(|| panic!("{written}"))
    }

    #[test]
    fn what_is_written_reads_as_it_was_written() {
        for written in [
            "Super",
            "Super+E",
            "Super+Ctrl+D",
            "Super+Ctrl+Shift+Left",
            "Ctrl+Alt+Shift+R",
            "Super++",
            "Ctrl+Alt+-",
            "Super+Shift+1",
            "Alt+Shift+NumLock",
            "Alt+`",
            "Alt+Shift+`",
            "Print",
            "Super+Print",
            "Shift+F5",
            "VolumeUp",
            "Super+Escape",
        ] {
            assert_eq!(read(written).to_string(), written);
        }
        assert_eq!(read(" shift + meta+ ctrl +pageup"), read("Super+Ctrl+Shift+PageUp"));
        assert_eq!(read("SUPER+print"), read("Super+Print"));
        for special in Special::ALL {
            assert_eq!(read(&special.to_string()).key, Key::Special(special));
        }
    }

    #[test]
    fn what_is_no_key_or_more_than_one_press_does_not_read() {
        for written in ["", "Ctrl+", "Super+Super", "Hyper+A", "Ctrl+Foo", "Ctrl+Ctrl+1"] {
            assert_eq!(Keys::read(written), None, "{written}");
        }
        assert_eq!(Keys::read("Ctrl+K Ctrl+C"), None);
    }

    #[test]
    fn a_key_known_by_its_place_is_another_with_shift_and_a_sign_is_the_same() {
        assert!(!read("Super+1").clashes(read("Super+Shift+1")));
        assert!(!read("Alt+`").clashes(read("Alt+Shift+`")));
        assert!(read("Super++").clashes(read("Super+Shift++")));
        assert!(!read("Super+N").clashes(read("Super+Shift+N")));
        assert!(!read("Super+N").clashes(read("Super+Ctrl+N")));
    }

    #[test]
    fn a_key_without_ctrl_alt_or_super_types_unless_it_is_print_a_function_or_a_media_key() {
        for written in ["Super", "Ctrl+A", "Print", "F9", "Shift+F9", "Mute", "Alt+NumLock"] {
            assert!(read(written).types_nothing(), "{written}");
        }
        for written in ["A", "Shift+A", "1", "`", "Enter", "Shift+Up", "NumLock"] {
            assert!(!read(written).types_nothing(), "{written}");
        }
    }
}
