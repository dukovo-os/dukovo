// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole folders through [`section`]: the design's notes app as it is, a
//! small app for each rule that breaks it, and the tree's own samples.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use manifest::bundle::Manifest;

use super::*;

mod rules;

/// A notes app's folder, with every kind of thing a client may be offered.
const NOTE: &str = r#"format = 1
prefix = "note"
owner = "model"

[commands.delete]
standard = "Delete"
description = "Moves notes to the trash."
args = [{ name = "notes", type = "keys", of = "note-id" }]

[commands.new]
description = "Makes a new, empty note.\n\nIt answers with its ID."
returns = "note-id"

[commands.set-pinned]
icon = "pin"
description = "Pins a note to the top of the list, or unpins it."
args = [{ name = "note", type = "note-id" }, { name = "pinned", type = "bool", description = "Whether it stays at the top." }]
value = "pinned"
shortcut = ["Ctrl+P"]

[commands.set-zoom]
flags = ["view"]
description = "Sets how large the notes are drawn."
args = [{ name = "zoom", type = "f32" }]
value = "zoom"
range = "0.25..=4.0"

[commands.unlock]
description = "Shows the locked notes."
args = [{ name = "value", type = "secret" }]
value = "value"

[internal.loaded]
args = [{ name = "value", type = "native" }]
value = "value"

[queries.notes]
description = "The notes, most recently changed first, without their text."
returns = { type = "list", of = "note-summary" }

[queries.text]
flags = ["sensitive"]
description = "The full text of one note."
args = [{ name = "note", type = "note-id", choices = "notes" }]
returns = "string"

[queries.cache]
flags = ["private"]
description = "What the tests look at."
returns = "u32"

[prompts.summarize-note]
description = "Asks for a short summary of one note and the tasks it holds."
args = [{ name = "note", type = "note-id" }]

[types.note-id]
type = "u64"

[types.note-summary]
fields = [{ name = "id", type = "note-id" }, { name = "title", type = "string" }, { name = "due", type = "option", of = "date" }]
"#;

const SKILL: &str = "---\nname: notes-weekly-review\ndescription: Reviews the week's notes.\n\
                     allowed-tools: notes_note_notes notes_note_text\n---\n\n# Weekly review\n";

/// An app's folder, removed when the test ends.
struct App {
    dir: PathBuf,
    manifest: Value,
    declared: Declared,
}

impl App {
    /// An app `org.example.notes`, version 1.4.0, with `files`, each a path
    /// in its folder and a text.
    fn of(files: &[(&str, &str)]) -> App {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dkv-actions-{}-{made}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut manifest: Value = serde_json::from_str(&manifest::bundle::template(
            "org.example.notes",
            "Notes",
            "E",
            "MIT",
        ))
        .unwrap();
        manifest["manifest_version"] = 2.into();
        manifest["version"] = "1.4.0".into();
        let app = App { dir, manifest, declared: Declared::default() };
        for (path, text) in files {
            app.write(path, text);
        }
        app
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// Writes a test's record of the folder as it is, whose chain began with
    /// `first`. `rest` is the rest of its text.
    fn tested(self, first: &str, rest: &str) -> App {
        let mut files = Vec::new();
        for (name, path) in folder::entries(&self.dir.join(COMMANDS)).unwrap() {
            if path.extension().is_some_and(|extension| extension == "toml") {
                files.push((name, fs::read(path).unwrap()));
            }
        }
        let files: Vec<_> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let folder = digest(&files);
        let text = format!("format = 1\nfolder = \"{folder}\"\nfirst = \"{first}\"\n{rest}");
        self.write("commands/.tests/0123456789abcdef.toml", &text);
        self
    }

    fn permitted(mut self, permission: &str) -> App {
        self.manifest["permissions"][permission] = json!({"need": "required", "why": "It does."});
        self
    }

    fn whole(&self, actions: Option<&Value>) -> Manifest {
        let mut whole = self.manifest.clone();
        if let Some(actions) = actions {
            whole["actions"] = actions.clone();
        }
        manifest::bundle::from_json(&whole.to_string()).expect("the manifest reads")
    }

    /// The section, which the manifest's reader has to take when nothing
    /// is refused.
    fn section(&self) -> Section {
        let section =
            section(&self.dir, &self.whole(None), &self.declared, &[]).expect("the files read");
        self.whole(section.actions.as_ref());
        assert!(!(section.is_refused() && section.actions.is_some()));
        section
    }

    fn said(&self) -> Vec<String> {
        self.section().findings.iter().map(ToString::to_string).collect()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The actions of the notes app, by ID, after `change` of its folder's text.
fn notes(change: impl Fn(&str) -> String, permission: Option<&str>) -> Value {
    let mut app = App::of(&[("commands/note.toml", &change(NOTE))]).tested("note.new", "");
    if let Some(permission) = permission {
        app = app.permitted(permission);
    }
    let section = app.section();
    assert_eq!(section.findings, []);
    let mut actions = section.actions.unwrap();
    let list = std::mem::take(&mut actions["list"]);
    for action in list.as_array().unwrap() {
        actions["list"][action["id"].as_str().unwrap()] = action.clone();
    }
    actions
}

#[test]
fn the_notes_app_offers_each_thing_with_every_field() {
    let actions = notes(str::to_owned, None);
    assert_eq!(actions["sends_out"], false);
    assert_eq!(actions["ids"], json!(["note-id"]));
    let ids: Vec<&str> = actions["list"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        ids,
        [
            "note.delete",
            "note.new",
            "note.notes",
            "note.set-pinned",
            "note.set-zoom",
            "note.summarize-note",
            "note.text",
            "note.unlock",
        ],
        "an internal command and a private query are not among them"
    );
    let note_id = json!({"note-id": {"type": "string", "pattern": "^[0-9]{1,20}$"}});
    assert_eq!(
        actions["list"]["note.set-pinned"],
        json!({
            "id": "note.set-pinned",
            "kind": "command",
            "owner": "model",
            "name": "note_set_pinned",
            "description": "Pins a note to the top of the list, or unpins it.",
            "label": "note-set-pinned",
            "icon": "pin",
            "input_schema": {
                "type": "object",
                "properties": {
                    "note": {"$ref": "#/$defs/note-id"},
                    "pinned": {"type": "boolean", "description": "Whether it stays at the top."},
                },
                "required": ["note", "pinned"],
                "additionalProperties": false,
                "$defs": note_id,
            },
            "output_schema": {
                "type": "object",
                "properties": {"done": {"const": true}, "undo": {"type": "string"}},
                "required": ["done"],
                "additionalProperties": false,
            },
            "risk": "change",
            "scriptable": true,
            "idempotent": true,
        })
    );
}

#[test]
fn an_answer_is_an_object_whatever_the_value_is() {
    let list = &notes(str::to_owned, None)["list"];
    assert_eq!(
        list["note.new"]["output_schema"]["properties"],
        json!({"value": {"$ref": "#/$defs/note-id"}})
    );
    assert_eq!(list["note.new"]["description"], "Makes a new, empty note. It answers with its ID.");
    assert_eq!(list["note.new"]["output_wrapped"], true);
    assert_eq!(list["note.notes"]["output_wrapped"], true);
    assert!(list["note.set-pinned"].get("output_wrapped").is_none(), "done is an object");
    let notes = &list["note.notes"]["output_schema"];
    assert_eq!(
        notes["properties"]["value"],
        json!({"type": "array", "items": {"$ref": "#/$defs/note-summary"}})
    );
    let summary = &notes["$defs"]["note-summary"];
    assert_eq!(summary["required"], json!(["id", "title"]), "an option may be left out");
    assert_eq!(
        summary["properties"]["due"],
        json!({"anyOf": [{"type": "string", "format": "date"}, {"type": "null"}]})
    );
    let record = notes_text_of("returns = \"string\"", "returns = \"note-summary\"");
    assert_eq!(record["properties"]["title"], json!({"type": "string"}), "a record goes as it is");
    let wrapped = |to: &str| {
        let text = |text: &str| text.replace("returns = \"string\"", to);
        notes_text_entry(text).get("output_wrapped").cloned()
    };
    assert_eq!(wrapped("returns = \"note-summary\""), None);
    assert!(list["note.summarize-note"].get("output_schema").is_none());
}

#[test]
fn an_answer_marks_the_words_that_somebody_else_wrote() {
    let quoted = json!({"type": "string", "x-dukovo-quoted": true});
    let alone = notes_text_of("returns = \"string\"", "returns = \"quoted\"");
    assert_eq!(alone["properties"]["value"], quoted, "{alone}");
    let in_a_record = |text: &str| {
        text.replace("returns = \"string\"", "returns = \"note-summary\"")
            .replace("name = \"title\", type = \"string\"", "name = \"title\", type = \"quoted\"")
    };
    let record = notes_text_entry(in_a_record)["output_schema"].clone();
    assert_eq!(record["properties"]["title"], quoted, "{record}");
}

#[test]
fn an_argument_is_never_the_words_of_somebody_else() {
    let said = |changed: &str, to: &str| {
        let text = NOTE.replace(changed, to);
        assert_ne!(text, NOTE);
        App::of(&[("commands/note.toml", &text)]).tested("note.new", "").said().join("\n")
    };
    let zoom = said("name = \"zoom\", type = \"f32\"", "name = \"zoom\", type = \"quoted\"");
    assert!(zoom.contains("`zoom` of the type `quoted`, which only an answer has"), "{zoom}");
}

/// The answer's schema of `note.text` after `from` in the folder's text is
/// `to`.
fn notes_text_of(from: &str, to: &str) -> Value {
    notes(|text| text.replace(from, to), None)["list"]["note.text"]["output_schema"].clone()
}

/// The entry of `note.text` after `change` of the folder's text.
fn notes_text_entry(change: impl Fn(&str) -> String) -> Value {
    notes(change, None)["list"]["note.text"].clone()
}

#[test]
fn a_standard_command_has_dukuis_label_and_icon() {
    let list = &notes(str::to_owned, None)["list"];
    assert_eq!(list["note.delete"]["label"], "dukui-standard-edit-delete");
    assert_eq!(list["note.delete"]["icon"], "edit-delete");
    assert_eq!(list["note.text"]["label"], "note-query-text");
    assert_eq!(list["note.summarize-note"]["label"], "note-prompt-summarize-note");
    let renamed = notes(
        |text| text.replace("value = \"pinned\"", "value = \"pinned\"\nmessage = \"note-pin\""),
        None,
    );
    assert_eq!(renamed["list"]["note.set-pinned"]["label"], "note-pin");
    let source = include_str!("../../../dukui/dukui/src/standard.rs");
    for (name, icon) in offered::STANDARD_ICONS {
        assert!(source.contains(&format!("\"{icon}\"")), "DukUI's {name} has another icon");
        assert!(offered::reserved().group_of(name).is_some(), "{name}");
    }
}

#[test]
fn what_only_a_person_gives_is_listed_and_not_offered() {
    let list = &notes(str::to_owned, None)["list"];
    assert_eq!(list["note.unlock"]["scriptable"], false);
    assert_eq!(list["note.unlock"]["input_schema"]["properties"]["value"], json!({"not": {}}));
    let scriptable = |name: &str| {
        let standard = format!("standard = \"{name}\"");
        notes(|text| text.replace("standard = \"Delete\"", &standard), None)["list"]["note.delete"]
            ["scriptable"]
            .clone()
    };
    for (name, offered) in [
        ("Rename", true),
        ("PlayPause", true),
        ("Paste", false),
        ("Quit", false),
        ("SetQueue", false),
    ] {
        assert_eq!(scriptable(name), offered, "{name}");
    }
    let nested = |text: &str| {
        text.replace("name = \"title\", type = \"string\"", "name = \"title\", type = \"file-ref\"")
            .replace(
                "name = \"zoom\", type = \"f32\"",
                "name = \"zoom\", type = \"list\", of = \"note-summary\"",
            )
            .replace("range = \"0.25..=4.0\"\n", "")
    };
    assert_eq!(notes(nested, None)["list"]["note.set-zoom"]["scriptable"], false);
    let flagged = "[commands.new]\nflags = [\"not-scriptable\"]";
    let new = &notes(|text| text.replace("[commands.new]", flagged), None)["list"]["note.new"];
    assert_eq!(new["scriptable"], false);
}

#[test]
fn risk_follows_the_marks_and_what_can_leave_the_app() {
    let risks = |permission: Option<&str>, from: &str, to: &str| {
        let actions = notes(|text| text.replace(from, to), permission);
        let list = actions["list"].as_object().unwrap().clone();
        list.into_iter().map(|(id, action)| (id, action["risk"].clone())).collect::<Map<_, _>>()
    };
    let alone = risks(None, "", "");
    assert_eq!(
        Value::from(alone),
        json!({
            "note.delete": "change", "note.new": "change", "note.notes": "read",
            "note.set-pinned": "change", "note.set-zoom": "view", "note.summarize-note": "read",
            "note.text": "sensitive", "note.unlock": "change",
        })
    );
    // In an app that sends, a number from a client may be another app's
    // data; an ID is not, and work that is `local` sends nothing.
    let online = risks(Some("network.outbound"), "", "");
    assert_eq!(
        (&online["note.set-zoom"], &online["note.text"]),
        (&json!("change"), &json!("sensitive"))
    );
    let local = risks(Some("network.outbound"), "[\"view\"]", "[\"view\", \"local\"]");
    assert_eq!(local["note.set-zoom"], "view");
    for (flags, risk) in [("destructive", "destructive"), ("confirm", "confirm")] {
        let marked = risks(None, "[\"view\"]", &format!("[\"{flags}\"]"));
        assert_eq!(marked["note.set-zoom"], risk);
    }
    // A view command that sends, and takes nothing that could be data. One
    // that clients may call is also told to be `confirm`.
    let view = "[commands.new]\nflags = [\"view\", \"not-scriptable\"]";
    let sends = format!("{view}\nuses = [\"share\"]");
    assert_eq!(risks(None, "[commands.new]", &sends)["note.new"], "change");
    assert_eq!(risks(None, "[commands.new]", view)["note.new"], "view");
    // A query that takes text, in an app that sends.
    let text = "[queries.notes]\nargs = [{ name = \"word\", type = \"string\" }]";
    let takes = risks(Some("network.outbound"), "[queries.notes]", text);
    assert_eq!(takes["note.notes"], "change");
    assert_eq!(risks(None, "[queries.notes]", text)["note.notes"], "read");
    let reverted = risks(None, "standard = \"Delete\"", "standard = \"Revert\"");
    assert_eq!(reverted["note.delete"], "destructive");
}

#[test]
fn an_internal_commands_work_makes_the_app_one_that_sends() {
    let sends = |uses: &str| {
        let uses = format!("value = \"value\"\nuses = [\"{uses}\"]\n\n[queries.notes]");
        notes(|text| text.replace("value = \"value\"\n\n[queries.notes]", &uses), None)["sends_out"]
            .clone()
    };
    assert_eq!(sends("mail.send"), true);
    assert_eq!(sends("link.open"), false, "nothing a client calls opens one");
    assert_eq!(sends("location"), false);
    let clicked = "[commands.new]\nuses = [\"link.open\"]\nflags = [\"confirm\"]";
    let actions = notes(|text| text.replace("[commands.new]", clicked), None);
    assert_eq!(actions["sends_out"], true);
    assert_eq!(actions["list"]["note.new"]["uses"], json!(["link.open"]));
}

#[test]
fn a_command_that_uses_a_sensor_is_always_asked_about() {
    let uses = "[commands.new]\nuses = [\"device.camera\"]\nflags = [\"long\", \"bridge\"]";
    let new = &notes(|text| text.replace("[commands.new]", uses), None)["list"]["note.new"];
    assert_eq!((&new["always_ask"], &new["long"]), (&json!(true), &json!(true)));
    assert_eq!(new["bridge"], json!([]));
}

#[test]
fn an_arguments_choices_name_their_query_by_its_id() {
    let list = &notes(str::to_owned, None)["list"];
    assert_eq!(list["note.text"]["choices"], json!({"note": "note.notes"}));
}

#[test]
fn a_documents_queries_are_sensitive_and_name_the_document() {
    let markdown = r#"prefix = "markdown"
owner = "document"

[queries.source]
description = "The text as it is written."
args = [{ name = "document", type = "document-id" }]
returns = "string"
"#;
    let app = App::of(&[("commands/markdown.toml", markdown)]).tested("start", "");
    let section = app.section();
    assert_eq!(section.findings, []);
    let actions = section.actions.unwrap();
    assert_eq!(actions["ids"], json!(["document-id"]));
    let source = &actions["list"][0];
    assert_eq!((&source["owner"], &source["risk"]), (&json!("document"), &json!("sensitive")));
}

#[test]
fn skills_are_listed_with_what_their_files_are() {
    let app = App::of(&[
        ("commands/note.toml", NOTE),
        ("skills/notes-weekly-review/SKILL.md", SKILL),
        ("skills/notes-weekly-review/scripts/list.py", "print()\n"),
    ])
    .tested("note.new", "");
    let section = app.section();
    assert_eq!(section.findings, []);
    let skills = &section.actions.unwrap()["skills"];
    assert_eq!(skills[0]["name"], "notes-weekly-review");
    assert_eq!(skills[0]["description"], "Reviews the week's notes.");
    assert_eq!(skills[0]["files"][0]["path"], "SKILL.md");
    assert_eq!(
        skills[0]["files"][1],
        json!({
            "path": "scripts/list.py",
            "sha256": "d8594fa1268ecabc62af7c9e2449b8c46db0f426cd9aad384c67efe59e582b3e",
            "size": 8,
        })
    );
}

#[test]
fn an_app_with_nothing_for_clients_has_no_section() {
    let mut app = App::of(&[]);
    let section = app.section();
    assert_eq!((section.actions, section.findings), (None, vec![]));
    app.declared.client = vec!["notes".into()];
    assert_eq!(app.section().actions, Some(json!({"client": ["notes"], "sends_out": false})));
}

#[test]
fn a_commands_folder_without_a_file_was_not_tested_either() {
    let app = App::of(&[]);
    fs::create_dir(app.dir.join(COMMANDS)).unwrap();
    let section = app.section();
    assert_eq!(section.actions, None);
    let rules: Vec<_> = section.findings.iter().map(|finding| finding.rule).collect();
    assert_eq!(rules, ["tests-not-run"]);
}

#[test]
fn an_app_with_commands_and_no_file_of_them_is_warned_with_what_to_run() {
    let app = App::of(&[("src/main.rs", "#[derive(Default, Commands)]\nenum C {}\n")]);
    // A clone holds no empty folder, so the folder's absence counts too.
    for made in [false, true] {
        if made {
            fs::create_dir(app.dir.join(COMMANDS)).unwrap();
        }
        let section = app.section();
        let rules: Vec<_> = section.findings.iter().map(|finding| finding.rule).collect();
        assert_eq!(rules, ["commands-not-recorded"]);
        assert!(section.findings[0].to_string().contains("Run `dukovo test`"));
    }
    // With a file the sources are not looked at.
    app.write("commands/note.toml", "format = 1\nprefix = \"note\"\n");
    let rules: Vec<_> = app.section().findings.iter().map(|finding| finding.rule).collect();
    assert_eq!(rules, ["tests-not-run"]);
}

#[test]
fn a_release_may_add_and_a_major_version_may_take_away() {
    let before = |version: &str, text: &str| {
        App::of(&[
            ("commands/note.toml", text),
            ("commands/.released/note.toml", NOTE),
            ("commands/.released/version", version),
        ])
        .tested("note.new", "")
        .said()
    };
    let more = NOTE
        .replace(
            "name = \"pinned\", type = \"bool\"",
            "name = \"pinned\", type = \"option\", of = \"bool\"",
        )
        .replace(
            "of = \"note-id\" }]",
            "of = \"note-id\" }, { name = \"at\", type = \"option\", of = \"date\" }]",
        )
        .replace("0.25..=4.0", "0.25..=8.0")
        .replace("note-id", "page-id");
    assert_eq!(before("1.3.0", &more), Vec::<String>::new());
    let less = NOTE.replace("[commands.set-pinned]", "[commands.pin]");
    assert_eq!(before("1.3.0", &less).len(), 1);
    assert_eq!(before("0.9.0", &less), Vec::<String>::new());
    assert!(compare::breaking_allowed("0.3.1", "0.4.0"));
    assert!(!compare::breaking_allowed("0.3.1", "0.3.2"));
}

#[test]
fn what_the_app_declares_is_held_to_the_same_limits() {
    let mut app = App::of(&[]);
    app.declared.description = Some("a".repeat(501));
    assert!(app.said()[0].contains("description of 501 characters, and 500 fit"));
    app.declared = Declared { kinds: vec!["dating".into()], ..Declared::default() };
    let said = app.said();
    assert!(said[0].starts_with("error[kind-unknown]: org.example.notes says"), "{said:#?}");
    app.declared.kinds = vec!["notes".into(), "tasks".into()];
    assert_eq!(app.section().actions.unwrap()["kinds"], json!(["notes", "tasks"]));
}

#[test]
fn an_app_whose_id_gives_no_short_name_says_one() {
    let mut app = App::of(&[("commands/note.toml", NOTE)]).tested("note.new", "");
    app.manifest["id"] = "org.example.my-notes".into();
    let said = app.said();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("error[short-name]: "), "{said:#?}");
    app.manifest["short_name"] = "mynotes".into();
    assert_eq!(app.said(), Vec::<String>::new());
}

#[test]
fn a_name_that_reads_two_ways_is_refused() {
    let one = "format = 1\nprefix = \"notes-page\"\n\n[commands.close]\n";
    let other = "format = 1\nprefix = \"page\"\n\n[commands.close]\n";
    let app = App::of(&[("commands/notes-page.toml", one), ("commands/page.toml", other)]);
    let said = app.tested("start", "").said();
    assert_eq!(said.len(), 1);
    assert!(
        said[0].starts_with(
            "error[name-read-two-ways]: notes-page.close is `notes_page_close` to a client, \
             which is also page.close with the app's short name `notes` in front"
        ),
        "{said:#?}"
    );
}

#[test]
fn an_action_with_the_name_of_a_tool_of_actionsds_own_is_refused() {
    let folder = "format = 1\nprefix = \"request\"\n\n[commands.access]\n";
    let mut app = App::of(&[("commands/request.toml", folder)]).tested("start", "");
    app.manifest["short_name"] = "request".into();
    let said = app.said();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].starts_with(
            "error[name-shared]: request.access is `request_access` to a client, which is the \
             name of a tool of actionsd's own"
        ),
        "{said:#?}"
    );
}

#[test]
fn a_skills_file_with_a_hidden_character_in_its_name_is_refused() {
    let app = App::of(&[
        ("commands/note.toml", NOTE),
        ("skills/notes-weekly-review/SKILL.md", SKILL),
        ("skills/notes-weekly-review/a\u{202e}dm.txt", "Hi"),
    ])
    .tested("note.new", "");
    let said = app.said();
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].starts_with(
            "error[skill-characters]: skills/notes-weekly-review has a file whose name"
        ) && said[0].contains("`a\\u{202e}dm.txt`"),
        "{said:#?}"
    );
}

#[test]
fn a_librarys_commands_are_the_apps_and_share_its_prefixes() {
    let app = App::of(&[
        ("commands/note.toml", NOTE),
        ("chat/commands/chat.toml", "prefix = \"chat\"\n\n[commands.reply]\n"),
    ])
    .tested("note.new", "");
    let with = |dir: PathBuf| {
        let libraries = [("acme-chat", dir.as_path())];
        section(&app.dir, &app.whole(None), &app.declared, &libraries).unwrap()
    };
    let list = with(app.dir.join("chat")).actions.unwrap()["list"].clone();
    assert_eq!(list[0]["id"], "chat.reply");
    let twice = with(app.dir.clone()).findings;
    assert_eq!(twice[0].rule, "prefix-twice");
    assert!(twice[0].message.contains("have the prefix `note`"));
}

#[test]
fn skills_too_big_together_are_refused() {
    let app = App::of(&[("commands/note.toml", NOTE)]).tested("note.new", "");
    for i in 0..5 {
        let head = format!("---\nname: notes-a{i}\ndescription: Reviews.\n---\n");
        app.write(&format!("skills/notes-a{i}/SKILL.md"), &head);
        app.write(&format!("skills/notes-a{i}/data"), &"a".repeat((1 << 20) - 100));
    }
    let said = app.said();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("error[skills-too-big]: "), "{said:#?}");
}

#[test]
fn a_skill_with_a_link_is_refused() {
    let app =
        App::of(&[("commands/note.toml", NOTE), ("skills/notes-weekly-review/SKILL.md", SKILL)])
            .tested("note.new", "");
    let link = app.dir.join("skills/notes-weekly-review/hosts");
    std::os::unix::fs::symlink("/etc/hosts", link).unwrap();
    assert!(app.said()[0].contains("a skill has no links"));
}

/// The digest and the record of one folder, which DukUI's test tools make
/// the same (dukui-commands(5), TEST RECORDS).
#[test]
fn the_digest_of_a_folder_is_the_one_the_page_gives() {
    let files: [(&str, &[u8]); 2] = [("b.toml", b"two\n"), ("a.toml", b"one\n")];
    // printf 'a.toml\0004\0one\nb.toml\0004\0two\n' | sha256sum
    assert_eq!(digest(&files), "7f514b0a07b357285af74c6992d16685cc7f2f7c44bc5ba1f8686c3dd4c695c3");
}

/// The example of manifest.json(5) is of a notes app, and reads.
#[test]
fn the_pages_example_reads() {
    let page = include_str!("../../../../../docs/man/manifest.json.5.scd");
    let (_, example) = page.split_once("```\n\"actions\": ").unwrap();
    let (example, _) = example.split_once("\n```").unwrap();
    let whole = App::of(&[]).whole(Some(&serde_json::from_str(example).unwrap()));
    let actions = whole.actions.unwrap();
    assert_eq!((actions.list.len(), actions.skills.len()), (1, 1));
}

/// The apps of the tree and the one `dukui new` writes build with nothing
/// said of them. Their tests may not have run on this machine.
#[test]
fn the_trees_own_apps_are_clean() {
    let programs = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    for (folder, count) in [("dukui/dukui-gallery", 30), ("fuzz", 5)] {
        let app = App::of(&[]);
        let dir = Path::new(programs).join(folder);
        let section = section(&dir, &app.whole(None), &app.declared, &[]).unwrap();
        app.whole(section.actions.as_ref());
        let said: Vec<_> = section.findings.iter().filter(|f| f.rule != "tests-not-run").collect();
        assert!(said.is_empty(), "{folder}: {said:#?}");
        let list = section.actions.unwrap()["list"].as_array().unwrap().len();
        assert!(list >= count, "{folder} offers {list} actions");
    }
    let counter = include_str!("../../../dukui/dukui/commands/counter.toml");
    let app = App::of(&[("commands/counter.toml", counter)]).tested("counter.increment", "");
    assert_eq!(app.said(), Vec::<String>::new());
}

/// A group of settings as DukUI writes one, with `stored` after it.
fn settings(stored: &str) -> String {
    format!(
        "format = 1\nprefix = \"prefs\"\nowner = \"model\"\n\n\
         [commands.wrap-lines]\nargs = [{{ name = \"value\", type = \"bool\" }}]\n\n\
         [commands.size]\nargs = [{{ name = \"value\", type = \"points\" }}]\nrange = \"8..=72\"\n\n\
         [commands.zoom]\nargs = [{{ name = \"value\", type = \"f32\" }}]\nrange = \"0.25..=4.0\"\n\n\
         [commands.sorted]\nid = \"sorted\"\nmessage = \"prefs-order\"\n\
         args = [{{ name = \"value\", type = \"note-order\" }}]\n\n\
         [commands.seen]\nargs = [{{ name = \"value\", type = \"u64\" }}]\n\n\
         [commands.sign-in]\nglobal-shortcut = \"Ctrl+Alt+S\"\n\n\
         [types.points]\ntype = \"u16\"\n\n\
         [types.note-order]\nvariants = [\"changed\", \"title\"]\n\n{stored}"
    )
}

const STORED: &str = "[stored.look]\nversion = 2\n\
     defaults = { order = \"title\", seen = \"7\", size = 12, wrap-lines = true, zoom = 1.0 }\n";

#[test]
fn the_folder_says_what_each_setting_can_be_and_is_at_first() {
    let app = App::of(&[("commands/prefs.toml", &settings(STORED))]);
    let kept = kept::kept(&app.dir).unwrap();
    let model = &kept.models["look"];
    assert_eq!((model.version, model.checked), (2, false));
    let value = |key: &str| model.settings[key].value.clone();
    assert_eq!(value("wrap-lines"), Ok(kept::KeptValue::Switch(true)));
    let size = kept::KeptValue::Number { ends: (8.0, 72.0), default: 12.0, whole: true };
    assert_eq!(value("size"), Ok(size));
    let zoom = kept::KeptValue::Number { ends: (0.25, 4.0), default: 1.0, whole: false };
    assert_eq!(value("zoom"), Ok(zoom));
    let choices = [("changed", "note-order-changed"), ("title", "note-order-title")]
        .map(|(id, message)| (id.to_owned(), message.to_owned()));
    let order = kept::KeptValue::Choice { choices: choices.into(), default: "title".into() };
    assert_eq!(value("order"), Ok(order), "a command with an ID of its own sets it");
    assert!(value("seen").unwrap_err().contains("64 bits"));
    assert_eq!(model.settings["order"].message, "prefs-order");
    assert_eq!(kept.everywhere, [("prefs.sign-in".to_owned(), "Ctrl+Alt+S".to_owned())]);
    assert!(kept.commands["prefs.size"].has_arguments);
    assert!(!kept.commands["prefs.sign-in"].has_arguments);
    // The rest of the build reads the folder as it did.
    assert!(!app.section().is_refused());
}

#[test]
fn a_range_of_names_and_a_folder_that_does_not_read_are_said() {
    let named = settings(STORED).replace("8..=72", "8..=LARGEST");
    let app = App::of(&[("commands/prefs.toml", &named)]);
    let kept = kept::kept(&app.dir).unwrap();
    let why = kept.models["look"].settings["size"].value.clone().unwrap_err();
    assert!(why.contains("LARGEST"), "{why}");

    app.write("commands/prefs.toml", "prefix = ");
    assert!(kept::kept(&app.dir).unwrap_err().contains("commands/prefs.toml does not read"));
}
