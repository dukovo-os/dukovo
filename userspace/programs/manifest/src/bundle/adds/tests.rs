// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `entries` refuses of what an app adds, and the forms it takes.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::{Value, json};

use crate::bundle::{Manifest, from_json, template};

fn read(change: impl FnOnce(&mut Value)) -> Result<Manifest, Vec<String>> {
    let mut manifest: Value =
        serde_json::from_str(&template("org.example.write", "Write", "Example", "MIT"))
            .expect("the template is JSON");
    manifest["permissions"] = json!({"display": {"why": "To show its window", "need": "required"}});
    manifest["entries"] = json!({
        "file_actions": [{"id": "count", "name": "Count words", "types": ["text/*"],
                          "arguments": ["--count"]}],
        "start": {"arguments": ["--hidden"]},
        "search": {"word": "wc", "query": "text.count"},
        "notices": [{"id": "done", "name": "Counting done"}],
        "shortcuts": [{"command": "text.count", "name": "Count words",
                       "keys": "Ctrl+Alt+Shift+C"}],
        "opens": [{"schemes": ["write"]}]
    });
    change(&mut manifest);
    from_json(&format!("{manifest:#}"))
        .map_err(|errors| errors.iter().map(ToString::to_string).collect())
}

#[track_caller]
fn refused(change: impl FnOnce(&mut Value), words: &str) {
    let errors = read(change).expect_err("the manifest is refused");
    assert!(errors.iter().any(|e| e.contains(words)), "{errors:?}");
}

#[test]
fn what_an_app_adds_is_read_with_its_names_in_other_languages() {
    let manifest = read(|m| {
        m["translations"] = json!({"de": {"entries": {
            "file_actions.count": "Wörter zählen", "notices.done": "Fertig gezählt",
            "shortcuts.text.count": "Wörter zählen"}}});
    })
    .expect("every entry is read");
    let entries = manifest.entries.expect("entries");
    assert_eq!(entries.file_actions.len(), 1);
    assert_eq!(entries.shortcuts[0].keys.0, "Ctrl+Alt+Shift+C");
}

#[test]
fn more_than_an_app_adds_is_refused() {
    let many = |field: &str, item: fn(usize) -> Value, count: usize| {
        refused(
            |m| m["entries"][field] = (0..count).map(item).collect(),
            &format!("an app has at most {} {field}", count - 1),
        );
    };
    many("file_actions", |i| json!({"id": format!("a{i}"), "name": "A", "types": ["text/*"]}), 5);
    many("notices", |i| json!({"id": format!("n{i}"), "name": "N"}), 33);
    many("shortcuts", |i| json!({"command": format!("c{i}"), "name": "C", "keys": "Ctrl+A"}), 9);
}

#[test]
fn keys_that_would_take_what_a_person_types_are_refused() {
    for keys in
        ["A", "Shift+A", "Ctrl+", "Ctrl+Ctrl+A", "Ctrl+a", "Ctrl+F25", "Ctrl+F05", "Hyper+A"]
    {
        refused(|m| m["entries"]["shortcuts"][0]["keys"] = json!(keys), "Ctrl, Alt or Super");
    }
    for keys in ["Super+Space", "Ctrl+Print", "Alt+F24", "Ctrl+9"] {
        assert!(read(|m| m["entries"]["shortcuts"][0]["keys"] = json!(keys)).is_ok(), "{keys}");
    }
}

#[test]
fn a_line_may_look_for_entries_of_folders_and_then_needs_no_types() {
    let lines = |folders: Value| {
        move |m: &mut Value| {
            m["entries"]["file_actions"][0]["types"] = json!([]);
            m["entries"]["file_actions"][0]["folders"] = folders.clone();
        }
    };
    assert!(read(lines(json!([".git"]))).is_ok());
    for wrong in [json!([""]), json!(["."]), json!([".."]), json!(["a/b"]), json!(["a\tb"])] {
        refused(lines(wrong), "each one name");
    }
    refused(lines(json!(["a", "b", "c", "d", "e"])), "at most 4 entries");
}

#[test]
fn what_names_nothing_or_stands_twice_is_refused() {
    refused(|m| m["entries"]["search"]["word"] = json!("w"), "at least two characters");
    refused(|m| m["entries"]["start"]["launcher"] = json!("other"), "no launcher is other");
    refused(
        |m| {
            m["permissions"] = json!({});
            m["entries"]["opens"] = json!([]);
        },
        "shows none",
    );
    refused(|m| m["entries"]["file_actions"][0]["types"] = json!([]), "1 to 32 types");
    refused(|m| m["entries"]["file_actions"][0]["types"] = json!(["*/*"]), "*/*");
    refused(
        |m| {
            let twice = m["entries"]["notices"][0].clone();
            m["entries"]["notices"] = json!([twice.clone(), twice]);
        },
        "two notices are done",
    );
    refused(
        |m| m["translations"] = json!({"de": {"entries": {"notices.other": "X"}}}),
        "names no text",
    );
    refused(|m| m["entries"]["widgets"] = json!([]), "widgets");
    refused(|m| m["entries"]["notices"][0]["name"] = json!("a\u{202e}b"), "does not show");
}
