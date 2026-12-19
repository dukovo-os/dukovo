// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command's shortcut matched against a key the person pressed. The
//! shortcut reads as the derive read it when the app was compiled: both
//! compile `interface/shortcut.rs`, which says how one is written. Caps
//! Lock, Num Lock and AltGr never stop a shortcut matching, and Shift is
//! no part of a shortcut whose key is a character with no case, such as
//! `Ctrl++`: the layout says whether that character takes Shift.

#[path = "../../../interface/shortcut.rs"]
mod written;

use dukui_platform::{Key, KeyEvent, Named};
use written::Shortcut;

/// Whether the key `pressed` is the one `shortcut` names. A shortcut that
/// does not read names no key; the derive refuses one.
pub(crate) fn matches(shortcut: &str, pressed: &KeyEvent) -> bool {
    let Ok(Shortcut { modifiers: wanted, key }) = Shortcut::parse(shortcut) else {
        return false;
    };
    let held = pressed.modifiers;
    // The character a key with no case types says whether Shift was held.
    let shift = held.shift && key.takes_shift();
    let same_modifiers = (held.control, held.alt, shift, held.logo)
        == (wanted.control, wanted.alt, wanted.shift, wanted.logo);
    same_modifiers && names(key, &pressed.key)
}

/// Whether the key of a shortcut, `key`, is `pressed`.
fn names(key: written::Key, pressed: &Key) -> bool {
    match (key, pressed) {
        (written::Key::Named(named), Key::Named(pressed)) => platform(named) == *pressed,
        (written::Key::Character(character), Key::Character(typed)) => {
            typed.to_lowercase() == character.to_lowercase().collect::<String>()
        }
        _ => false,
    }
}

/// The named key `name` stands for.
pub(crate) fn named_key(name: &str) -> Option<Named> {
    written::named(name).map(platform)
}

/// The platform's key of a shortcut's named key.
fn platform(named: written::Named) -> Named {
    match named {
        written::Named::Enter => Named::Enter,
        written::Named::Tab => Named::Tab,
        written::Named::Space => Named::Space,
        written::Named::Backspace => Named::Backspace,
        written::Named::Delete => Named::Delete,
        written::Named::Escape => Named::Escape,
        written::Named::Left => Named::Left,
        written::Named::Right => Named::Right,
        written::Named::Up => Named::Up,
        written::Named::Down => Named::Down,
        written::Named::Home => Named::Home,
        written::Named::End => Named::End,
        written::Named::PageUp => Named::PageUp,
        written::Named::PageDown => Named::PageDown,
        written::Named::Insert => Named::Insert,
        written::Named::F(number) => Named::F(number),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Modifiers, WindowId};

    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            window: WindowId(1),
            key,
            code: 0,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers,
            time: Duration::ZERO,
        }
    }

    const CTRL: Modifiers = Modifiers {
        shift: false,
        control: true,
        alt: false,
        logo: false,
        alt_graph: false,
        caps_lock: false,
        num_lock: false,
    };

    #[test]
    fn a_shortcut_matches_its_key_with_exactly_its_modifiers() {
        let up = key(Key::Named(Named::Up), CTRL);
        assert!(matches("Ctrl+Up", &up));
        assert!(matches("control + up", &up));
        assert!(!matches("Up", &up), "Ctrl is held");
        assert!(!matches("Ctrl+Shift+Up", &up));
        assert!(!matches("Ctrl+Down", &up));
        let locked = key(Key::Named(Named::Up), Modifiers { caps_lock: true, ..CTRL });
        assert!(matches("Ctrl+Up", &locked), "a lock is no modifier");
    }

    #[test]
    fn a_character_matches_in_either_case_and_plus_is_a_key() {
        let shifted = Modifiers { shift: true, ..CTRL };
        assert!(matches("Ctrl+Shift+Z", &key(Key::Character("Z".into()), shifted)));
        assert!(matches("Ctrl+Shift+z", &key(Key::Character("Z".into()), shifted)));
        assert!(matches("Ctrl++", &key(Key::Character("+".into()), CTRL)));
        assert!(matches("F5", &key(Key::Named(Named::F(5)), Modifiers::default())));
        assert!(!matches("F25", &key(Key::Named(Named::F(25)), Modifiers::default())));
        assert!(!matches("Hyper+A", &key(Key::Character("a".into()), CTRL)));
    }

    #[test]
    fn shift_is_ignored_for_a_character_with_no_case_and_held_to_for_a_letter() {
        let shifted = Modifiers { shift: true, ..CTRL };
        // A layout that types `+` with Shift, as the United States', and
        // one that types it without.
        assert!(matches("Ctrl++", &key(Key::Character("+".into()), shifted)));
        assert!(matches("Ctrl++", &key(Key::Character("+".into()), CTRL)));
        assert!(matches("Ctrl+Shift++", &key(Key::Character("+".into()), CTRL)));
        assert!(!matches("Ctrl+Z", &key(Key::Character("Z".into()), shifted)));
        assert!(!matches("Ctrl+Shift+Z", &key(Key::Character("z".into()), CTRL)));
        assert!(!matches("Ctrl+Up", &key(Key::Named(Named::Up), shifted)));
    }

    #[test]
    fn named_keys_are_the_platform_s_of_the_same_name() {
        assert_eq!(named_key("PageDown"), Some(Named::PageDown));
        assert_eq!(named_key("esc"), Some(Named::Escape));
        assert_eq!(named_key("F24"), Some(Named::F(24)));
        assert_eq!(named_key("F0"), None);
        assert_eq!(named_key("a"), None);
    }
}
