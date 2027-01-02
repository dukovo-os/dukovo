// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::Cursor;

use super::*;

/// A manifest as far as a document takes from it, with what it does not.
fn manifest() -> Value {
    json!({
        "format": 2, "id": "org.example.water", "name": "Water", "version": "1.2",
        "entries": {
            "settings": [{"id": "general", "title": "General", "model": "prefs", "rows": [
                {"kind": "number", "id": "goal", "label": "Goal", "min": 1, "max": 20,
                 "step": 1, "default": 8},
                {"kind": "text", "id": "name", "label": "Name", "max": 20, "default": ""},
            ]}],
            "notices": [{"id": "reached", "name": "The day's goal"}],
        },
        "translations": {"de": {
            "summary": "Zählt Gläser",
            "settings": {"general": "Allgemein"},
        }},
        "permissions": {"network.client": {"need": "required"}},
    })
}

fn values() -> Values {
    let its = [("goal", SettingValue::Number(3)), ("name", SettingValue::Text("a\"\\é".into()))];
    let its = its.map(|(key, value)| (key.to_owned(), value));
    BTreeMap::from([("prefs".to_owned(), BTreeMap::from(its))])
}

fn written(manifest: &Value, values: &Values) -> String {
    document(manifest.to_string().as_bytes(), ("org.example.water", 0), values, None).unwrap()
}

#[test]
fn what_an_app_adds_is_read_as_its_manifest_has_it() {
    let text = written(&manifest(), &values());
    let its = Adds::of(&text).unwrap();
    assert_eq!((&*its.id, &*its.name, &*its.version), ("org.example.water", "Water", "1.2"));
    assert_eq!(its.values, values());
    assert_eq!(its.entries.notices.len(), 1);
    assert_eq!(its.pages(&["de"])[0].title.0, "Allgemein");
    assert_eq!(its.pages(&["en"])[0].title.0, "General");
    // What Settings has no use for is not sent.
    assert!(!text.contains("network.client") && !text.contains("Gläser"));
}

#[test]
fn a_value_that_the_row_does_not_take_is_as_one_that_is_not_said() {
    let wrong = |key: &str, value| BTreeMap::from([(key.to_owned(), value)]);
    for its in [
        wrong("goal", SettingValue::Number(21)),
        wrong("goal", SettingValue::Switch(true)),
        wrong("name", SettingValue::Text("\u{202e}".into())),
        wrong("other", SettingValue::Number(3)),
    ] {
        let values = BTreeMap::from([("prefs".to_owned(), its)]);
        assert_eq!(Adds::of(&written(&manifest(), &values)).unwrap().values, Values::new());
    }
}

#[test]
fn an_answer_ends_with_ok_and_is_no_longer_than_its_bounds() {
    let text = written(&manifest(), &Values::new());
    let one = format!("document {}\n{text}", text.len());
    let read = |text: String| read(&mut Cursor::new(text));
    assert_eq!(read(format!("{one}{one}ok 2 apps\n")).unwrap().len(), 2);
    // What a newer bundled says of one app leaves the others.
    assert_eq!(read(format!("document 2\n{{}}{one}ok 2 apps\n")).unwrap().len(), 1);
    assert_eq!(read("error no such app\n".into()).unwrap_err().to_string(), "no such app");
    for wrong in [
        one.clone(),
        format!("document {}\n", DOCUMENT_MAX + 1),
        "document -1\n".into(),
        "document 9\nab".into(),
        "listed\n".into(),
        String::new(),
    ] {
        assert!(read(wrong.clone()).is_err(), "{wrong:.40}");
    }
}

#[test]
fn a_request_for_a_change_names_no_way_out_of_the_apps_file() {
    let line =
        set_request("org.example.water", "prefs", "name", &SettingValue::Text("a\tb".into()));
    let words: Vec<&str> = line.trim_end().split('\t').collect();
    assert_eq!(
        set_words(&words[1..]),
        Ok(["org.example.water", "prefs", "name", "\"a\\tb\""]),
        "a tab in a text is no word's end"
    );
    for words in [
        ["../other", "prefs", "goal", "1"],
        ["org.example.water", "../prefs", "goal", "1"],
        ["org.example.water", "prefs/x", "goal", "1"],
        ["org.example.water", ".dukui", "goal", "1"],
        ["org.example.water", "", "goal", "1"],
        ["org.example.water", "prefs", "a.b", "1"],
        ["org.example.water", "prefs", "a = 1\nb", "1"],
    ] {
        assert!(set_words(&words).is_err(), "{words:?}");
    }
    assert!(set_words(&["org.example.water", "prefs", "goal"]).is_err());
}

#[test]
fn a_press_names_a_button_by_words_and_its_event_by_a_number() {
    let pressed = Pressed {
        id: "org.example.water".into(),
        page: "general".into(),
        row: "log".into(),
        command: "log.open".into(),
        serial: 31,
    };
    let line = press_request(&pressed);
    let words: Vec<&str> = line.trim_end().split('\t').collect();
    assert_eq!((words[0], press_words(&words[1..])), (PRESS, Ok(pressed)));
    for words in [
        ["../water", "general", "log", "log.open", "31"],
        ["org.example.water", "../general", "log", "log.open", "31"],
        ["org.example.water", "general", "", "log.open", "31"],
        ["org.example.water", "general", "log", "log.open --all", "31"],
        ["org.example.water", "general", "log", "Log.Open", "31"],
        ["org.example.water", "general", "log", "log.open", "-1"],
        ["org.example.water", "general", "log", "log.open", ""],
    ] {
        assert!(press_words(&words).is_err(), "{words:?}");
    }
    assert!(press_words(&["org.example.water", "general", "log", "log.open"]).is_err());
}

#[test]
fn an_apps_later_maker_is_in_the_name_that_its_word_is_kept_by() {
    let said = |maker: u32| {
        let manifest = br#"{"name": "Water", "version": "1.0", "entries": {}}"#;
        document(manifest, ("org.example.water", maker), &Values::new(), None).unwrap()
    };
    assert_eq!(Adds::of(&said(0)).unwrap().said_id(), "org.example.water");
    assert_eq!(Adds::of(&said(1)).unwrap().said_id(), "org.example.water~2");
    // Nobody takes an app for one of the first maker because it was not said.
    for wrong in ["-1", "null", "4294967296", "\"1\""] {
        let wrong = said(1).replace("\"maker\":1", &format!("\"maker\":{wrong}"));
        assert!(Adds::of(&wrong).is_err(), "{wrong}");
    }
}
