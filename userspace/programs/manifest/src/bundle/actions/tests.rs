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
    refused("client names notes twice", |m| m["actions"]["client"] = json!(["notes", "notes"]));
    refused("`mail` is not an identifier `uses` may name", |m| first(m)["uses"] = json!(["mail"]));
    refused("`shade` is not a field here", |m| first(m)["shade"] = "red".into());
    refused("is not a site's origin", |m| first(m)["bridge"] = json!(["https://a.org/page"]));
    refused("a page may send only a command", |m| second(m)["bridge"] = json!(["https://a.org"]));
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
    // An ID, a choice, a yes or no and lists of them carry nothing.
    assert!(errors(|m| {
        sends(m);
        first(m)["risk"] = "view".into();
        first(m)["input_schema"]["properties"]["order"] =
            json!({"anyOf": [{"type": "string", "enum": ["title", "changed"]}, {"type": "null"}]});
        first(m)["input_schema"]["properties"]["notes"] =
            json!({"type": "array", "items": {"$ref": "#/$defs/note-id"}});
    })
    .is_empty());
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
