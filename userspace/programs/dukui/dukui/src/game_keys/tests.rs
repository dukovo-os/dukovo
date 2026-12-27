// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person's keys for a game: giving and taking them, the keys that are
//! the system's, and what the preferences file holds and gives back.

use dukui_macros::Stored;
use serde::{Deserialize, Serialize};

use super::GameKeys;
use crate::stored::encode::Tree;
use crate::widget::{KeyCode, KeySet};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Action {
    Left,
    Right,
    Fire,
}

fn first() -> GameKeys<Action> {
    GameKeys::new([
        (Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA]),
        (Action::Right, [KeyCode::ArrowRight, KeyCode::KeyD]),
        (Action::Fire, [KeyCode::Space, KeyCode::KeyK]),
    ])
}

#[derive(Clone, Debug, PartialEq, Stored)]
#[stored(name = "prefs")]
struct Prefs {
    keys: GameKeys<Action>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { keys: first() }
    }
}

/// The preferences file of `prefs`, as it is written.
fn written(prefs: &Prefs) -> String {
    let tree = Tree::that_reads_back(prefs).expect("they read back");
    toml::to_string(&tree.into_value()).expect("a table")
}

/// The preferences that the file `text` gives.
fn read(text: &str) -> Prefs {
    toml::from_str(text).expect("the file reads")
}

#[test]
fn a_key_has_the_action_it_was_given_and_holding_it_holds_the_action() {
    let keys = first();
    assert_eq!(keys.action(KeyCode::KeyA), Some(Action::Left));
    assert_eq!(keys.action(KeyCode::KeyZ), None);
    let mut down = KeySet::default();
    assert!(!keys.is_down(Action::Fire, &down));
    down.press(KeyCode::KeyK);
    assert!(keys.is_down(Action::Fire, &down) && !keys.is_down(Action::Left, &down));
}

#[test]
fn an_action_has_one_key_first_or_two() {
    let mut keys = GameKeys::new([(Action::Fire, [KeyCode::Space])])
        .and([(Action::Left, [KeyCode::ArrowLeft, KeyCode::KeyA])]);
    assert_eq!(keys.places(Action::Fire), [Some(KeyCode::Space), None]);
    assert!(keys.missing().is_empty());
    keys.set(Action::Fire, 1, Some(KeyCode::KeyF));
    assert_eq!(keys.places(Action::Fire), [Some(KeyCode::Space), Some(KeyCode::KeyF)]);
    keys.reset();
    assert!(keys.is_first() && keys.places(Action::Fire)[1].is_none());
}

#[test]
#[should_panic(expected = "a first set gives each key to one action")]
fn a_key_that_two_actions_have_first_is_a_bug() {
    let _ = GameKeys::new([(Action::Fire, [KeyCode::Space]), (Action::Left, [KeyCode::Space])]);
}

#[test]
fn a_key_given_is_taken_from_the_action_that_had_it_which_is_named() {
    let mut keys = first();
    assert_eq!(keys.set(Action::Fire, 0, Some(KeyCode::KeyA)), Some(Action::Left));
    assert_eq!(keys.places(Action::Left), [Some(KeyCode::ArrowLeft), None]);
    assert_eq!(keys.places(Action::Fire), [Some(KeyCode::KeyA), Some(KeyCode::KeyK)]);
    assert!(!keys.is_first());
    // Moved between the places of one action, it is taken from nobody.
    assert_eq!(keys.set(Action::Fire, 1, Some(KeyCode::KeyA)), None);
    assert_eq!(keys.places(Action::Fire), [None, Some(KeyCode::KeyA)]);
}

#[test]
fn an_action_left_with_no_key_is_missing() {
    let mut keys = first();
    assert!(keys.missing().is_empty());
    keys.set(Action::Right, 0, None);
    keys.set(Action::Left, 0, Some(KeyCode::KeyD));
    assert_eq!(keys.missing(), [Action::Right]);
}

#[test]
fn the_systems_keys_are_refused_with_a_reason() {
    let mut keys = first();
    for key in [
        KeyCode::MetaLeft,
        KeyCode::MetaRight,
        KeyCode::Escape,
        KeyCode::F11,
        KeyCode::PrintScreen,
        KeyCode::MediaPlayPause,
        KeyCode::AudioVolumeUp,
    ] {
        let why = GameKeys::<Action>::refusal(key).expect("a reason").in_english();
        assert!(why.ends_with('.'), "{key:?}: {why}");
        assert_eq!(keys.set(Action::Fire, 0, Some(key)), None);
    }
    assert!(keys.is_first());
    assert!(GameKeys::<Action>::refusal(KeyCode::Enter).is_none());
}

#[test]
fn back_at_its_first_key_a_set_is_first_again_and_reset_makes_it_so() {
    let mut keys = first();
    keys.set(Action::Left, 1, Some(KeyCode::KeyJ));
    keys.set(Action::Left, 1, Some(KeyCode::KeyA));
    assert!(keys.is_first());
    keys.set(Action::Left, 0, None);
    keys.reset();
    assert_eq!(keys, first());
}

#[test]
fn only_what_differs_is_written_by_the_keys_web_names_and_read_back() {
    assert_eq!(written(&Prefs::default()).trim(), "[keys]");
    let mut prefs = Prefs::default();
    prefs.keys.set(Action::Fire, 1, Some(KeyCode::ShiftLeft));
    let text = written(&prefs);
    assert!(text.contains("ShiftLeft") && !text.contains("Left ="), "{text}");
    assert_eq!(read(&text), prefs);
}

#[test]
fn a_later_first_set_reaches_an_action_the_person_left_as_it_was() {
    let mut old = Prefs::default();
    old.keys.set(Action::Fire, 1, Some(KeyCode::KeyJ));
    let mut back = read(&written(&old));
    // As `Default` of a later version gives it.
    back.keys.first[0].1 = [Some(KeyCode::KeyJ), Some(KeyCode::KeyH)];
    // The key the person chose stays theirs.
    assert_eq!(back.keys.places(Action::Left), [None, Some(KeyCode::KeyH)]);
    assert_eq!(back.keys.places(Action::Fire), [Some(KeyCode::Space), Some(KeyCode::KeyJ)]);
}

#[test]
fn a_name_this_version_does_not_know_is_the_first_key_and_no_error() {
    let prefs = read(
        "[keys]\nFire = [\"Hyperspace\", \"KeyJ\"]\nWarp = [\"KeyW\", \"KeyE\"]\n\
         Left = [\"Escape\", { none = true }]\n",
    );
    assert_eq!(prefs.keys.places(Action::Fire), [Some(KeyCode::Space), Some(KeyCode::KeyJ)]);
    assert_eq!(prefs.keys.places(Action::Left), [Some(KeyCode::ArrowLeft), None]);
    assert_eq!(prefs.keys.action(KeyCode::KeyW), None);
}

#[derive(Clone, Debug, Default, PartialEq, Stored)]
struct Controls {
    keys: Prefs,
}

#[derive(Clone, Debug, Default, PartialEq, Stored)]
struct Listed {
    sets: Vec<GameKeys<Action>>,
}

#[test]
fn a_first_key_that_stands_in_for_an_unknown_one_takes_no_key_the_file_gives() {
    let kept =
        read("[keys]\nLeft = [\"Hyperspace\", \"KeyQ\"]\nRight = [\"ArrowLeft\", \"KeyD\"]\n");
    assert_eq!(kept.keys.places(Action::Right), [Some(KeyCode::ArrowLeft), Some(KeyCode::KeyD)]);
    assert_eq!(kept.keys.places(Action::Left), [None, Some(KeyCode::KeyQ)]);
}

#[test]
fn a_set_reads_back_in_a_stored_type_of_a_stored_type_and_a_list_of_them_says_why_not() {
    let mut controls = Controls::default();
    controls.keys.keys.set(Action::Left, 0, None);
    let tree = Tree::that_reads_back(&controls).expect("they read back");
    let text = toml::to_string(&tree.into_value()).expect("a table");
    assert_eq!(toml::from_str::<Controls>(&text), Ok(controls));
    let why = Tree::that_reads_back(&Listed { sets: vec![first()] }).expect_err("no first set");
    assert!(format!("{why:?}").contains("over the first set its Default gives"), "{why:?}");
}
