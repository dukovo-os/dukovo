// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's rules, on signed bundles in memory.

use dkv::minisign::SecretKey;
use dkv::sums;
use manifest::bundle::actions::Risk;
use mcp::resource::Body;
use serde_json::{Value, json};

use super::address::Address;
use super::testing::{Folders, command, key, manifest, object, query};
use super::{From, Prefixes, Source, folded, languages, read_file, skill, tool};

/// Notes, with a command, a query of one note and a query of them all.
fn notes(id: &str) -> Value {
    let note = json!({"note": {"$ref": "#/$defs/note-id"}});
    let list =
        vec![command("note.set-pinned"), query("note.text", note), query("note.notes", json!({}))];
    let mut manifest = manifest(id, "Notes", list);
    manifest["actions"]["kinds"] = json!(["notes"]);
    manifest
}

/// Notes of the sealed image, which needs no signature.
fn sealed(folders: &mut Folders, id: &str, files: &[(&str, &str)]) -> Source {
    let mut source = folders.install(&notes(id), files);
    let folder = format!("/system/resources/actions/apps/{id}");
    for path in [dkv::MANIFEST, sums::LIST].into_iter().chain(files.iter().map(|(path, _)| *path)) {
        let file = folders.0.remove(&(source.folder.clone(), path.into())).unwrap();
        folders.0.insert((folder.clone(), path.into()), file);
    }
    source.folder = folder;
    source.from = From::Sealed;
    source.key = String::new();
    source
}

#[test]
fn an_app_is_read_from_what_its_key_signed() {
    let mut folders = Folders::default();
    let source = folders.install(&notes("org.example.notes"), &[]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    assert_eq!(
        (app.name.as_str(), app.short.as_str(), app.version.as_str()),
        ("Notes", "notes", "1.0")
    );
    assert!(catalog.problems().is_empty());
}

#[test]
fn a_folder_that_does_not_hold_what_was_installed_offers_nothing() {
    let mut folders = Folders::default();
    let source = folders.install(&notes("org.example.notes"), &[]);
    let refused = |folders: &Folders, source: Source, part: &str| {
        let catalog = folders.read(std::slice::from_ref(&source), &[]);
        assert!(catalog.app(&key(&source)).is_none());
        assert!(catalog.problems()[0].contains(part), "{part}: {:?}", catalog.problems());
    };
    let other = SecretKey::generate(&[9; 40]).unwrap().public().encoded();
    refused(&folders, Source { key: other, ..source.clone() }, "another key");
    refused(&folders, Source { version: "2.0".into(), ..source.clone() }, "another app or version");
    refused(&folders, Source { id: "org.example.mail".into(), ..source.clone() }, "another app");
    let elsewhere = [
        source.folder.as_str(),
        "/system/live/authd/run/1000/notes",
        "/system/resources/actions/apps/../../../live/notes",
    ];
    for folder in elsewhere {
        let sealed = Source { from: From::Sealed, folder: folder.into(), ..source.clone() };
        refused(&folders, sealed, "sealed image");
    }
    let changed = folders.0.get_mut(&(source.folder.clone(), dkv::MANIFEST.into())).unwrap();
    changed.push(b' ');
    refused(&folders, source, "changed since it was signed");
}

#[test]
fn an_app_of_the_system_is_called_as_its_translations_say() {
    let mut folders = Folders::default();
    let words = ("i18n/en-US/main.ftl", "note-set-pinned = Pin a note\n");
    let source = sealed(&mut folders, "org.dukovo.notes", &[words]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    assert!(catalog.problems().is_empty(), "{:?}", catalog.problems());
    assert_eq!(catalog.texts(&key(&source)).title("note.set-pinned"), Some("Pin a note"));
}

#[test]
fn an_app_of_the_system_is_called_in_the_persons_language_and_else_in_english() {
    let mut folders = Folders::default();
    let files = [
        ("i18n/en-US/main.ftl", "note-set-pinned = Pin a note\n"),
        ("i18n/de/main.ftl", "note-set-pinned = Notiz anheften\n"),
    ];
    let source = sealed(&mut folders, "org.dukovo.notes", &files);
    for (language, title) in [("de", "Notiz anheften"), ("fr", "Pin a note")] {
        let catalog = folders.read(std::slice::from_ref(&source), &[language]);
        assert_eq!(catalog.texts(&key(&source)).title("note.set-pinned"), Some(title));
    }
}

#[test]
fn a_broken_list_of_the_image_offers_nothing_and_a_changed_translation_says_nothing() {
    let words = ("i18n/en-US/main.ftl", "note-set-pinned = Pin a note\n");
    let read = |change: &dyn Fn(&mut Folders, &str)| {
        let mut folders = Folders::default();
        let source = sealed(&mut folders, "org.dukovo.notes", &[words]);
        change(&mut folders, &source.folder);
        let catalog = folders.read(std::slice::from_ref(&source), &[]);
        assert_eq!(catalog.problems().len(), 1, "{:?}", catalog.problems());
        let title = catalog.texts(&key(&source)).title("note.set-pinned").map(str::to_owned);
        (catalog.app(&key(&source)).is_some(), title)
    };
    let at = |folder: &str, path: &str| (folder.to_owned(), path.to_owned());
    let list = |folder: &str| at(folder, sums::LIST);
    assert_eq!(read(&|folders, its| drop(folders.0.remove(&list(its)))), (false, None));
    assert_eq!(read(&|folders, its| drop(folders.0.insert(list(its), b"?".into()))), (false, None));
    let changed = |folders: &mut Folders, its: &str| {
        folders.0.insert(at(its, words.0), b"note-set-pinned = Delete a note\n".into());
    };
    assert_eq!(read(&changed), (true, None));
}

#[test]
fn an_app_that_runs_from_its_developers_folder_is_read_under_its_own_id() {
    let mut folders = Folders::default();
    let source = folders.install(&notes("org.example.notes"), &[]);
    let read = |id: &str| {
        let source = Source { id: id.into(), ..source.clone() };
        let catalog = folders.read(std::slice::from_ref(&source), &[]);
        catalog.app(&key(&source)).map(|app| (app.key.id.clone(), app.name.clone()))
    };
    let own = "org.example.notes.dev";
    // Whoever is asked about it sees that it is not the installed one.
    assert_eq!(read(own), Some((own.into(), "Notes (developing)".into())));
    // The ID of another app is not taken for it, nor one twice marked.
    for id in ["org.example.mail.dev", "org.example.notes.dev.dev", "org.example.mail"] {
        assert_eq!(read(id), None, "{id}");
    }
}

#[test]
fn a_manifest_that_says_less_than_it_does_is_refused_and_said() {
    let mut folders = Folders::default();
    let mut bad = notes("org.example.notes");
    bad["actions"]["list"][0]["uses"] = json!(["network.outbound"]);
    let source = folders.install(&bad, &[]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    assert!(catalog.app(&key(&source)).is_none());
    assert!(catalog.problems()[0].starts_with("org.example.notes: "));
}

#[test]
fn only_a_checked_apps_word_that_it_is_local_counts() {
    let mut folders = Folders::default();
    let mut local = notes("org.example.notes");
    local["permissions"] = json!({"network.outbound": {"need": "required", "why": "Syncs"}});
    local["actions"]["sends_out"] = true.into();
    let mut title = command("note.show");
    title["risk"] = "view".into();
    title["local"] = true.into();
    title["input_schema"] = object(json!({"title": {"type": "string"}}));
    local["actions"]["list"] = json!([title]);
    let mut source = folders.install(&local, &[]);
    for (from, risk) in [(From::Dukovo, Risk::View), (From::Other, Risk::Change)] {
        source.from = from;
        let catalog = folders.read(std::slice::from_ref(&source), &[]);
        let app = catalog.app(&key(&source)).unwrap();
        assert_eq!(app.risk(&app.actions.list[0]), risk);
    }
}

const GERMAN: &str = "app-name = Notizblöcke\nnote-set-pinned = Anheften\n";
const ENGLISH: &str = "app-name = Notes\n\
    note-set-pinned = Pin { $title }\n    .title = Pin Note\n\
    note-text = Text of a Note\n\
    note-summarize = Summarize\n    .description = Sums a note up.\n";

fn worded() -> Value {
    let mut manifest = notes("org.example.notes");
    let mut prompt = query("note.summarize", json!({"note": {"type": "string"}}));
    prompt["kind"] = "prompt".into();
    prompt.as_object_mut().unwrap().remove("output_schema");
    let mut delete = command("note.delete");
    delete["label"] = "dukui-standard-edit-delete".into();
    let list = manifest["actions"]["list"].as_array_mut().unwrap();
    list.extend([prompt, delete]);
    manifest
}

#[test]
fn names_and_titles_are_in_the_persons_language_where_the_app_has_it() {
    let mut folders = Folders::default();
    let files = [("i18n/de/app.ftl", GERMAN), ("i18n/en-US/app.ftl", ENGLISH)];
    let source = folders.install(&worded(), &files);
    let read = |languages: &[&str]| folders.read(std::slice::from_ref(&source), languages);
    let german = read(&["de-DE"]);
    let texts = german.texts(&key(&source));
    assert_eq!(german.app(&key(&source)).unwrap().name, "Notizblöcke");
    assert_eq!(texts.title("note.set-pinned"), Some("Anheften"));
    assert_eq!(texts.title("note.text"), Some("Text of a Note"), "falls back to English");
    let english = read(&["fr"]);
    let texts = english.texts(&key(&source));
    assert_eq!(texts.title("note.set-pinned"), Some("Pin Note"), "a label with arguments");
    assert_eq!(texts.title("note.delete"), Some("Delete"), "a standard command");
    assert_eq!(texts.description("note.summarize"), Some("Sums a note up."));
}

#[test]
fn a_translation_that_was_changed_or_nests_too_deep_is_left_out() {
    let mut folders = Folders::default();
    let deep = format!("a = {}", "{".repeat(100_000));
    let files = [("i18n/de/app.ftl", GERMAN), ("i18n/en-US/app.ftl", deep.as_str())];
    let source = folders.install(&notes("org.example.notes"), &files);
    let german = (source.folder.clone(), "i18n/de/app.ftl".to_owned());
    folders.0.insert(german, b"app-name = Other\n".to_vec());
    let catalog = folders.read(std::slice::from_ref(&source), &["de"]);
    assert_eq!(catalog.app(&key(&source)).unwrap().name, "Notes");
    let problems = catalog.problems().join("\n");
    assert!(problems.contains("changed since") && problems.contains("nest deeper"), "{problems}");
}

#[test]
fn an_app_is_found_by_any_name_of_it_or_its_kind() {
    let mut folders = Folders::default();
    let source = folders.install(&notes("org.example.notes"), &[("i18n/de/app.ftl", GERMAN)]);
    let catalog = folders.read(&[source], &[]);
    for words in ["Notes", "  NOTES ", "notizblocke", "Notizblöcke"] {
        assert_eq!(catalog.matching(words).len(), 1, "{words}");
    }
    for words in ["", "note", "mail", &"notes ".repeat(100)] {
        assert!(catalog.matching(words).is_empty(), "{words}");
    }
    assert!(catalog.system().is_empty());
    assert_eq!(folded("  Éléphant\t ROUGE "), "elephant rouge");
}

#[test]
fn a_system_app_keeps_its_name_and_others_get_a_suffix() {
    let mut folders = Folders::default();
    let system = sealed(&mut folders, "org.dukovo.notes", &[]);
    let installed = folders.install(&notes("org.example.notes"), &[]);
    let catalog = folders.read(&[system.clone(), installed.clone()], &[]);
    assert_eq!(catalog.system().len(), 1);
    let prefixes = Prefixes::of(&catalog, &[key(&installed), key(&system)]);
    assert_eq!(prefixes.prefix(&key(&system)), Some("notes"));
    let suffixed = prefixes.prefix(&key(&installed)).unwrap();
    assert_eq!(suffixed.len(), "notes".len() + 1, "{suffixed}");
    // The suffix does not depend on the system app's grant.
    let alone = Prefixes::of(&catalog, &[key(&installed)]);
    assert_eq!(alone.prefix(&key(&installed)), Some(suffixed));
}

#[test]
fn of_two_installed_apps_of_one_name_the_later_grant_gets_the_suffix() {
    let mut folders = Folders::default();
    let one = folders.install(&notes("org.example.notes"), &[]);
    let two = folders.install(&notes("net.example.notes"), &[]);
    let catalog = folders.read(&[one.clone(), two.clone()], &[]);
    for (first, second) in [(&one, &two), (&two, &one)] {
        let prefixes = Prefixes::of(&catalog, &[key(first), key(second)]);
        assert_eq!(prefixes.prefix(&key(first)), Some("notes"));
        assert!(prefixes.prefix(&key(second)).unwrap().len() > "notes".len());
    }
    let alone = Prefixes::of(&catalog, &[key(&two)]);
    assert_eq!(alone.prefix(&key(&two)), Some("notes"));
}

#[test]
fn a_name_that_would_read_two_ways_or_run_long_is_not_given() {
    let mut folders = Folders::default();
    let mut hidden = command("note.hidden");
    hidden["scriptable"] = false.into();
    let list = vec![command("note.set-pinned-everywhere"), hidden, command("note.new")];
    let source = folders.install(&manifest("org.example.abc", "Long", list), &[]);
    let mut catalog = folders.read(std::slice::from_ref(&source), &[]);
    // A short name and suffix so long that only the shortest action fits.
    let app = &mut catalog.apps.get_mut(&key(&source)).unwrap().0;
    app.short = "a".repeat(30);
    let app = app.clone();
    let prefixes = Prefixes::of(&catalog, &[key(&source)]);
    assert_eq!(prefixes.tool(&app.key, &app.actions.list[0]), "", "over 48 characters");
    assert_eq!(prefixes.tool(&app.key, &app.actions.list[1]), "", "not for clients");
    let kept = format!("{}_note_new", app.short);
    assert_eq!(prefixes.tool(&app.key, &app.actions.list[2]), kept);
}

#[test]
fn a_name_that_is_one_of_the_services_own_gets_a_suffix() {
    let mut folders = Folders::default();
    let list = vec![command("note.access")];
    let source = folders.install(&manifest("org.example.abc", "Abc", list), &[]);
    let mut catalog = folders.read(std::slice::from_ref(&source), &[]);
    // No manifest the build takes has such a name; one read here might.
    let app = &mut catalog.apps.get_mut(&key(&source)).unwrap().0;
    app.short = "request".into();
    app.actions.list[0].name.0 = "access".into();
    let prefixes = Prefixes::of(&catalog, &[key(&source)]);
    assert_eq!(prefixes.prefix(&key(&source)).unwrap().len(), "request".len() + 1);
}

#[test]
fn a_call_names_an_action_by_tool_id_or_name() {
    let mut folders = Folders::default();
    let source = folders.install(&notes("org.example.notes"), &[]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let prefixes = Prefixes::of(&catalog, &[key(&source)]);
    let found = prefixes.by_tool("notes_note_text").unwrap();
    assert_eq!((found.0, found.1.0.as_str()), (&key(&source), "note.text"));
    for name in ["notes_note_text", "note.text", "note_text"] {
        assert_eq!(prefixes.by_name("notes", name), Some(found), "{name}");
    }
    assert_eq!(prefixes.by_name("mail", "note.text"), None);
    assert_eq!(prefixes.by_name("notes", "note.gone"), None);
}

#[test]
fn tools_say_what_they_do_and_come_in_the_order_of_their_ids() {
    let mut folders = Folders::default();
    let mut manifest = notes("org.example.notes");
    let mut add = command("note.add");
    add["owner"] = "component".into();
    add["risk"] = "destructive".into();
    add["input_schema"] = object(json!({"to": {"type": "string", "description": "Where."}}));
    add["choices"] = json!({"to": "note.notes"});
    manifest["actions"]["list"].as_array_mut().unwrap().push(add);
    let source = folders.install(&manifest, &[]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    let prefixes = Prefixes::of(&catalog, &[key(&source)]);
    let tools = tool::tools(app, catalog.texts(&app.key), &prefixes);
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["notes_note_add", "notes_note_notes", "notes_note_set_pinned", "notes_note_text"]
    );
    let add = &tools[0];
    assert!(add.annotations.destructive && !add.annotations.read_only);
    assert_eq!(
        add.input["properties"]["to"]["description"],
        "Where. Values from `notes_note_notes`."
    );
    assert_eq!(add.input["properties"]["_window"]["type"], "integer");
    assert_eq!(add.input["properties"]["_target"]["type"], "string");
    assert!(tools[1].annotations.read_only);
    assert!(tools[2].input["properties"].get("_window").is_none(), "a model's tool");
}

#[test]
fn model_queries_of_nothing_or_one_id_are_resources() {
    let mut folders = Folders::default();
    let mut manifest = notes("org.example.notes");
    let find = query("note.find", json!({"text": {"type": "string"}}));
    manifest["actions"]["list"].as_array_mut().unwrap().push(find);
    let source = folders.install(&manifest, &[]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    let texts = catalog.texts(&app.key);
    let resources = tool::resources(app, texts, "notes");
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0].uri, "dukovo://notes/note.notes");
    let templates = tool::templates(app, texts, "notes");
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0].uri_template, "dukovo://notes/note.text/{note}");
}

#[test]
fn a_prompt_has_its_arguments_and_the_words_of_its_label() {
    let mut folders = Folders::default();
    let source = folders.install(&worded(), &[("i18n/en-US/app.ftl", ENGLISH)]);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    let prefixes = Prefixes::of(&catalog, &[key(&source)]);
    let prompts = tool::prompts(app, catalog.texts(&app.key), &prefixes);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].name, "notes_note_summarize");
    assert_eq!(prompts[0].title.as_deref(), Some("Summarize"));
    assert_eq!(prompts[0].description.as_deref(), Some("Sums a note up."));
    assert_eq!(prompts[0].arguments[0].name, "note");
}

#[test]
fn an_address_reads_back_as_it_was_written() {
    let address = Address {
        prefix: "notes".into(),
        query: manifest::bundle::actions::ActionId("task.due".into()),
        id: Some("a/b é".into()),
        arguments: vec![("by".into(), "2026-12-08".into()), ("q".into(), "a&b=c?".into())],
    };
    let text = address.to_string();
    assert_eq!(text, "dukovo://notes/task.due/a%2Fb%20%C3%A9?by=2026-12-08&q=a%26b%3Dc%3F");
    assert_eq!(Address::parse(&text), Ok(address));
    for bad in [
        "file://notes/note.text",
        "dukovo://notes",
        "dukovo://No/note.text",
        "dukovo://notes/note",
        "dukovo://notes/note.text/",
        "dukovo://notes/note.text/1/2",
        "dukovo://notes/note.text/%g0",
        "dukovo://notes/note.text/%ff",
        "dukovo://notes/note.text?a",
        "dukovo://notes/note.text?a=1&a=2",
    ] {
        assert!(Address::parse(bad).is_err(), "{bad}");
    }
}

const HEAD: &str = "---\nname: notes-weekly\ndescription: Reviews the week.\n\
    metadata:\n  author: Example\nallowed-tools: notes_note_notes\n---\n\nUse it.\n";

/// Notes of an installed app, with a skill whose `SKILL.md` is `head`.
fn skilled(folders: &mut Folders, head: &str) -> Source {
    let mut manifest = notes("org.example.notes");
    let listed = |path: &str, text: &str| {
        let sha256 = dkv::sums::hex(&dkv::sums::sha256(text.as_bytes()));
        json!({"path": path, "sha256": sha256, "size": text.len()})
    };
    manifest["actions"]["skills"] = json!([{
        "name": "notes-weekly",
        "description": "Reviews the week.",
        "files": [listed("SKILL.md", head), listed("list.txt", "one\n")]
    }]);
    let files = [("skills/notes-weekly/SKILL.md", head), ("skills/notes-weekly/list.txt", "one\n")];
    folders.install(&manifest, &files)
}

fn text_of(body: Body) -> String {
    match body {
        Body::Text(text) => text,
        Body::Blob(_) => panic!("text"),
    }
}

#[test]
fn a_skill_is_served_under_the_clients_prefix_with_digests_of_what_is_served() {
    let mut folders = Folders::default();
    let source = skilled(&mut folders, HEAD);
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    let open = folders.open();
    for (prefix, served) in [
        ("notes", HEAD.to_owned()),
        ("notes4k", HEAD.replace("notes-", "notes4k-").replace("notes_", "notes4k_")),
    ] {
        let listed = skill::list(app, prefix, &open);
        let uri = format!("skill://{prefix}/{prefix}-weekly/SKILL.md");
        assert_eq!(listed[0].uri, uri);
        assert_eq!(listed[0].frontmatter["name"], format!("{prefix}-weekly"));
        assert_eq!(listed[0].frontmatter["metadata"]["author"], "Example");
        assert_eq!(listed[0].files[0].digest, mcp::skills::digest(served.as_bytes()));
        assert_eq!(listed[0].files[0].size, served.len() as u64);
        assert_eq!(text_of(skill::file(app, prefix, &uri, &open).unwrap().body), served);
    }
    let other = "skill://notes/notes-weekly/list.txt";
    assert_eq!(text_of(skill::file(app, "notes", other, &open).unwrap().body), "one\n");
    for gone in ["skill://notes/notes-weekly/no.txt", "skill://mail/notes-weekly/list.txt"] {
        assert!(skill::file(app, "notes", gone, &open).is_err(), "{gone}");
    }
}

#[test]
fn a_skill_file_that_was_changed_or_a_tool_of_another_app_is_not_served() {
    let mut folders = Folders::default();
    let source = skilled(&mut folders, &HEAD.replace("notes_note_notes", "Bash"));
    let catalog = folders.read(std::slice::from_ref(&source), &[]);
    let app = catalog.app(&key(&source)).unwrap();
    assert!(skill::list(app, "notes", &folders.open()).is_empty());
    let path = (source.folder.clone(), "skills/notes-weekly/list.txt".to_owned());
    folders.0.insert(path, b"two\n".to_vec());
    let uri = "skill://notes/notes-weekly/list.txt";
    let error = skill::file(app, "notes", uri, &folders.open()).unwrap_err();
    assert!(error.contains("changed"), "{error}");
}

#[test]
fn a_file_is_read_through_no_link_and_no_further_than_asked() {
    let root = std::env::temp_dir().join(format!("actionsd-read-{}", std::process::id()));
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/file"), "12345").unwrap();
    std::os::unix::fs::symlink("sub", root.join("link")).unwrap();
    let folder = root.to_str().unwrap();
    assert_eq!(read_file(folder, "sub/file", 5).unwrap(), b"12345");
    assert!(read_file(folder, "sub/file", 4).is_err());
    assert!(read_file(folder, "link/file", 5).is_err());
    assert!(read_file(folder, "../file", 5).is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_app_with_no_actions_is_known_by_its_name_alone() {
    let mut folders = Folders::default();
    let mut plain = manifest("org.example.editor", "Editor", Vec::new());
    plain.as_object_mut().unwrap().remove("actions");
    plain["translations"] = json!({"de": {"name": "Bearbeiter"}});
    let editor = folders.install(&plain, &[("i18n/de/editor.ftl", "app-name = Anders")]);
    let notes = folders.install(&notes("org.example.notes"), &[]);
    let catalog = folders.read(&[editor.clone(), notes.clone()], &["de"]);
    assert_eq!(catalog.name(&key(&editor)), Some("Bearbeiter"));
    assert_eq!(catalog.name(&key(&notes)), Some("Notes"));
    assert!(catalog.app(&key(&editor)).is_none());
    assert_eq!(catalog.apps().count(), 1);
    assert!(catalog.problems().is_empty(), "{:?}", catalog.problems());
    // A name is taken from what was signed, as all else is.
    let changed = (editor.folder.clone(), dkv::MANIFEST.to_string());
    folders.0.insert(changed, plain.to_string().replace("Editor", "Terminal").into_bytes());
    assert_eq!(folders.read(std::slice::from_ref(&editor), &[]).name(&key(&editor)), None);
}

#[test]
fn the_languages_of_the_environment_are_read_in_their_order() {
    assert_eq!(languages("de-AT:en-US"), ["de-AT", "en-US"]);
    assert_eq!(languages(":de::"), ["de"]);
    assert_eq!(languages(""), [""; 0]);
}
