// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that a person pressed, as the desktop writes them.
//!
//! The window server finds the key of what is written (windowd(1)), so this
//! is its way back: a digit of the row over the letters and the key above Tab
//! are the keys of their places, whatever the layout types there, a letter
//! the key that types it,
//! and one of a layout that types no Latin letters the letter of its place
//! on the *us* layout. A key of the number pad is none, but for Plus and
//! Minus, as the window server takes no other for what it types.

use desktop_keys::{Keys, Special};
use dukui::widget::{Key, KeyCode, KeyEvent, Modifiers, Named};
use input::abi::{
    KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP, KEY_SLEEP,
    KEY_TOUCHPAD_TOGGLE,
};

/// What a press says while something waits for its keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Pressed {
    /// Escape: it keeps the keys it has.
    Keep,
    /// Backspace: it is to have none.
    Without,
    /// These.
    Keys(Keys),
    /// A key that no shortcut is written with.
    NoKey,
}

/// The first character of the scripts after Latin, whose layouts have no
/// Latin letter to write a key by.
const AFTER_LATIN: char = '\u{370}';

/// What the key of `event` says.
pub(super) fn pressed(event: &KeyEvent) -> Pressed {
    read(event.key(), event.code(), event.latin(), event.modifiers())
}

fn read(key: &Key, code: KeyCode, latin: Option<char>, held: Modifiers) -> Pressed {
    if !(held.shift || held.control || held.alt || held.logo) {
        match key {
            Key::Named(Named::Escape) => return Pressed::Keep,
            Key::Named(Named::Backspace) => return Pressed::Without,
            _ => {}
        }
    }
    let Some(name) = name(key, code, latin).filter(|_| !held.alt_graph) else {
        return Pressed::NoKey;
    };
    let mut written = String::new();
    for (is, its) in
        [(held.logo, "Super+"), (held.control, "Ctrl+"), (held.alt, "Alt+"), (held.shift, "Shift+")]
    {
        written.push_str(if is { its } else { "" });
    }
    written.push_str(&name);
    // A sign is read without Shift, as the layout types it either way. A
    // letter whose capital is another's, as that of the Turkish dotless i,
    // would be written as that one.
    let is_read_back = |keys: &Keys| Keys::read(&keys.to_string()) == Some(*keys);
    Keys::read(&written).filter(is_read_back).map_or(Pressed::NoKey, Pressed::Keys)
}

/// The key as a shortcut names it.
fn name(key: &Key, code: KeyCode, latin: Option<char>) -> Option<String> {
    if let Some(special) = special(code) {
        return Some(special.to_string());
    }
    let digits = [
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    if let Some(digit) = digits.iter().position(|digit| *digit == code) {
        return Some(digit.to_string());
    }
    if code == KeyCode::Backquote {
        return Some("`".to_owned());
    }
    if is_of_the_pad(code) {
        return None;
    }
    match key {
        Key::Named(Named::F(number)) => Some(format!("F{number}")),
        Key::Named(named) => Some(format!("{named:?}")),
        Key::Character(typed) => {
            let typed = typed.chars().next()?;
            let written = if typed < AFTER_LATIN { typed } else { latin.unwrap_or(typed) };
            // A digit that is typed elsewhere, as with Shift on some
            // layouts, is not the key of its place, nor is a grave accent.
            (!written.is_ascii_digit() && written != '`').then(|| written.to_string())
        }
        Key::Other(_) => None,
    }
}

/// Whether the key is one of the number pad's, but for Plus and Minus.
fn is_of_the_pad(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Numpad0
            | KeyCode::Numpad1
            | KeyCode::Numpad2
            | KeyCode::Numpad3
            | KeyCode::Numpad4
            | KeyCode::Numpad5
            | KeyCode::Numpad6
            | KeyCode::Numpad7
            | KeyCode::Numpad8
            | KeyCode::Numpad9
            | KeyCode::NumpadDecimal
            | KeyCode::NumpadComma
            | KeyCode::NumpadDivide
            | KeyCode::NumpadEnter
            | KeyCode::NumpadEqual
            | KeyCode::NumpadMultiply
    )
}

/// The key of the hardware's that `code` is, if it is one that a shortcut
/// has a name for.
fn special(code: KeyCode) -> Option<Special> {
    Some(match code {
        KeyCode::PrintScreen => Special::Print,
        KeyCode::NumLock => Special::NumLock,
        KeyCode::AudioVolumeUp => Special::VolumeUp,
        KeyCode::AudioVolumeDown => Special::VolumeDown,
        KeyCode::AudioVolumeMute => Special::Mute,
        KeyCode::MediaPlayPause => Special::PlayPause,
        KeyCode::MediaTrackNext => Special::NextTrack,
        KeyCode::MediaTrackPrevious => Special::PreviousTrack,
        // Most laptops' key for the touchpad sends F21.
        KeyCode::F21 => Special::Touchpad,
        KeyCode::Unidentified(code) => match u16::try_from(code).ok()? {
            KEY_BRIGHTNESSUP => Special::BrightnessUp,
            KEY_BRIGHTNESSDOWN => Special::BrightnessDown,
            KEY_BRIGHTNESS_CYCLE => Special::BrightnessCycle,
            KEY_BRIGHTNESS_ZERO => Special::BrightnessZero,
            KEY_TOUCHPAD_TOGGLE => Special::Touchpad,
            KEY_SLEEP => Special::Sleep,
            _ => return None,
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(names: &str) -> Modifiers {
        let is = |name| names.split('+').any(|held| held == name);
        Modifiers {
            shift: is("Shift"),
            control: is("Ctrl"),
            alt: is("Alt"),
            logo: is("Super"),
            alt_graph: is("AltGr"),
            ..Modifiers::default()
        }
    }

    fn typed(with: &str, character: &str, code: KeyCode, latin: Option<char>) -> String {
        match read(&Key::Character(character.to_owned()), code, latin, held(with)) {
            Pressed::Keys(keys) => keys.to_string(),
            other => format!("{other:?}"),
        }
    }

    fn named(with: &str, named: Named, code: KeyCode) -> String {
        match read(&Key::Named(named), code, None, held(with)) {
            Pressed::Keys(keys) => keys.to_string(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_letter_is_written_with_what_is_held_and_a_sign_without_shift() {
        assert_eq!(typed("Super", "e", KeyCode::KeyE, Some('e')), "Super+E");
        let all = typed("Ctrl+Alt+Shift+Super", "E", KeyCode::KeyE, Some('e'));
        assert_eq!(all, "Super+Ctrl+Alt+Shift+E");
        assert_eq!(typed("Super+Shift", "+", KeyCode::Equal, None), "Super++");
        assert_eq!(typed("Super", "+", KeyCode::NumpadAdd, None), "Super++");
        // What it types alone is for the table to refuse.
        assert_eq!(typed("", "e", KeyCode::KeyE, Some('e')), "E");
    }

    #[test]
    fn a_digit_is_the_key_of_its_place_whatever_the_layout_types_there() {
        assert_eq!(typed("Super", "1", KeyCode::Digit1, Some('1')), "Super+1");
        assert_eq!(typed("Super+Shift", "!", KeyCode::Digit1, Some('1')), "Super+Shift+1");
        assert_eq!(typed("Super", "é", KeyCode::Digit2, Some('2')), "Super+2");
        assert_eq!(typed("Super", "1", KeyCode::Numpad1, None), "NoKey");
        assert_eq!(named("Super", Named::End, KeyCode::Numpad1), "NoKey");
    }

    #[test]
    fn the_key_above_tab_is_known_by_its_place_too() {
        assert_eq!(typed("Alt", "`", KeyCode::Backquote, None), "Alt+`");
        assert_eq!(typed("Alt+Shift", "~", KeyCode::Backquote, None), "Alt+Shift+`");
        assert_eq!(typed("Alt", "ё", KeyCode::Backquote, None), "Alt+`");
        assert_eq!(typed("Alt", "`", KeyCode::Digit7, None), "Alt+7");
        assert_eq!(typed("Alt", "`", KeyCode::Backslash, None), "NoKey");
    }

    #[test]
    fn a_letter_of_another_script_is_the_latin_one_of_its_place_and_an_accented_one_itself() {
        assert_eq!(typed("Ctrl", "ф", KeyCode::KeyA, Some('a')), "Ctrl+A");
        assert_eq!(typed("Super", "α", KeyCode::KeyA, Some('a')), "Super+A");
        assert_eq!(typed("Super", "ö", KeyCode::Semicolon, None), "Super+Ö");
        // On a Turkish keyboard another key types i.
        assert_eq!(typed("Super", "ı", KeyCode::KeyI, Some('i')), "NoKey");
    }

    #[test]
    fn a_named_key_and_one_of_the_hardware_s_have_their_names() {
        assert_eq!(named("Super+Shift", Named::PageUp, KeyCode::PageUp), "Super+Shift+PageUp");
        assert_eq!(named("", Named::F(9), KeyCode::F9), "F9");
        assert_eq!(named("Ctrl", Named::Escape, KeyCode::Escape), "Ctrl+Escape");
        assert_eq!(named("Super", Named::ContextMenu, KeyCode::ContextMenu), "NoKey");
        let hardware = |with, code| match read(&Key::Other(0), code, None, held(with)) {
            Pressed::Keys(keys) => keys.to_string(),
            other => format!("{other:?}"),
        };
        assert_eq!(hardware("Super", KeyCode::PrintScreen), "Super+Print");
        assert_eq!(hardware("Alt+Shift", KeyCode::NumLock), "Alt+Shift+NumLock");
        assert_eq!(hardware("", KeyCode::AudioVolumeUp), "VolumeUp");
        assert_eq!(hardware("", KeyCode::Unidentified(KEY_SLEEP.into())), "Sleep");
        assert_eq!(hardware("", KeyCode::Pause), "NoKey");
    }

    #[test]
    fn escape_alone_keeps_and_backspace_alone_leaves_none() {
        assert_eq!(named("", Named::Escape, KeyCode::Escape), "Keep");
        assert_eq!(named("", Named::Backspace, KeyCode::Backspace), "Without");
        assert_eq!(named("Super", Named::Backspace, KeyCode::Backspace), "Super+Backspace");
    }

    #[test]
    fn what_alt_gr_types_is_no_shortcut() {
        assert_eq!(typed("Ctrl+AltGr", "€", KeyCode::KeyE, Some('e')), "NoKey");
    }
}
