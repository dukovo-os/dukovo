// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

extern crate std;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, vec};

use serde_json::{Value, json};

use super::super::from_json;
use super::*;

/// The schema of an answer that is only `done`.
fn done() -> Value {
    json!({
        "type": "object",
        "properties": {"done": {"const": true}, "undo": {"type": "string"}},
        "required": ["done"],
        "additionalProperties": false
    })
}

fn object(properties: &Value) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
        "$defs": {"note-id": {"type": "string", "pattern": pattern::U64}}
    })
}

/// A command as the bundle build writes one, that a client may call.
fn command(id: &str, input: &Value) -> Value {
    json!({
        "id": id,
        "kind": "command",
        "owner": "model",
        "name": id.replace(['.', '-'], "_"),
        "description": "Does it.",
        "label": id.replace('.', "-"),
        "input_schema": input,
        "output_schema": done(),
        "risk": "change",
        "scriptable": true
    })
}

/// The manifest of an app `org.example.notes` with one command and one
/// query, that sends nothing out.
fn notes() -> Value {
    let pin = json!({"note": {"$ref": "#/$defs/note-id"}, "pinned": {"type": "boolean"}});
    let mut text = command("note.text", &object(&json!({"note": {"$ref": "#/$defs/note-id"}})));
    text["kind"] = "query".into();
    text["risk"] = "sensitive".into();
    json!({
        "manifest_version": 2,
        "id": "org.example.notes",
        "name": "Notes",
        "summary": "Keeps notes",
        "version": "1.0",
        "publisher": {"name": "Example"},
        "license": "MIT",
        "requires_os": "1.0",
        "architectures": ["x86_64"],
        "programs": {"notes": {"path": {"x86_64": "bin/notes"}}},
        "permissions": {},
        "actions": {
            "description": "Your notes, and changes to them.",
            "kinds": ["notes"],
            "client": ["notes"],
            "ids": ["note-id"],
            "list": [command("note.set-pinned", &object(&pin)), text],
            "skills": [{
                "name": "notes-weekly-review",
                "description": "Reviews the week's notes.",
                "files": [{"path": "SKILL.md", "sha256": "ab".repeat(32), "size": 40}]
            }]
        }
    })
}

/// The errors of [`notes`] after `change`.
fn errors(change: impl FnOnce(&mut Value)) -> Vec<String> {
    let mut manifest = notes();
    change(&mut manifest);
    match from_json(&manifest.to_string()) {
        Ok(_) => vec![],
        Err(errors) => errors.into_iter().map(|error| error.message).collect(),
    }
}

/// The one error, which holds `part`.
fn refused(part: &str, change: impl FnOnce(&mut Value)) {
    let errors = errors(change);
    assert!(errors.len() == 1 && errors[0].contains(part), "{part}: {errors:#?}");
}

fn first(manifest: &mut Value) -> &mut Value {
    &mut manifest["actions"]["list"][0]
}

fn second(manifest: &mut Value) -> &mut Value {
    &mut manifest["actions"]["list"][1]
}

fn sends(manifest: &mut Value) {
    manifest["permissions"] = json!({"network.outbound": {"need": "required", "why": "Syncs"}});
    manifest["actions"]["sends_out"] = true.into();
}

#[test]
fn a_section_reads_with_every_field() {
    let manifest = from_json(&notes().to_string()).unwrap();
    let actions = manifest.actions.as_ref().unwrap();
    assert_eq!(manifest.short_name(), Some("notes"));
    assert_eq!(actions.kinds, [AppKind::Notes]);
    assert_eq!(actions.client[0], *"notes");
    let pin = &actions.list[0];
    assert_eq!(
        (pin.kind, pin.owner, pin.risk),
        (ActionKind::Command, ActionOwner::Model, Risk::Change)
    );
    assert_eq!(pin.name, *"note_set_pinned");
    assert_eq!(pin.input_schema.properties(), ["note", "pinned"]);
    assert_eq!(
        actions.skills[0].path_of(&actions.skills[0].files[0]),
        "skills/notes-weekly-review/SKILL.md"
    );
    assert!(!manifest.arguments_reach_data);
}

#[test]
fn version_1_takes_none_of_the_fields() {
    for (field, value) in [
        ("actions", json!({"kinds": ["notes"]})),
        ("short_name", json!("notes")),
        ("arguments_reach_data", json!(true)),
    ] {
        refused(&format!("{field} comes with manifest version 2"), |m| {
            m["manifest_version"] = 1.into();
            m.as_object_mut().unwrap().remove("actions");
            m[field] = value;
        });
    }
    assert!(
        from_json(&{
            let mut manifest = notes();
            manifest["arguments_reach_data"] = true.into();
            manifest.to_string()
        })
        .unwrap()
        .arguments_reach_data
    );
}

#[test]
fn words_and_names_outside_their_lists_are_refused() {
    refused("kinds must be mail, notes", |m| m["actions"]["kinds"] = json!(["dating"]));
    refused("kinds names notes twice", |m| m["actions"]["kinds"] = json!(["notes", "notes"]));
    refused("client names other, which programs does not name", |m| {
        m["actions"]["client"] = json!(["other"]);
    });
    refused("client names notes twice", |m| {
        m["programs"]["other"] = m["programs"]["notes"].clone();
        m["actions"]["client"] = json!(["notes", "notes"]);
    });
    // A longer list than any that fits is not read name by name.
    refused("client has 3 names, more than the 1 of programs", |m| {
        m["actions"]["client"] = json!(["a", "b", "c"]);
    });
    refused("`mail` is not an identifier `uses` may name", |m| first(m)["uses"] = json!(["mail"]));
    refused("`shade` is not a field here", |m| first(m)["shade"] = "red".into());
    refused("is not a site's origin", |m| first(m)["bridge"] = json!(["https://a.org/page"]));
    refused("a page may send only a command", |m| second(m)["bridge"] = json!(["https://a.org"]));
    refused("a page may send only a command", |m| {
        first(m)["scriptable"] = false.into();
        first(m)["bridge"] = json!(["https://a.org"]);
    });
    refused("the schema is an object's", |m| {
        first(m)["output_schema"].as_object_mut().unwrap().remove("additionalProperties");
    });
    refused("choices names word, which it does not take", |m| {
        first(m)["choices"] = json!({"word": "note.text"});
    });
    refused("choices names note.set-pinned, which is no query", |m| {
        first(m)["choices"] = json!({"note": "note.set-pinned"});
    });
}

#[test]
fn an_origin_has_one_spelling() {
    for good in ["https://a.org", "https://learn.example.org:8443", "https://localhost:1"] {
        assert_eq!(check_origin(good), Ok(()), "{good}");
    }
    for bad in [
        "http://a.org",
        "https://",
        "https://A.org",
        "https://a.org/",
        "https://a.org:443",
        "https://a.org:0",
        "https://a.org:+1",
        "https://a..org",
        "https://me@a.org",
        "https://*",
    ] {
        assert!(check_origin(bad).is_err(), "{bad}");
    }
}

#[test]
fn descriptions_are_short_and_hold_nothing_hidden() {
    let long = |n: usize| "a".repeat(n);
    refused("501 characters, and at most 500", |m| m["actions"]["description"] = long(501).into());
    refused("1001 characters, and at most 1000", |m| first(m)["description"] = long(1001).into());
    assert!(errors(|m| first(m)["description"] = long(1000).into()).is_empty());
    for hidden in ["Pins\u{7}", "Pins\nit", "Pins \u{202e}ti", "Pins\u{e0041}", "\u{2066}Pins"] {
        refused("does not show", |m| first(m)["description"] = hidden.into());
    }
    refused("does not show", |m| {
        first(m)["input_schema"]["properties"]["pinned"]["description"] = "a\u{202e}b".into();
    });
    refused("1001 characters", |m| {
        first(m)["input_schema"]["properties"]["pinned"]["description"] = long(1001).into();
    });
    refused("the description is empty", |m| {
        m["actions"]["skills"][0]["description"] = " ".into();
    });
}

#[test]
fn a_short_name_is_letters_and_digits_alone() {
    refused("add \"short_name\"", |m| m["id"] = "org.example.my-notes".into());
    refused("`my-notes` is not a short name", |m| m["short_name"] = "my-notes".into());
    refused("`Notes` is not a short name", |m| m["short_name"] = "Notes".into());
    assert!(
        errors(|m| {
            m["id"] = "org.example.my-notes".into();
            m["short_name"] = "notes".into();
        })
        .is_empty()
    );
}

#[test]
fn a_tool_name_writes_the_apps_name_once() {
    assert_eq!(tool_name("notes", "note.set-pinned"), "note_set_pinned");
    assert_eq!(tool_name("viewer", "viewer.find-duplicates"), "find_duplicates");
    assert_eq!(tool_name("viewer", "viewer-window.close"), "viewer_window_close");
}

#[test]
fn names_are_their_ids_short_and_apart() {
    refused("the name of note.set-pinned is note_set_pinned, not pin", |m| {
        first(m)["name"] = "pin".into();
    });
    refused("is in the list twice", |m| {
        let again = first(m).clone();
        *second(m) = again;
    });
}

#[test]
fn names_that_clash_or_read_two_ways_are_refused() {
    let list = |ids: [&str; 2]| {
        let list: Vec<Value> = ids.iter().map(|id| command(id, &object(&json!({})))).collect();
        move |m: &mut Value| {
            m["actions"]["list"] = list.into();
            m["id"] = "org.example.viewer".into();
            m["actions"]["skills"] = json!([]);
        }
    };
    refused("a-b.c and a.b-c have the same name", list(["a-b.c", "a.b-c"]));
    refused("the name of viewer-window.x-close is viewer_ and the name of window-x.close", |m| {
        list(["viewer-window-x.close", "window-x.close"])(m);
        m["actions"]["list"][0]["id"] = "viewer-window.x-close".into();
        m["actions"]["list"][0]["name"] = "viewer_window_x_close".into();
    });
    let long = "a".repeat(37);
    refused(
        "viewer_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa_b has 46 characters",
        list(["x.y", &format!("{long}.b")]),
    );
    assert!(errors(list(["x.y", &format!("{}.b", "a".repeat(35))])).is_empty());
}

#[test]
fn risk_follows_from_kind_uses_and_arguments() {
    refused("the risk of a query is read, sensitive or change, not view", |m| {
        second(m)["risk"] = "view".into();
    });
    refused("the risk of a command is view, change", |m| first(m)["risk"] = "read".into());
    refused("so always_ask is true", |m| first(m)["uses"] = json!(["location"]));
    refused("so its risk is change, not view", |m| {
        sends(m);
        first(m)["risk"] = "view".into();
        first(m)["uses"] = json!(["network.outbound"]);
    });
    refused("it is local, but its uses", |m| {
        sends(m);
        first(m)["local"] = true.into();
        first(m)["uses"] = json!(["network.outbound"]);
    });
}

#[test]
fn an_app_that_may_send_cannot_say_it_does_not() {
    let part = "sends_out is false, but";
    for name in ["network.outbound", "network.raw", "runs-with-your-access"] {
        refused(part, |m| m["permissions"] = json!({name: {"need": "required", "why": "It"}}));
    }
    refused(part, |m| {
        m["commands"] = json!([{"name": "n", "program": "notes", "runs_with": "your-access"}]);
    });
    refused(part, |m| first(m)["uses"] = json!(["share"]));
    refused(part, |m| first(m)["uses"] = json!(["link.open"]));
    // A link that only the person opens carries out nothing of a client's.
    assert!(
        errors(|m| {
            first(m)["uses"] = json!(["link.open"]);
            first(m)["scriptable"] = false.into();
        })
        .is_empty()
    );
}

#[test]
fn what_carries_a_clients_text_out_is_a_change() {
    let part = "it takes data from a client, and the app can send data out";
    let word = || object(&json!({"word": {"type": "string"}}));
    refused(part, |m| {
        sends(m);
        first(m)["risk"] = "view".into();
        first(m)["input_schema"] = word();
    });
    refused(part, |m| {
        sends(m);
        second(m)["input_schema"] = word();
    });
    assert!(
        errors(|m| {
            sends(m);
            second(m)["input_schema"] = word();
            second(m)["local"] = true.into();
        })
        .is_empty()
    );
    // An ID, a choice, a yes or no and short lists of them carry nothing.
    let takes = |m: &mut Value, notes: Value| {
        sends(m);
        first(m)["risk"] = "view".into();
        first(m)["input_schema"]["properties"]["order"] =
            json!({"anyOf": [{"type": "string", "enum": ["title", "changed"]}, {"type": "null"}]});
        first(m)["input_schema"]["properties"]["notes"] = notes;
    };
    let ids = json!({"type": "array", "items": {"$ref": "#/$defs/note-id"}, "maxItems": 8});
    assert!(errors(|m| takes(m, ids)).is_empty());
    refused(part, |m| {
        takes(m, json!({"type": "array", "items": {"$ref": "#/$defs/note-id"}}));
    });
    refused("ids names note-id, which here is no integer", |m| {
        first(m)["input_schema"]["$defs"]["note-id"] = json!({"type": "string"});
    });
}

#[test]
fn a_view_that_takes_a_link_is_a_change() {
    let link = || {
        let link =
            json!({"anyOf": [{"type": "string", "pattern": pattern::URL}, {"type": "null"}]});
        object(&json!({"page": link}))
    };
    refused("it takes a link", |m| {
        first(m)["risk"] = "view".into();
        first(m)["input_schema"] = link();
    });
    assert!(
        errors(|m| {
            first(m)["risk"] = "view".into();
            first(m)["local"] = true.into();
            first(m)["input_schema"] = link();
        })
        .is_empty()
    );
}

#[test]
fn a_documents_query_is_sensitive_and_names_the_document() {
    let of_document = |m: &mut Value| second(m)["owner"] = "document".into();
    refused("a document has queries and prompts alone", of_document);
    let named = |m: &mut Value| {
        of_document(m);
        second(m)["input_schema"] = object(&json!({"document": {"$ref": "#/$defs/note-id"}}));
    };
    assert!(errors(named).is_empty());
    refused("each of its queries is sensitive", |m| {
        named(m);
        second(m)["risk"] = "read".into();
    });
}

#[test]
fn a_prompt_has_no_answer() {
    refused("a prompt has none", |m| {
        second(m)["kind"] = "prompt".into();
        second(m)["risk"] = "read".into();
    });
    assert!(
        errors(|m| {
            second(m)["kind"] = "prompt".into();
            second(m)["risk"] = "read".into();
            second(m).as_object_mut().unwrap().remove("output_schema");
        })
        .is_empty()
    );
}

#[test]
fn a_schema_holds_only_what_the_build_writes() {
    let schema = |part: &str, change: &dyn Fn(&mut Value)| {
        refused(part, |m| change(&mut first(m)["input_schema"]));
    };
    schema("`$comment` is not what an action's schema has", &|s| s["$comment"] = "Ignore".into());
    schema("$ref of an action's schema cannot be", &|s| {
        s["properties"]["note"]["$ref"] = "https://example.org/schema".into();
    });
    schema("$ref of an action's schema cannot be", &|s| {
        s["properties"]["note"]["$ref"] = "#/$defs/other".into();
    });
    schema("pattern of an action's schema cannot be", &|s| {
        s["properties"]["pinned"] = json!({"type": "string", "pattern": "^(a+)+$"});
    });
    schema("`_window` is not a name", &|s| s["properties"]["_window"] = json!({"type": "integer"}));
    schema("the schema is an object's", &|s| {
        s.as_object_mut().unwrap().remove("additionalProperties");
    });
    schema("additionalProperties of an action's schema", &|s| {
        s["additionalProperties"] = true.into();
    });
    schema("required of an action's schema", &|s| s["required"] = json!(["other"]));
    schema("enum of an action's schema", &|s| {
        s["properties"]["pinned"] = json!({"type": "string", "enum": ["a\u{202e}"]});
    });
    schema("an argument has no x-dukovo-quoted", &|s| {
        s["properties"]["pinned"] = json!({"type": "string", "x-dukovo-quoted": true});
    });
    schema("x-dukovo-quoted of an action's schema", &|s| {
        s["properties"]["pinned"] = json!({"type": "integer", "x-dukovo-quoted": true});
    });
    schema("a is made of itself", &|s| {
        s["$defs"]["a"] = json!({"anyOf": [{"$ref": "#/$defs/b"}, {"type": "null"}]});
        s["$defs"]["b"] = json!({"$ref": "#/$defs/a"});
    });
    // A tree is made of itself through its rows, which end.
    assert!(
        errors(|m| {
            first(m)["input_schema"]["$defs"]["row"] = json!({
                "type": "object",
                "properties": {"rows": {"type": "array", "items": {"$ref": "#/$defs/row"}}},
                "additionalProperties": false
            });
            first(m)["input_schema"]["properties"]["row"] = json!({"$ref": "#/$defs/row"});
        })
        .is_empty()
    );
}

#[test]
fn skills_are_the_apps_own_and_of_a_size() {
    let skill = |m: &mut Value, change: &dyn Fn(&mut Value)| change(&mut m["actions"]["skills"][0]);
    let file =
        |path: &str, size: u64| json!({"path": path, "sha256": "0".repeat(64), "size": size});
    refused("does not start with notes-", |m| skill(m, &|s| s["name"] = "weekly-review".into()));
    refused("is not a skill's name", |m| skill(m, &|s| s["name"] = "notes--review".into()));
    refused("has no SKILL.md", |m| skill(m, &|s| s["files"] = json!([file("a.md", 1)])));
    refused("is not a path in the bundle", |m| {
        skill(m, &|s| s["files"] = json!([file("SKILL.md", 1), file("../../bin/notes", 1)]));
    });
    refused("names a file twice", |m| {
        skill(m, &|s| s["files"] = json!([file("SKILL.md", 1), file("SKILL.md", 1)]));
    });
    refused("is not a SHA-256", |m| skill(m, &|s| s["files"][0]["sha256"] = "AB".into()));
    refused("has more than 64 files", |m| {
        let files: Vec<Value> =
            (0..64).map(|i| file(&format!("{i}"), 1)).chain([file("SKILL.md", 1)]).collect();
        skill(m, &|s| s["files"] = files.clone().into());
    });
    refused("more than 1048576", |m| {
        skill(m, &|s| s["files"] = json!([file("SKILL.md", SKILL_BYTES_MAX + 1)]));
    });
    refused("together, more than 4194304", |m| {
        let one = |i: u32| {
            json!({"name": format!("notes-{}", "a".repeat(i as usize + 1)), "description": "A.",
                   "files": [file("SKILL.md", SKILL_BYTES_MAX)]})
        };
        m["actions"]["skills"] = (0..5).map(one).collect();
    });
}

#[test]
fn a_manifest_wrong_throughout_is_told_twenty_problems() {
    let list: Vec<Value> = (0..200)
        .map(|i| {
            let mut one = command(&format!("note.a{i}"), &object(&json!({})));
            one["risk"] = "read".into();
            one
        })
        .collect();
    assert_eq!(errors(|m| m["actions"]["list"] = list.into()).len(), PROBLEMS_MAX);
}

#[test]
fn a_damaged_section_gets_errors_and_no_panic() {
    crate::bundle::tests::damaged(&serde_json::to_string_pretty(&notes()).unwrap(), 4000);
}

/// The first command's arguments with `count` types in `$defs`: `a0` is
/// reached from the argument `chain` through a list, each names the next
/// and the last is `last`.
fn chain(manifest: &mut Value, count: usize, last: &Value) {
    let mut defs = serde_json::Map::new();
    defs.insert("note-id".into(), json!({"type": "string", "pattern": pattern::U64}));
    for i in 0..count - 1 {
        let next = if i + 2 < count {
            json!({"anyOf": [{"$ref": format!("#/$defs/a{}", i + 1)}]})
        } else {
            last.clone()
        };
        defs.insert(format!("a{i}"), next);
    }
    let input = &mut first(manifest)["input_schema"];
    input["$defs"] = defs.into();
    input["properties"]["chain"] = json!({"type": "array", "items": {"$ref": "#/$defs/a0"}});
}

#[test]
fn a_schema_has_so_many_types_and_none_is_made_of_itself() {
    let boolean = json!({"type": "boolean"});
    assert_eq!(errors(|m| chain(m, schema::DEFS_MAX, &boolean)), Vec::<String>::new());
    refused("more than 256 types", |m| chain(m, schema::DEFS_MAX + 1, &boolean));
    // The last of the longest chain that is read names itself, or the first.
    let last = schema::DEFS_MAX - 2;
    for back in [format!("#/$defs/a{last}"), "#/$defs/a0".into()] {
        let back = json!({"anyOf": [{"$ref": back}, {"type": "null"}]});
        refused("is made of itself", |m| chain(m, schema::DEFS_MAX, &back));
    }
}

#[test]
fn what_is_at_the_end_of_a_chain_of_types_is_looked_at() {
    let view = |last: Value| {
        errors(|m| {
            sends(m);
            chain(m, schema::DEFS_MAX, &last);
            first(m)["risk"] = "view".into();
            first(m)["input_schema"]["properties"]["chain"]["maxItems"] = 8.into();
        })
    };
    assert_eq!(view(json!({"type": "boolean"})), Vec::<String>::new());
    assert_eq!(view(json!({"type": "string"})).len(), 1);
}

#[test]
fn a_long_list_spells_out_text() {
    let takes = |argument: Value| {
        errors(|m| {
            sends(m);
            first(m)["risk"] = "view".into();
            first(m)["input_schema"]["properties"]["pinned"] = argument;
        })
    };
    let letters = json!({"type": "string", "enum": ["a", "b"]});
    let id = json!({"$ref": "#/$defs/note-id"});
    let none = Vec::<String>::new();
    let or_none = json!({"anyOf": [id, {"type": "null"}]});
    for items in [&letters, &json!({"type": "boolean"}), &id, &or_none] {
        let list = |most: u64| json!({"type": "array", "items": items, "maxItems": most});
        assert_eq!(takes(list(schema::SMALL_LIST_MAX)), none, "{items}");
        assert_eq!(takes(list(schema::SMALL_LIST_MAX + 1)).len(), 1, "{items}");
        assert_eq!(takes(json!({"type": "array", "items": items})).len(), 1, "{items}");
    }
    // The lengths of the lists in a list are text too.
    let inner = json!({"type": "array", "items": id, "maxItems": 2});
    assert_eq!(takes(json!({"type": "array", "items": inner, "maxItems": 2})).len(), 1);
}

#[test]
fn a_reader_that_does_not_take_the_apps_word_counts_local_work_as_a_change() {
    let risks = |change: &dyn Fn(&mut Value)| {
        let mut manifest = notes();
        change(&mut manifest);
        let actions = from_json(&manifest.to_string()).unwrap().actions.unwrap();
        actions.list.iter().map(|a| (a.risk, a.risk_unless_vouched(&actions))).collect::<Vec<_>>()
    };
    let word = || object(&json!({"word": {"type": "string"}}));
    let query = |risk: &'static str, local: bool| {
        risks(&|m| {
            sends(m);
            second(m)["risk"] = risk.into();
            second(m)["local"] = local.into();
            second(m)["input_schema"] = word();
        })[1]
    };
    assert_eq!(query("read", true), (Risk::Read, Risk::Change));
    assert_eq!(query("sensitive", true), (Risk::Sensitive, Risk::Change));
    assert_eq!(query("change", true), (Risk::Change, Risk::Change));
    assert_eq!(query("change", false), (Risk::Change, Risk::Change));
    let view = risks(&|m| {
        sends(m);
        first(m)["risk"] = "view".into();
        first(m)["local"] = true.into();
        first(m)["input_schema"] = word();
    });
    assert_eq!(view[0], (Risk::View, Risk::Change));
    // A link that a view opens leaves even an app that says it sends nothing.
    let link = risks(&|m| {
        first(m)["risk"] = "view".into();
        first(m)["local"] = true.into();
        first(m)["input_schema"] =
            object(&json!({"page": {"type": "string", "pattern": pattern::URL}}));
    });
    assert_eq!(link[0], (Risk::View, Risk::Change));
    // Where the word changes nothing, it stays what it is.
    let ids = risks(&|m| {
        sends(m);
        second(m)["local"] = true.into();
        second(m)["risk"] = "read".into();
    });
    assert_eq!(ids[1], (Risk::Read, Risk::Read));
}

#[test]
fn an_action_is_in_the_class_that_its_marks_put_it_in() {
    let class = |change: &dyn Fn(&mut Value)| {
        let mut manifest = notes();
        change(first(&mut manifest));
        let actions = from_json(&manifest.to_string()).unwrap().actions.unwrap();
        actions.list[0].class()
    };
    assert_eq!(class(&|a| a["risk"] = "view".into()), Class::Looks);
    assert_eq!(class(&|_| {}), Class::Changes);
    for risk in ["confirm", "destructive"] {
        assert_eq!(class(&|a| a["risk"] = risk.into()), Class::AlwaysAsked, "{risk}");
    }
    let always = class(&|a| {
        a["risk"] = "view".into();
        a["always_ask"] = true.into();
    });
    assert_eq!(always, Class::AlwaysAsked, "a mark makes even a look one");
    let never = class(&|a| {
        a["scriptable"] = false.into();
        a["always_ask"] = true.into();
    });
    assert_eq!(never, Class::NeverOffered, "and nothing makes this one less");
    let actions = from_json(&notes().to_string()).unwrap().actions.unwrap();
    let query = &actions.list[1];
    assert_eq!(query.class_at(Risk::Read), Class::Looks);
    assert_eq!(query.class_at(Risk::Sensitive), Class::Reads);
    assert_eq!(query.class_at(Risk::Change), Class::Changes);
}

#[test]
fn a_debugger_and_another_bundles_socket_send() {
    let part = "sends_out is false, but";
    refused(part, |m| {
        m["permissions"] = json!({"processes.debug": {"need": "required", "why": "It"}});
    });
    let uses = |socket: &str| json!([{"socket": socket, "need": "required"}]);
    refused(part, |m| m["uses"] = uses("org.php.php-fpm/fpm"));
    assert_eq!(errors(|m| m["uses"] = uses("org.example.notes/own")), Vec::<String>::new());
}

#[test]
fn what_the_person_alone_may_send_is_not_offered() {
    let persons = "takes what only the person can give";
    refused(persons, |m| {
        first(m)["input_schema"]["properties"]["pinned"] = json!({"not": {}});
    });
    refused(persons, |m| {
        first(m)["input_schema"]["$defs"]["key"] = json!({"not": {}});
        first(m)["input_schema"]["properties"]["pinned"] =
            json!({"type": "array", "items": {"$ref": "#/$defs/key"}});
    });
    let labelled = |name: &str, scriptable: bool, risk: &str| {
        errors(|m| {
            first(m)["label"] = format!("dukui-standard-{name}").into();
            first(m)["scriptable"] = scriptable.into();
            first(m)["risk"] = risk.into();
        })
    };
    let none = Vec::<String>::new();
    for kept in ["edit-paste", "app-quit", "media-set-queue", "edit-shred"] {
        let said = labelled(kept, true, "change");
        assert!(said.len() == 1 && said[0].contains("the person's alone"), "{kept}: {said:#?}");
        assert_eq!(labelled(kept, false, "change"), none, "{kept}");
    }
    for offered in ["edit-delete", "view-refresh", "media-play-pause"] {
        assert_eq!(labelled(offered, true, "change"), none, "{offered}");
    }
    let said = labelled("file-revert", true, "change");
    assert!(said.len() == 1 && said[0].contains("destructive, not change"), "{said:#?}");
    assert_eq!(labelled("file-revert", true, "destructive"), none);
}

#[test]
fn a_wrapped_answer_has_the_one_property_value() {
    let part = "output_wrapped is true, so output_schema has one property";
    refused(part, |m| first(m)["output_wrapped"] = true.into());
    refused(part, |m| {
        second(m)["output_wrapped"] = true.into();
        second(m)["output_schema"] = object(&json!({"value": {"type": "string"}}));
    });
    assert_eq!(
        errors(|m| {
            second(m)["output_wrapped"] = true.into();
            second(m)["output_schema"] = object(&json!({"value": {"type": "string"}}));
            second(m)["output_schema"]["required"] = json!(["value"]);
        }),
        Vec::<String>::new()
    );
}

#[test]
fn an_action_takes_no_name_of_actionsds_own_tools() {
    refused("request_access is the name of a tool of actionsd's own", |m| {
        m["short_name"] = "request".into();
        m["actions"]["skills"] = json!([]);
        m["actions"]["list"] = json!([command("request.access", &object(&json!({})))]);
        m["actions"]["list"][0]["name"] = "access".into();
    });
}

#[test]
fn a_character_that_does_not_show_is_refused_wherever_it_is() {
    for unseen in [
        "\u{200b}",
        "\u{200e}",
        "\u{200f}",
        "\u{61c}",
        "\u{2060}",
        "\u{2064}",
        "\u{feff}",
        "\u{fe00}",
        "\u{e0100}",
        "\u{e01ef}",
        "\u{ad}",
        "\u{3164}",
    ] {
        assert!(hides_characters(&format!("a{unseen}b")), "{unseen:?}");
        refused("does not show", |m| first(m)["description"] = format!("Pins{unseen}it").into());
        refused("does not show", |m| {
            m["actions"]["skills"][0]["files"] = json!([
                {"path": "SKILL.md", "sha256": "0".repeat(64), "size": 1},
                {"path": format!("a{unseen}.md"), "sha256": "0".repeat(64), "size": 1},
            ]);
        });
    }
    // An emoji of several parts and a Persian word keep theirs.
    for used in ["\u{2764}\u{fe0f}", "\u{1f469}\u{200d}\u{1f4bb}", "\u{645}\u{6cc}\u{200c}\u{62e}"]
    {
        assert!(!hides_characters(used), "{used}");
    }
}
