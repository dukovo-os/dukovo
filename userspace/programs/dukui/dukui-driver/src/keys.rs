// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys by name: the evdev names without `KEY_`, in lowercase, and the
//! chords a command line writes with them (`ctrl+s`).

use input::abi::{
    KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8, KEY_9, KEY_A, KEY_APOSTROPHE,
    KEY_B, KEY_BACKSLASH, KEY_BACKSPACE, KEY_C, KEY_CAPSLOCK, KEY_COMMA, KEY_D, KEY_DELETE,
    KEY_DOT, KEY_DOWN, KEY_E, KEY_END, KEY_ENTER, KEY_EQUAL, KEY_ESC, KEY_F, KEY_F1, KEY_F2,
    KEY_F3, KEY_F4, KEY_F5, KEY_F6, KEY_F7, KEY_F8, KEY_F9, KEY_F10, KEY_F11, KEY_F12, KEY_G,
    KEY_GRAVE, KEY_H, KEY_HOME, KEY_I, KEY_INSERT, KEY_J, KEY_K, KEY_L, KEY_LEFT, KEY_LEFTALT,
    KEY_LEFTBRACE, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_M, KEY_MINUS, KEY_N, KEY_O,
    KEY_P, KEY_PAGEDOWN, KEY_PAGEUP, KEY_Q, KEY_R, KEY_RIGHT, KEY_RIGHTALT, KEY_RIGHTBRACE,
    KEY_RIGHTCTRL, KEY_RIGHTMETA, KEY_RIGHTSHIFT, KEY_S, KEY_SEMICOLON, KEY_SLASH, KEY_SPACE,
    KEY_T, KEY_TAB, KEY_U, KEY_UP, KEY_V, KEY_W, KEY_X, KEY_Y, KEY_Z,
};

/// The keys that hold a state while another is pressed, by the names a
/// chord's modifiers go by: the evdev names, and the short ones.
const MODIFIERS: [(&str, u16); 12] = [
    ("leftctrl", KEY_LEFTCTRL),
    ("rightctrl", KEY_RIGHTCTRL),
    ("leftshift", KEY_LEFTSHIFT),
    ("rightshift", KEY_RIGHTSHIFT),
    ("leftalt", KEY_LEFTALT),
    ("rightalt", KEY_RIGHTALT),
    ("leftmeta", KEY_LEFTMETA),
    ("rightmeta", KEY_RIGHTMETA),
    ("ctrl", KEY_LEFTCTRL),
    ("shift", KEY_LEFTSHIFT),
    ("alt", KEY_LEFTALT),
    ("super", KEY_LEFTMETA),
];

/// The keys that are no modifiers, by their evdev names without `KEY_`.
const KEYS: [(&str, u16); 75] = [
    ("esc", KEY_ESC),
    ("1", KEY_1),
    ("2", KEY_2),
    ("3", KEY_3),
    ("4", KEY_4),
    ("5", KEY_5),
    ("6", KEY_6),
    ("7", KEY_7),
    ("8", KEY_8),
    ("9", KEY_9),
    ("0", KEY_0),
    ("minus", KEY_MINUS),
    ("equal", KEY_EQUAL),
    ("backspace", KEY_BACKSPACE),
    ("tab", KEY_TAB),
    ("q", KEY_Q),
    ("w", KEY_W),
    ("e", KEY_E),
    ("r", KEY_R),
    ("t", KEY_T),
    ("y", KEY_Y),
    ("u", KEY_U),
    ("i", KEY_I),
    ("o", KEY_O),
    ("p", KEY_P),
    ("leftbrace", KEY_LEFTBRACE),
    ("rightbrace", KEY_RIGHTBRACE),
    ("enter", KEY_ENTER),
    ("a", KEY_A),
    ("s", KEY_S),
    ("d", KEY_D),
    ("f", KEY_F),
    ("g", KEY_G),
    ("h", KEY_H),
    ("j", KEY_J),
    ("k", KEY_K),
    ("l", KEY_L),
    ("semicolon", KEY_SEMICOLON),
    ("apostrophe", KEY_APOSTROPHE),
    ("grave", KEY_GRAVE),
    ("backslash", KEY_BACKSLASH),
    ("z", KEY_Z),
    ("x", KEY_X),
    ("c", KEY_C),
    ("v", KEY_V),
    ("b", KEY_B),
    ("n", KEY_N),
    ("m", KEY_M),
    ("comma", KEY_COMMA),
    ("dot", KEY_DOT),
    ("slash", KEY_SLASH),
    ("space", KEY_SPACE),
    ("capslock", KEY_CAPSLOCK),
    ("f1", KEY_F1),
    ("f2", KEY_F2),
    ("f3", KEY_F3),
    ("f4", KEY_F4),
    ("f5", KEY_F5),
    ("f6", KEY_F6),
    ("f7", KEY_F7),
    ("f8", KEY_F8),
    ("f9", KEY_F9),
    ("f10", KEY_F10),
    ("f11", KEY_F11),
    ("f12", KEY_F12),
    ("home", KEY_HOME),
    ("up", KEY_UP),
    ("pageup", KEY_PAGEUP),
    ("left", KEY_LEFT),
    ("right", KEY_RIGHT),
    ("end", KEY_END),
    ("down", KEY_DOWN),
    ("pagedown", KEY_PAGEDOWN),
    ("insert", KEY_INSERT),
    ("delete", KEY_DELETE),
];

/// A key pressed with modifiers held: the modifiers go down in the
/// order written, then the key goes down and up, then the modifiers go
/// up in the reverse order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    /// The codes of the modifiers, in the order they are pressed.
    pub modifiers: Vec<u16>,
    /// The code of the key.
    pub key: u16,
}

impl Chord {
    /// Each key event of the chord, in order: the code, and whether it
    /// goes down.
    pub fn events(&self) -> Vec<(u16, bool)> {
        let down = self.modifiers.iter().map(|&code| (code, true));
        let up = self.modifiers.iter().rev().map(|&code| (code, false));
        down.chain([(self.key, true), (self.key, false)]).chain(up).collect()
    }
}

/// The code of the key named `name`, which a key of the chord's last
/// place may have.
fn key_named(name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    let found = KEYS.iter().chain(&MODIFIERS).find(|(known, _)| *known == name);
    found.map(|&(_, code)| code)
}

/// The code of the modifier named `name`.
fn modifier_named(name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    MODIFIERS.iter().find(|(known, _)| *known == name).map(|&(_, code)| code)
}

/// The chord `text` writes: a key's name, or modifiers and a key
/// joined with `+`, as in `ctrl+s` and `alt+shift+tab`.
///
/// # Errors
///
/// What is wrong with `text`, in words for the person who typed it.
pub fn chord(text: &str) -> Result<Chord, String> {
    let mut names: Vec<&str> = text.split('+').collect();
    let last = names.pop().unwrap_or_default();
    let key = key_named(last).ok_or_else(|| match last {
        "" => format!("`{text}` names no key after its last `+`"),
        _ => format!(
            "`{last}` is not the name of a key (the names are evdev's, without KEY_, in lowercase)"
        ),
    })?;
    let modifiers = names
        .iter()
        .map(|name| modifier_named(name).ok_or_else(|| not_a_modifier(name)))
        .collect::<Result<Vec<u16>, String>>()?;
    Ok(Chord { modifiers, key })
}

/// What is said of `name`, which is no modifier.
fn not_a_modifier(name: &str) -> String {
    if key_named(name).is_some() {
        format!("`{name}` is a key and not a modifier: only the last name of a chord is a key")
    } else {
        format!("`{name}` is not the name of a modifier (ctrl, shift, alt or super)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_alone_is_a_chord_of_no_modifiers() {
        assert_eq!(chord("a").unwrap(), Chord { modifiers: vec![], key: KEY_A });
        assert_eq!(chord("enter").unwrap().key, KEY_ENTER);
        assert_eq!(chord("tab").unwrap().key, KEY_TAB);
        assert_eq!(chord("f12").unwrap().key, KEY_F12);
    }

    #[test]
    fn modifiers_are_kept_in_the_order_written() {
        let found = chord("alt+shift+tab").unwrap();
        assert_eq!(found.modifiers, [KEY_LEFTALT, KEY_LEFTSHIFT]);
        assert_eq!(found.key, KEY_TAB);
        assert_eq!(chord("shift+alt+tab").unwrap().modifiers, [KEY_LEFTSHIFT, KEY_LEFTALT]);
        assert_eq!(chord("ctrl+s").unwrap(), Chord { modifiers: vec![KEY_LEFTCTRL], key: KEY_S });
    }

    #[test]
    fn modifiers_go_down_in_order_and_up_in_reverse() {
        let events = chord("ctrl+alt+delete").unwrap().events();
        assert_eq!(
            events,
            [
                (KEY_LEFTCTRL, true),
                (KEY_LEFTALT, true),
                (KEY_DELETE, true),
                (KEY_DELETE, false),
                (KEY_LEFTALT, false),
                (KEY_LEFTCTRL, false),
            ]
        );
        assert_eq!(chord("a").unwrap().events(), [(KEY_A, true), (KEY_A, false)]);
    }

    #[test]
    fn a_name_of_either_side_and_a_short_name_both_name_a_modifier() {
        assert_eq!(chord("rightctrl+a").unwrap().modifiers, [KEY_RIGHTCTRL]);
        assert_eq!(chord("super+up").unwrap().modifiers, [KEY_LEFTMETA]);
        assert_eq!(chord("rightalt+e").unwrap().modifiers, [KEY_RIGHTALT]);
        // A modifier is a key too, when it stands last.
        assert_eq!(
            chord("ctrl+shift").unwrap(),
            Chord { modifiers: vec![KEY_LEFTCTRL], key: KEY_LEFTSHIFT }
        );
    }

    #[test]
    fn names_are_read_in_any_case() {
        assert_eq!(chord("Ctrl+Q").unwrap(), chord("ctrl+q").unwrap());
    }

    #[test]
    fn a_name_that_is_no_key_is_refused_by_name() {
        assert!(chord("nokey").unwrap_err().contains("`nokey` is not the name of a key"));
        assert!(chord("KEY_A").unwrap_err().contains("`KEY_A`"));
        assert!(chord("").unwrap_err().contains("no key"));
        assert!(chord("ctrl+").unwrap_err().contains("no key after its last `+`"));
    }

    #[test]
    fn a_key_before_the_last_place_is_no_modifier() {
        assert!(chord("a+b").unwrap_err().contains("`a` is a key and not a modifier"));
        assert!(chord("hyper+b").unwrap_err().contains("`hyper` is not the name of a modifier"));
        assert!(chord("+a").unwrap_err().contains("not the name of a modifier"));
    }

    #[test]
    fn a_key_has_one_name_in_the_table_and_a_name_one_key() {
        let mut names: Vec<&str> = KEYS.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), KEYS.len());
        let mut codes: Vec<u16> = KEYS.iter().map(|&(_, code)| code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), KEYS.len());
    }
}
