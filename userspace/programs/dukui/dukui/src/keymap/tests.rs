// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::HashMap;
use std::time::Duration;

use dukui_platform::{Modifiers, WindowId};

use super::written::{Key as Wanted, Named as WantedNamed};
use super::*;
use crate::command::{Keyed, KeyedMake};
use crate::{Attributes, Commands, Standard, Text};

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

#[test]
fn a_shortcut_is_said_with_whole_modifier_names_and_a_capital_letter() {
    let said = |written: &str| spoken(&written::parse_sequence(written).unwrap());
    assert_eq!(said("Ctrl+Up"), "Control+Up");
    assert_eq!(said("Ctrl+Shift+z"), "Control+Shift+Z");
    assert_eq!(said("Shift+Alt+Ctrl+Super+Left"), "Super+Control+Alt+Shift+Left");
    assert_eq!(said("Ctrl++"), "Control++");
    assert_eq!(said("F5"), "F5");
    assert_eq!(said("Ctrl+K Ctrl+C"), "Control+K Control+C");
}

/// Commands that are reached by keys in every way there is.
#[derive(Clone, Debug, PartialEq)]
enum Desk {
    Own,
    Handles,
    View(u8),
    Size(u8, u8),
}

impl Commands for Desk {
    fn id(&self) -> &'static str {
        match self {
            Desk::Own => "desk.own",
            Desk::Handles => "desk.handles",
            Desk::View(_) => "desk.view",
            Desk::Size(..) => "desk.size",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Desk::Own => Attributes::new().shortcuts(&["Ctrl+Up", "Ctrl+K"]).icon("go-up"),
            Desk::Handles => Attributes::new().standard("file.save"),
            Desk::View(_) | Desk::Size(..) => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        None
    }

    fn keyed() -> Vec<Keyed<Desk>> {
        let wider = |offered| match offered {
            Desk::Size(_, height) => Desk::Size(9, height),
            other => other,
        };
        vec![
            Keyed { keys: &["Ctrl+Up", "Ctrl+K"], make: KeyedMake::Whole(Desk::Own) },
            Keyed { keys: &["Ctrl+1"], make: KeyedMake::Whole(Desk::View(1)) },
            Keyed { keys: &["Ctrl+9"], make: KeyedMake::Rebind { id: "desk.size", rebind: wider } },
        ]
    }
}

#[test]
fn a_command_is_shown_with_the_first_keys_that_reach_it_however_they_do() {
    let first = |keymap: &Keymap, command: Desk| {
        keymap.first(&command).map(|keys| (spelled(&keys), spoken(&keys)))
    };
    let both = |shown: &str, said: &str| Some((shown.to_owned(), said.to_owned()));
    let usual = Keymap::default();
    assert_eq!(first(&usual, Desk::Own), both("Ctrl+Up", "Control+Up"));
    assert_eq!(first(&usual, Desk::Handles), both("Ctrl+S", "Control+S"));
    assert_eq!(first(&usual, Desk::View(1)), both("Ctrl+1", "Control+1"));
    assert_eq!(first(&usual, Desk::View(2)), None);
    assert_eq!(first(&usual, Desk::Size(9, 4)), both("Ctrl+9", "Control+9"));
    assert_eq!(first(&usual, Desk::Size(3, 4)), None);
    let person = Keymap::with_bindings([("file.save", &["Alt+S"][..])]);
    assert_eq!(first(&person, Desk::Handles), both("Alt+S", "Alt+S"));
}

#[test]
fn a_menu_shows_the_icon_of_the_standard_command_that_an_item_handles() {
    let icon = |command: Desk| Commands::attributes(&command).menu_icon();
    assert_eq!(icon(Desk::Own), Some("go-up"));
    assert_eq!(icon(Desk::Handles), Some("document-save"));
    assert_eq!(icon(Desk::View(1)), None);
}

#[test]
fn a_menu_shows_modifiers_that_are_held_alone_as_it_does_keys() {
    let shown = |written: &str| {
        let keys = Keys::read(written)?;
        Some((keys.spelled(), keys.spoken()))
    };
    let words = |spelled: &str, spoken: &str| Some((spelled.to_owned(), spoken.to_owned()));
    assert_eq!(shown("Ctrl"), words("Ctrl", "Control"));
    assert_eq!(shown("shift + ctrl"), words("Ctrl+Shift", "Control+Shift"));
    assert_eq!(shown("Ctrl+K Ctrl+P"), words("Ctrl+K Ctrl+P", "Control+K Control+P"));
    assert_eq!(shown("Ctrl++"), words("Ctrl++", "Control++"));
    assert_eq!(shown("Hyper"), None);
    assert_eq!(shown(""), None);
}

#[test]
fn plus_is_written_as_a_plus_and_is_equals_with_shift() {
    let shift = Modifiers { shift: true, ..Modifiers::default() };
    let plus = key(Key::Character("+".into()), shift);
    assert!(is("+", &plus));
    assert!(is("Shift+=", &plus));
    assert!(is("+", &key(Key::Character("+".into()), Modifiers::default())));
    assert_eq!(chord("Ctrl+Shift+="), chord("Ctrl++"));
    assert_eq!(chord("Shift + ="), chord("+"));
    assert!(!is("=", &plus));
    let both = written::parse_sequence("Ctrl+K +").unwrap();
    assert_eq!(both, [chord("Ctrl+K"), chord("+")]);
    let first = written::parse_sequence("+ Ctrl+K").unwrap();
    assert_eq!(first, [chord("+"), chord("Ctrl+K")]);
    let parts = crate::controls::look::shortcut_parts("+").expect("a key with no modifier");
    assert_eq!(parts.len(), 1);
}
