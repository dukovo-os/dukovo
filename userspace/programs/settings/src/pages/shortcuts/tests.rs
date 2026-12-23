// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the changes of keys write, and that every key has words.

use desktop_keys::{TABLE, row};
use serde_json::json;

use super::*;
use crate::store::StoreCommand;
use crate::tests::Folder;

const SYSTEM: &str = r#"{"keys": {"changed": {"card": "Super+Q"}}}"#;
const PERSON: &str = r#"{
    "keys": {
        "changed": {"clear": "Super+E", "lock": ""},
        "own": [{"keys": "Super+F9", "launcher": "own/back-up", "task": "all"},
            {"keys": 3},
            {"keys": "Ctrl+Alt+A", "launcher": "terminal"}]
    },
    "global_shortcuts": {"org.example.meander": {"player.toggle-pause": "Ctrl+Alt+P",
        "next": ""}}
}"#;

fn store(folder: &Folder) -> Store {
    let files = folder.files();
    std::fs::write(files.windows.0.clone(), SYSTEM).unwrap();
    std::fs::write(files.windows.1.clone(), PERSON).unwrap();
    Store::new(files, false)
}

fn the(id: &str) -> What {
    What::Row(row(id).unwrap())
}

fn app(command: &str) -> What {
    What::App("org.example.meander".to_owned(), command.to_owned())
}

/// What `command` makes of the three settings that `store` has.
fn done(command: StoreCommand, store: &Store) -> Value {
    let StoreCommand::EditAll(edits) = command else { panic!("{command:?} is no edit") };
    let mut root = json!({});
    for (key, edit) in edits {
        root[key.name()] = edit.of(store.value(key));
    }
    root
}

#[test]
fn every_key_of_the_table_is_on_the_page_in_words_of_its_own() {
    let mut words: Vec<String> = TABLE.iter().map(|row| given::does(row).in_english()).collect();
    for (row, words) in TABLE.iter().zip(&words) {
        assert!(*words != row.id && !words.trim().is_empty(), "{}", row.id);
    }
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), TABLE.len());
    let groups = [Among::Windows, Among::Desktops, Among::Panels, Among::Pictures, Among::Aids];
    let rows = groups.into_iter().flat_map(Given::rows);
    assert_eq!(rows.filter(|what| matches!(what, What::Row(_))).count(), TABLE.len());
}

#[test]
fn keys_show_as_they_are_and_what_the_person_changed_is_marked() {
    let folder = Folder::with("", "");
    let given = Given::of(&store(&folder));
    let keys = |what: What| given.keys(&what);
    assert_eq!(keys(the("clear")).as_deref(), Some("Super+E"));
    assert_eq!((keys(the("lock")), keys(app("next"))), (None, None));
    assert_eq!(keys(the("app")).as_deref(), Some("Super+1 to 9"));
    assert_eq!(keys(the("console")).as_deref(), Some("Ctrl+Alt+F1 to F12"));
    assert_eq!(keys(app("player.toggle-pause")).as_deref(), Some("Ctrl+Alt+P"));
    let changed = ["clear", "lock", "card", "close"].map(|id| given.is_changed(row(id).unwrap()));
    assert_eq!(changed, [true, true, false, false], "the system's file is how it was built");
    // The entry that is wrong is not there, and the others keep their places.
    assert_eq!(given.own().collect::<Vec<_>>(), [What::Own(1), What::Own(3)]);
    assert_eq!(keys(What::Own(3)).as_deref(), Some("Ctrl+Alt+A"));
    let name = given.name(&app("player.toggle-pause")).in_english();
    let shown: String = name.chars().filter(char::is_ascii).collect();
    assert_eq!(shown, "org.example.meander: toggle pause");
}

#[test]
fn what_has_keys_is_found_wherever_the_person_or_an_app_has_them() {
    let folder = Folder::with("", "");
    let given = Given::of(&store(&folder));
    let others = |what: &str, written| given.others(&the(what), written);
    assert_eq!(others("search", Some("Super+E")), Ok(vec![the("clear")]));
    assert_eq!(others("search", Some("Super+F9")), Ok(vec![What::Own(1)]));
    assert_eq!(others("search", Some("Ctrl+Alt+P")), Ok(vec![app("player.toggle-pause")]));
    assert_eq!(others("search", Some("Super+L")), Ok(vec![]), "the lock gave them up");
    assert_eq!(others("search", Some("Super+S")), Ok(vec![]), "they are its own");
    assert!(others("search", Some("Ctrl+Alt+Delete")).is_err());
    // As built is what the system's file has.
    assert_eq!(others("lock", None), Ok(vec![]));
    assert_eq!(given.as_built(&the("card")), "Super+Q");
    let app_s = given.others(&app("next"), Some("Ctrl+Alt+P"));
    assert_eq!(app_s, Ok(vec![app("player.toggle-pause")]));
    assert_eq!(given.others(&app("next"), Some("Super+G")), Err(desktop_keys::Why::Desktop));
    assert_eq!(given.others(&What::New, Some("Super+G")), Ok(vec![]));
}

#[test]
fn keys_that_go_from_one_to_another_are_one_edit_of_all_that_changes() {
    let folder = Folder::with("", "");
    let store = store(&folder);
    let given = Given::of(&store);
    // From one of the desktop's to another.
    let from = given.give(&the("search"), Some("Super+E"), &[the("clear")]);
    let expected = json!({"clear": "", "lock": "", "card": "Super+Q", "search": "Super+E"});
    assert_eq!(done(from, &store), json!({"keys.changed": expected}));
    // From an app and the person's own to one of the desktop's.
    let from = [app("player.toggle-pause"), What::Own(3)];
    let all = done(given.give(&the("clear"), None, &from), &store);
    assert_eq!(all["keys.changed"], json!({"lock": "", "card": "Super+Q"}));
    assert_eq!(all["keys.own"][2], json!({"keys": "", "launcher": "terminal"}));
    assert_eq!(all["global_shortcuts"]["org.example.meander"]["player.toggle-pause"], "");
    // Keys as built are no change, and the system's are what is built.
    let same = done(given.give(&the("card"), Some("Super+Q"), &[]), &store);
    assert_eq!(same["keys.changed"], json!({"clear": "Super+E", "lock": ""}));
}

#[test]
fn an_entry_of_the_person_s_is_found_again_where_another_program_moved_it() {
    let folder = Folder::with("", "");
    let store = store(&folder);
    let given = Given::of(&store);
    let StoreCommand::EditAll(edits) = given.remove(&What::Own(3)) else { panic!() };
    let moved = json!([{"keys": "Ctrl+Alt+A", "launcher": "terminal"}, {"keys": "F9",
        "launcher": "help"}]);
    assert_eq!(edits[0].1.of(moved), json!([{"keys": "F9", "launcher": "help"}]));
    let gone = json!([{"keys": "F9", "launcher": "help"}]);
    assert_eq!(edits[0].1.of(gone.clone()), gone);
}

#[test]
fn any_digit_or_function_key_is_the_first_of_a_row_of_several() {
    let keys = |written| desktop_keys::Keys::read(written).unwrap();
    assert_eq!(Given::written(&the("app"), keys("Super+Ctrl+7")), "Super+Ctrl+1");
    assert_eq!(Given::written(&the("app"), keys("Ctrl+F4")), "Ctrl+F1");
    assert_eq!(Given::written(&the("lock"), keys("Super+Ctrl+7")), "Super+Ctrl+7");
}
