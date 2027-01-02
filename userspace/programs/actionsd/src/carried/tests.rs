// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Arguments a client could write what it read into, and IDs it did not
//! get from the app.

use std::time::Duration;

use dukui_actions_protocol::Touched;
use serde_json::json;

use super::*;
use crate::log::{By, End, InApp, Record, Said, What};
use crate::samples::{NOW, action, app, key, program};
use crate::who::Owner;

/// An app with the one command `it.do`, which takes one argument of each
/// kind and answers with `answers`.
fn it(answers: &Value) -> App {
    let note = json!({"$ref": "#/$defs/note-id"});
    let tag = json!({"$ref": "#/$defs/tag-id"});
    let color = json!({"$ref": "#/$defs/color"});
    let list = |of: &Value| json!({"type": "array", "items": of});
    let few = |of: &Value| json!({"type": "array", "items": of, "maxItems": 8});
    let many: Vec<Value> = (0..100).map(|_| json!({"type": "boolean"})).collect();
    let mut one = action(
        "it.do",
        "command",
        "change",
        &json!({
            "note": note,
            "tag": tag,
            "color": color,
            "on": {"type": "boolean"},
            "word": {"type": "string", "enum": ["up", "down"]},
            "text": {"type": "string"},
            "count": {"type": "integer"},
            "ratio": {"type": "number"},
            "day": {"type": "string", "format": "date"},
            "maybe": {"anyOf": [note, {"type": "null"}]},
            "either": {"anyOf": [note, tag]},
            "or-text": {"anyOf": [note, {"type": "string"}]},
            "notes": list(&note),
            "maybe-notes": list(&json!({"anyOf": [note, {"type": "null"}]})),
            "colors": list(&color),
            "few-colors": few(&color),
            "few-texts": few(&json!({"type": "string"})),
            "few-lists": few(&few(&json!({"type": "boolean"}))),
            "place": {"type": "array", "prefixItems": [note, {"type": "integer"}]},
            "record": {
                "type": "object",
                "properties": {"note": note},
                "required": ["note"],
                "additionalProperties": false,
            },
            "many-ways": {"anyOf": many},
        }),
    );
    one["output_schema"] = json!({
        "type": "object",
        "properties": answers,
        "additionalProperties": false,
        "$defs": one["input_schema"]["$defs"],
    });
    one["output_wrapped"] = answers.get("value").is_some().into();
    app("it", "It", true, &[one])
}

/// A client, the app, and what is known of both.
struct Desk {
    carried: Carried,
    items: Items,
    /// Whether a command may have changed any item of the app.
    in_doubt: bool,
    app: App,
}

impl Desk {
    fn new() -> Desk {
        Desk {
            carried: Carried::default(),
            items: Items::default(),
            in_doubt: false,
            app: it(&json!({})),
        }
    }

    /// With the notes 1, 2 and 3 and the tag 7 handed out to client 1.
    fn handed() -> Desk {
        let mut desk = Desk::new();
        for (kind, id) in [("note-id", "1"), ("note-id", "2"), ("note-id", "3"), ("tag-id", "7")] {
            desk.carried.handed(&program(1).identity, &desk.app.key, kind, id);
        }
        desk
    }

    fn of(&self, client: u64, arguments: Value, now: Now) -> Carries {
        let Value::Object(arguments) = arguments else { panic!("{arguments}") };
        let (who, action) = (program(client).identity, &self.app.actions.list[0]);
        let changes = Changes { items: &self.items, in_doubt: self.in_doubt };
        self.carried.of(&who, &self.app, action, &arguments, changes, now)
    }

    fn carries(&self, client: u64, arguments: Value) -> bool {
        self.of(client, arguments, NOW).data
    }

    /// `client`'s call changed `touched`.
    fn changes(&mut self, client: &str, touched: Touched) {
        self.items.take(&Record {
            at: NOW.wall,
            by: By::Client { name: client.into(), owner: Owner::Terminal, key: String::new() },
            app: Some(InApp { key: self.app.key.clone(), name: self.app.name.clone() }),
            what: What::Call {
                action: "it.do".into(),
                arguments: vec![],
                targets: vec![touched],
                answer: None,
                end: End::Done { undo: None },
                said: Said::AtEnd,
            },
        });
    }
}

fn note(id: &str, before: Option<&str>, after: Option<&str>, changed: bool) -> Touched {
    let [before, after] = [before, after].map(|name| name.map(str::to_owned));
    Touched { kind: "note-id".into(), id: id.into(), before, after, changed }
}

#[test]
fn only_a_yes_or_no_a_declared_word_and_a_handed_out_id_carry_nothing() {
    let desk = Desk::handed();
    for arguments in [
        json!({}),
        json!({"note": "1"}),
        json!({"tag": 7}),
        json!({"color": "red", "word": "up", "on": true}),
        json!({"maybe": null, "on": false}),
        json!({"maybe": "2"}),
        json!({"notes": ["3", "1", "2"]}),
        json!({"notes": []}),
        json!({"few-texts": []}),
        json!({"few-colors": ["red", "red", "blue"]}),
    ] {
        assert!(!desk.carries(1, arguments.clone()), "{arguments}");
    }
    for arguments in [
        json!({"note": "4"}),
        json!({"tag": 8}),
        json!({"text": ""}),
        json!({"count": 1}),
        json!({"ratio": 0.5}),
        json!({"day": "2026-12-22"}),
        json!({"record": {"note": "1"}}),
        json!({"place": ["1", 4]}),
        json!({"few-texts": ["a"]}),
        json!({"notes": ["1", "4"]}),
        json!({"note": "1", "text": "a"}),
    ] {
        assert!(desk.carries(1, arguments.clone()), "{arguments}");
    }
}

#[test]
fn a_long_list_of_ids_carries_data() {
    let mut desk = Desk::handed();
    let ids: Vec<String> = (1..=9).map(|id| id.to_string()).collect();
    for id in &ids {
        desk.carried.handed(&program(1).identity, &desk.app.key, "note-id", id);
    }
    assert!(!desk.carries(1, json!({"notes": ids[..8]})));
    assert!(desk.carries(1, json!({"notes": ids})));
}

#[test]
fn each_id_carries_data_while_it_is_not_known_what_a_command_changed() {
    let mut desk = Desk::handed();
    desk.changes("A client", note("2", Some("Bo"), Some("Bo"), true));
    desk.in_doubt = true;
    assert_eq!(desk.of(1, json!({"note": "1"}), NOW), Carries { data: true, notes: vec![] });
    assert!(!desk.carries(1, json!({"color": "red", "on": true})), "that names no item");
    assert_eq!(desk.of(1, json!({"note": "2"}), NOW).notes.len(), 1, "one that is known");
}

#[test]
fn a_list_that_spells_something_out_carries_data() {
    let desk = Desk::handed();
    for arguments in [
        json!({"notes": ["1", "2", "1", "1"]}),
        json!({"notes": ["1", 1]}),
        json!({"maybe-notes": ["1", null, null]}),
        json!({"colors": ["red"]}),
        json!({"few-colors": vec!["red"; 9]}),
        json!({"few-lists": [[true], [], [true]]}),
    ] {
        assert!(desk.carries(1, arguments.clone()), "{arguments}");
    }
}

#[test]
fn a_value_that_fits_no_schema_or_more_than_one_carries_data() {
    let desk = Desk::handed();
    for arguments in [
        json!({"other": true}),
        json!({"color": "green"}),
        json!({"note": true}),
        json!({"note": {"note": "1"}}),
        json!({"on": "yes"}),
        json!({"or-text": "1"}),
        json!({"either": "1"}),
        json!({"either": "7"}),
        json!({"many-ways": true}),
    ] {
        assert!(desk.carries(1, arguments.clone()), "{arguments}");
    }
}

#[test]
fn an_id_counts_only_as_the_very_one_this_app_handed_this_client() {
    let mut desk = Desk::handed();
    desk.carried.handed(&program(2).identity, &desk.app.key, "note-id", "5");
    desk.carried.handed(&program(1).identity, &key("other"), "note-id", "6");
    for id in ["5", "6", "7", "01", "+1", " 1", "1 ", "-1", "", "1e0"] {
        assert!(desk.carries(1, json!({"note": id})), "{id:?}");
    }
    assert!(!desk.carries(2, json!({"note": "5"})));
    assert!(desk.carries(1, json!({"tag": 7.5})));
    for no_id in ["1".repeat(ID_MOST + 1), "bo@example.org".into(), "-".into()] {
        desk.carried.handed(&program(1).identity, &desk.app.key, "note-id", &no_id);
        assert!(desk.carries(1, json!({"note": no_id})), "{no_id}");
    }
}

#[test]
fn an_id_whose_item_a_client_made_or_changed_carries_what_is_in_it() {
    for (touched, carries) in [
        (note("1", None, Some("bo@example.org"), false), true),
        (note("1", Some("Bo"), Some("Bo"), true), true),
        (note("1", Some("Bo"), Some("Eve"), false), true),
        (note("1", Some("Bo"), Some("Bo"), false), false),
    ] {
        let mut desk = Desk::handed();
        desk.changes("Another client", touched.clone());
        assert_eq!(desk.carries(1, json!({"note": "1"})), carries, "{touched:?}");
        assert!(!desk.carries(1, json!({"note": "2"})));
    }
}

#[test]
fn an_id_carries_data_when_nobody_can_tell_whether_a_client_changed_its_item() {
    let mut desk = Desk::handed();
    for id in 100..=50_100 {
        desk.changes("A client", note(&id.to_string(), None, Some("x"), true));
    }
    let carries = desk.of(1, json!({"note": "1"}), NOW);
    assert_eq!(carries, Carries { data: true, notes: vec![] });
}

#[test]
fn a_card_names_each_item_that_a_client_changed_once() {
    let mut desk = Desk::handed();
    desk.changes("Terminal's client", note("1", None, Some("Accountant"), true));
    let later = NOW.after(Duration::from_mins(3));
    let carries = desk.of(1, json!({"note": "1", "notes": ["2", "1"], "text": "a"}), later);
    let changed =
        Note::Changed { client: "Terminal's client".into(), item: "Accountant".into(), ago: 180 };
    assert_eq!(carries, Carries { data: true, notes: vec![changed] });

    let after_a_month = NOW.after(Duration::from_hours(24 * 31));
    let carries = desk.of(1, json!({"note": "1"}), after_a_month);
    assert_eq!(carries, Carries::default(), "the log goes back 30 days");
}

#[test]
fn a_card_names_a_few_of_the_items_and_the_call_carries_data_all_the_same() {
    let mut desk = Desk::new();
    let ids: Vec<String> = (0..50).map(|id| id.to_string()).collect();
    for id in &ids {
        desk.changes("A client", note(id, None, Some(id), true));
    }
    let carries = desk.of(1, json!({"notes": ids}), NOW);
    assert_eq!((carries.data, carries.notes.len()), (true, NOTES_MOST));
}

#[test]
fn every_id_in_an_answer_is_handed_out_wherever_it_stands() {
    let mut desk = Desk::new();
    let note = json!({"$ref": "#/$defs/note-id"});
    let tag = json!({"$ref": "#/$defs/tag-id"});
    desk.app = it(&json!({
        "first": note,
        "all": {"type": "array", "items": {
            "type": "object",
            "properties": {"id": note, "name": {"type": "string"}, "tag": tag},
            "additionalProperties": false,
        }},
        "maybe": {"anyOf": [note, {"type": "null"}]},
        "or-text": {"anyOf": [note, {"type": "string"}]},
        "pair": {"type": "array", "prefixItems": [note, {"type": "integer"}]},
    }));
    let mut answer = json!({
        "first": "1",
        "all": [{"id": "2", "name": "20", "tag": 7}, {"id": "3", "name": "Plan"}],
        "maybe": "4",
        "or-text": "30",
        "pair": ["5", 40],
    });
    let who = program(1).identity;
    desk.carried.answered(&who, &desk.app, &desk.app.actions.list[0], &answer);
    for id in ["1", "2", "3", "4", "5"] {
        assert!(!desk.carries(1, json!({"note": id})), "{id}");
        assert!(desk.carries(2, json!({"note": id})), "{id}");
    }
    assert!(!desk.carries(1, json!({"tag": 7})));
    for id in ["7", "20", "30", "40"] {
        assert!(desk.carries(1, json!({"note": id})), "{id}: no ID, or one that may be text");
    }

    answer["other"] = "60".into();
    desk.carried.answered(&program(3).identity, &desk.app, &desk.app.actions.list[0], &answer);
    assert!(desk.carries(3, json!({"note": "1"})), "it is no answer by the app's own schema");
}

#[test]
fn an_answer_that_is_no_object_is_read_as_the_app_gave_it() {
    let mut desk = Desk::new();
    let note = json!({"$ref": "#/$defs/note-id"});
    desk.app = it(&json!({"value": {"type": "array", "items": note}}));
    let who = program(1).identity;
    desk.carried.answered(&who, &desk.app, &desk.app.actions.list[0], &json!(["1", "2"]));
    assert!(!desk.carries(1, json!({"notes": ["1", "2"]})));
}

#[test]
fn what_was_handed_out_ends_with_the_grant_the_process_and_the_app() {
    let who = program(1).identity;
    let ends: [&dyn Fn(&mut Carried); 3] = [
        &|carried| carried.taken_back(&who, &key("it")),
        &|carried| carried.ended(1),
        &|carried| carried.removed(&key("it")),
    ];
    for end in ends {
        let mut desk = Desk::handed();
        desk.carried.taken_back(&who, &key("other"));
        desk.carried.taken_back(&program(2).identity, &key("it"));
        desk.carried.ended(2);
        desk.carried.removed(&key("other"));
        assert!(!desk.carries(1, json!({"note": "1"})));
        assert_eq!(desk.carried.count, 4);
        end(&mut desk.carried);
        assert!(desk.carries(1, json!({"note": "1"})));
        assert_eq!(desk.carried.count, 0);
    }
}

#[test]
fn the_oldest_ids_go_when_an_app_hands_out_too_many() {
    let mut desk = Desk::new();
    let who = program(1).identity;
    for id in 0..=HANDED_MOST {
        desk.carried.handed(&who, &desk.app.key, "note-id", &id.to_string());
        // Handing one out again makes no room.
        desk.carried.handed(&who, &desk.app.key, "note-id", &id.to_string());
    }
    assert_eq!(desk.carried.count, HANDED_MOST);
    assert!(desk.carries(1, json!({"note": "0"})));
    for id in ["1", "100000"] {
        assert!(!desk.carries(1, json!({"note": id})), "{id}");
    }
}

#[test]
fn whoever_was_handed_nothing_for_the_longest_makes_room_for_all() {
    let mut desk = Desk::handed();
    let handed = |desk: &mut Desk, client, id| {
        desk.carried.handed(&program(client).identity, &desk.app.key, "note-id", id);
    };
    handed(&mut desk, 2, "1");
    handed(&mut desk, 1, "1");
    desk.carried.count = HANDED_MOST_IN_ALL;
    handed(&mut desk, 3, "1");
    assert!(desk.carries(2, json!({"note": "1"})));
    assert!(!desk.carries(1, json!({"note": "1"})));
    assert!(!desk.carries(3, json!({"note": "1"})));
    assert_eq!(desk.carried.count, 5);
}
