// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::HashMap;
use std::time::Duration;

use dukui_platform::{Modifiers, WindowId};

use super::written::{Key as Wanted, Named as WantedNamed};
use super::*;
use crate::Standard;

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

fn chord(written: &str) -> Shortcut {
    Shortcut::parse(written).unwrap()
}

/// Whether `written` is `pressed`.
fn is(written: &str, pressed: &KeyEvent) -> bool {
    matches(&chord(written), pressed)
}

#[test]
fn a_shortcut_matches_its_key_with_exactly_its_modifiers() {
    let up = key(Key::Named(Named::Up), CTRL);
    assert!(is("Ctrl+Up", &up));
    assert!(is("control + up", &up));
    assert!(!is("Up", &up), "Ctrl is held");
    assert!(!is("Ctrl+Shift+Up", &up));
    assert!(!is("Ctrl+Down", &up));
    let locked = key(Key::Named(Named::Up), Modifiers { caps_lock: true, ..CTRL });
    assert!(is("Ctrl+Up", &locked), "a lock is no modifier");
    let graph = key(Key::Named(Named::Up), Modifiers { alt_graph: true, ..CTRL });
    assert!(is("Ctrl+Up", &graph), "AltGr is no modifier");
}

#[test]
fn a_character_matches_in_either_case_and_plus_is_a_key() {
    let shifted = Modifiers { shift: true, ..CTRL };
    assert!(is("Ctrl+Shift+Z", &key(Key::Character("Z".into()), shifted)));
    assert!(is("Ctrl+Shift+z", &key(Key::Character("Z".into()), shifted)));
    assert!(is("Ctrl++", &key(Key::Character("+".into()), CTRL)));
    assert!(is("F5", &key(Key::Named(Named::F(5)), Modifiers::default())));
    assert!(!is("F6", &key(Key::Named(Named::F(5)), Modifiers::default())));
}

#[test]
fn shift_is_ignored_for_a_character_with_no_case_and_held_to_for_a_letter() {
    let shifted = Modifiers { shift: true, ..CTRL };
    // A layout that types `+` with Shift, as the United States', and one
    // that types it without.
    assert!(is("Ctrl++", &key(Key::Character("+".into()), shifted)));
    assert!(is("Ctrl++", &key(Key::Character("+".into()), CTRL)));
    assert!(is("Ctrl+Shift++", &key(Key::Character("+".into()), CTRL)));
    assert!(!is("Ctrl+Z", &key(Key::Character("Z".into()), shifted)));
    assert!(!is("Ctrl+Shift+Z", &key(Key::Character("z".into()), CTRL)));
    assert!(!is("Ctrl+Up", &key(Key::Named(Named::Up), shifted)));
}

#[test]
fn a_key_that_types_cyrillic_matches_by_its_latin_letter() {
    let mut pressed = key(Key::Character("я".into()), CTRL);
    pressed.latin = Some('z');
    assert!(is("Ctrl+Z", &pressed));
    assert!(is("Ctrl+z", &pressed));
    assert!(!is("Ctrl+Y", &pressed));
    pressed.latin = None;
    assert!(!is("Ctrl+Z", &pressed), "a key with no Latin letter has none to match");
}

#[test]
fn a_key_that_types_a_latin_letter_matches_by_that_letter_whatever_its_code() {
    // On a French layout the key at the US `z` types `w`, and the key at
    // the US `a` types `q`: `Ctrl+Z` is the key that types `z`.
    let mut typed_z = key(Key::Character("z".into()), CTRL);
    typed_z.code = 17;
    typed_z.latin = Some('w');
    assert!(is("Ctrl+Z", &typed_z));
    assert!(!is("Ctrl+W", &typed_z));
    typed_z.code = 44;
    typed_z.latin = Some('z');
    assert!(is("Ctrl+Z", &typed_z));
}

#[test]
fn the_latin_letter_does_not_stand_in_for_a_character_the_layout_typed() {
    // A German key at the US `z` types `y`: it is not `Ctrl+Z`.
    let mut german = key(Key::Character("y".into()), CTRL);
    german.latin = Some('z');
    assert!(!is("Ctrl+Z", &german));
    assert!(is("Ctrl+Y", &german));
}

#[test]
fn named_keys_are_the_platform_s_of_the_same_name() {
    assert_eq!(named_key("PageDown"), Some(Named::PageDown));
    assert_eq!(named_key("esc"), Some(Named::Escape));
    assert_eq!(named_key("F24"), Some(Named::F(24)));
    assert_eq!(named_key("F0"), None);
    assert_eq!(named_key("a"), None);
}

#[test]
fn the_style_reads_and_holds_the_palette() {
    let text = include_str!("../../../interface/keymap.toml");
    assert!(read_style(text).is_ok());
    assert_eq!(spelled(&style()[PALETTE][0]), "Ctrl+Shift+P");
    assert!(read_style("[keys]\n\"a.b\" = \"Hyper+A\"\n").is_err());
}

#[test]
fn every_entry_is_a_standard_command_or_the_palette() {
    for id in style().keys() {
        assert!(id == PALETTE || Standard::from_id(id).is_some(), "{id} is no standard command");
    }
}

#[test]
fn every_entry_has_a_key_and_every_key_is_one_chord_or_two() {
    for (id, keys) in style() {
        assert!(!keys.is_empty(), "{id} has no key");
        for sequence in keys {
            assert!((1..=2).contains(&sequence.len()), "{id}: {}", spelled(sequence));
        }
    }
}

#[test]
fn no_chord_or_sequence_reaches_two_commands() {
    let mut reached: HashMap<String, &str> = HashMap::new();
    for (id, keys) in style() {
        for sequence in keys {
            let spelling = spelled(sequence).to_lowercase();
            if let Some(other) = reached.insert(spelling.clone(), id) {
                assert_eq!(other, id, "{spelling} reaches {other} and {id}");
            }
        }
    }
}

#[test]
fn no_sequence_begins_with_another_entry_s_whole_shortcut() {
    let mut whole: HashMap<String, &str> = HashMap::new();
    for (id, keys) in style() {
        for sequence in keys.iter().filter(|sequence| sequence.len() == 1) {
            whole.insert(spelled(sequence).to_lowercase(), id);
        }
    }
    for (id, keys) in style() {
        for sequence in keys.iter().filter(|sequence| sequence.len() > 1) {
            let first = spelled(&sequence[..1]).to_lowercase();
            if let Some(other) = whole.get(&first) {
                panic!("{id}'s {} begins with {other}'s {first}", spelled(sequence));
            }
        }
    }
}

/// Whether windowd keeps `chord` for itself, with Shift left out of the
/// comparison so that `Alt+Shift+Tab` counts as `Alt+Tab`.
fn windowd_keeps(chord: &Shortcut) -> bool {
    let held = chord.modifiers;
    if held.logo {
        return true;
    }
    match chord.key {
        Wanted::Named(WantedNamed::F(number)) if held.control && held.alt => number <= 12,
        Wanted::Named(WantedNamed::Delete | WantedNamed::Backspace) => held.control && held.alt,
        Wanted::Character('t') => held.control && held.alt,
        Wanted::Named(WantedNamed::Tab) => held.alt && !held.control,
        Wanted::Named(WantedNamed::F(4) | WantedNamed::Space) => held.alt && !held.control,
        _ => false,
    }
}

#[test]
fn no_entry_takes_a_key_windowd_keeps() {
    for (id, keys) in style() {
        for chord in keys.iter().flatten() {
            assert!(!windowd_keeps(chord), "{id} takes {}", spelled(&[*chord]));
        }
    }
}

#[test]
fn the_check_for_windowd_s_keys_sees_each_of_them() {
    for kept in [
        "Super+L",
        "Super+Shift+Left",
        "Ctrl+Alt+F1",
        "Ctrl+Alt+F12",
        "Ctrl+Alt+Delete",
        "Ctrl+Alt+Backspace",
        "Ctrl+Alt+T",
        "Alt+Tab",
        "Alt+Shift+Tab",
        "Alt+F4",
        "Alt+Space",
    ] {
        assert!(windowd_keeps(&chord(kept)), "{kept}");
    }
    for free in
        ["Ctrl+Tab", "Ctrl+Alt+Up", "Ctrl+Alt+F13", "Alt+Left", "Ctrl+T", "F4", "Ctrl+Space"]
    {
        assert!(!windowd_keeps(&chord(free)), "{free}");
    }
}

#[test]
fn a_binding_replaces_every_key_of_a_command_and_the_style_gives_the_rest() {
    let keymap = Keymap::with_bindings([("edit.copy", &["Ctrl+Shift+C"][..])]);
    let copy = keymap.keys("edit.copy", Some("edit.copy"), &[]);
    assert_eq!(copy.iter().map(|keys| spelled(keys)).collect::<Vec<_>>(), ["Ctrl+Shift+C"]);
    let paste = keymap.keys("edit.paste", Some("edit.paste"), &[]);
    assert_eq!(paste.iter().map(|keys| spelled(keys)).collect::<Vec<_>>(), ["Ctrl+V"]);
    let own = keymap.keys("note.pin", None, &["Ctrl+K Ctrl+P"]);
    assert_eq!(spelled(&own[0]), "Ctrl+K Ctrl+P");
}
