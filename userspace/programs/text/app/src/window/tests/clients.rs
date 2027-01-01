// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What AI clients can do with the documents that are open, asked for as a
//! client asks: through the service for them, with a card for the person
//! (drawing 08).

use dukui::testing::{Answer, CallResult, TestCall, json};

use super::*;

pub(super) const COLORS: &str = "{\n  \"name\": \"evening\",\n  \"colors\": {\n    \"window\": \"#1B2D47\",\n    \"accent\": \"#6FB6F5\",\n    \"accent-strong\": \"#2F6FB5\",\n    \"text\": \"#E8F1FC\"\n  },\n  \"buttons\": {\n    \"edge\": \"accent\",\n    \"radius\": 4.0\n  }\n}\n";

/// A computer on which clients reach what is not in a file called
/// `private`.
pub(super) fn shared() -> System {
    System { reached: |path| !path.to_string_lossy().contains("private"), ..System::of_computer() }
}

/// The editor with a file `name` that holds `text`, once clients could be
/// told of it.
pub(super) fn shared_file(name: &str, text: &str) -> (TestApp, TestFolder, TestFile) {
    let mut app = editor_on(shared());
    let folder = app.test_folder();
    let file = folder.file(name, text);
    open(&mut app, &file);
    app.settle();
    (app, folder, file)
}

fn ends(app: &mut TestApp, call: &TestCall) -> CallResult {
    let begun = Instant::now();
    while !call.is_done() {
        assert!(begun.elapsed() < PATIENCE, "the call does not end, with {:?} shown", app.card());
        app.settle();
        thread::sleep(Duration::from_millis(2));
    }
    call.result()
}

/// What the client gets for `action`, which the person allows on each card.
fn allow(app: &mut TestApp, action: &str, with: serde_json::Value) -> CallResult {
    let call = app.mcp_call(action, with);
    if app.card().is_some() {
        app.answer_card(Answer::Allow);
    }
    ends(app, &call)
}

/// The documents that the client is told of.
fn documents(app: &mut TestApp) -> Vec<serde_json::Value> {
    let told = allow(app, "text.documents", json!({}));
    assert!(told.is_ok(), "{}", told.text());
    let told = told.structured().unwrap();
    told.as_array().unwrap_or_else(|| panic!("{told}")).clone()
}

/// Has the client change the two colors of the text, which the person
/// allows.
pub(super) fn change_colors(app: &mut TestApp) {
    let document = documents(app).remove(0);
    let changed = allow(app, "text.replace", colors(&document));
    assert!(changed.is_ok(), "{}", changed.text());
}

/// What the client says to change the two colors of `document`.
fn colors(document: &serde_json::Value) -> serde_json::Value {
    json!({
        "document": document["document"],
        "version": document["version"],
        "passages": [
            { "old": "#6FB6F5", "new": "#F5A66F" },
            { "old": "#2F6FB5", "new": "#B5622F" },
        ],
    })
}

/// `text` without the marks around what is put in it.
fn plain(text: &str) -> String {
    text.replace(['\u{2068}', '\u{2069}'], "")
}

#[test]
fn a_client_reads_what_is_open_once_the_person_said_yes() {
    let (mut app, _folder, _file) = shared_file("colors.json", COLORS);
    let call = app.mcp_call("text.documents", json!({}));
    assert_eq!(plain(&app.card().unwrap().text), "which documents are open");
    app.answer_card(Answer::Deny);
    assert!(ends(&mut app, &call).is_error());

    let all = documents(&mut app);
    let [document] = &all[..] else { panic!("{all:?}") };
    assert_eq!(document["name"], json!("colors.json"));
    assert_eq!((&document["kind"], &document["saved"]), (&json!("json"), &json!(true)));
    assert_eq!(document["lines"], json!(14));

    let with = json!({ "document": document["document"], "from": 4, "lines": 2 });
    let call = app.mcp_call("text.read", with);
    assert_eq!(
        plain(&app.card().unwrap().text),
        "the text of colors.json, from line 4 on\nLines: 2"
    );
    app.answer_card(Answer::Allow);
    let read = ends(&mut app, &call);
    let read = read.structured().unwrap();
    assert_eq!(read["text"], json!("    \"window\": \"#1B2D47\",\n    \"accent\": \"#6FB6F5\",\n"));
    assert_eq!((&read["from"], &read["next"]), (&json!(4), &json!(6)));

    let with = json!({ "document": document["document"], "words": "ACCENT" });
    let found = allow(&mut app, "text.find-words", with);
    let found = found.structured().unwrap();
    assert_eq!(found["of"], json!(3));
    assert_eq!(found["lines"][2]["line"], json!(10));
}

#[test]
fn a_change_is_asked_about_with_its_lines_and_is_one_step_that_names_the_client() {
    let (mut app, _folder, _file) = shared_file("colors.json", COLORS);
    let document = documents(&mut app).remove(0);
    let call = app.mcp_call("text.replace", colors(&document));
    let card = "Change colors.json\n\
                Lines: − 5     \"accent\": \"#6FB6F5\",\n\
                − 6     \"accent-strong\": \"#2F6FB5\",\n\
                + 5     \"accent\": \"#F5A66F\",\n\
                + 6     \"accent-strong\": \"#B5622F\",\n";
    assert_eq!(plain(&app.card().unwrap().text), card);
    app.answer_card(Answer::Allow);
    let changed = ends(&mut app, &call);
    assert!(changed.is_ok(), "{}", changed.text());
    assert_eq!(changed.structured().unwrap()["lines"], json!(2));
    assert!(text(&mut app).contains("\"accent-strong\": \"#B5622F\""));
    app.expect(Role::Label, "Test’s client changed 2 lines");
    app.expect(Role::Label, "Not saved");

    // The version that it read is no longer the text.
    let late = allow(&mut app, "text.replace", colors(&document));
    assert!(late.is_error() && late.text().contains("Read it again"), "{}", late.text());

    app.click(Role::PopupButton, "Edit");
    app.expect(Role::MenuItem, "Undo Change passages, by Test");
    app.press("Escape");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), COLORS);
    app.expect_none(Role::Label, "Test’s client changed 2 lines");
}

#[test]
fn a_passage_that_is_not_there_changes_nothing_and_asks_nobody() {
    let (mut app, _folder, _file) = shared_file("colors.json", COLORS);
    let document = documents(&mut app).remove(0);
    let mut with = colors(&document);
    with["passages"][1]["old"] = json!("#000000");
    let call = app.mcp_call("text.replace", with);
    assert!(app.card().is_none());
    let refused = ends(&mut app, &call);
    assert!(plain(refused.text()).contains("Passage 2 is not in the text"), "{}", refused.text());
    assert_eq!(text(&mut app), COLORS);
}

#[test]
fn a_private_file_is_not_told_of_until_the_person_lets_clients_use_it() {
    let (mut app, _folder, _file) = shared_file("private.toml", "a = 1\n");
    assert!(documents(&mut app).is_empty());
    app.run(EditorCommand::LetClients(true));
    assert_eq!(documents(&mut app).len(), 1);
    app.run(EditorCommand::LetClients(false));
    assert!(documents(&mut app).is_empty());
}

#[test]
fn a_file_of_secrets_stays_closed_whatever_the_person_allows() {
    for (name, holds) in
        [(".env", "TOKEN=1\n"), ("key.txt", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n")]
    {
        let (mut app, _folder, _file) = shared_file(name, holds);
        app.click(Role::PopupButton, "File");
        assert!(!app.find(Role::CheckMenuItem, "Let AI clients use this file").is_enabled());
        app.press("Escape");
        assert!(documents(&mut app).is_empty(), "{name}");
    }
}

#[test]
fn a_text_in_which_a_key_is_pasted_is_closed_from_then_on() {
    let (mut app, _folder, _file) = shared_file("notes.txt", "");
    let document = documents(&mut app).remove(0);
    app.type_text("-----BEGIN PRIVATE KEY-----");
    let with = json!({ "document": document["document"] });
    let read = allow(&mut app, "text.read", with);
    assert!(read.is_error() && read.text().contains("No document"), "{}", read.text());
    assert!(documents(&mut app).is_empty());
}

#[test]
fn a_save_is_asked_about_each_time_whatever_the_person_relaxed() {
    let (mut app, _folder, file) = shared_file("colors.json", COLORS);
    let document = documents(&mut app).remove(0);
    let save = json!({ "document": document["document"] });
    app.relax_for_client("Test", "text.save-file");
    change_colors(&mut app);
    let call = app.mcp_call("text.save-file", save.clone());
    assert_eq!(plain(&app.card().unwrap().text), "Save colors.json");
    app.answer_card(Answer::Allow);
    let saved = ends(&mut app, &call);
    assert!(saved.is_ok(), "{}", saved.text());
    is_saved(&mut app);
    assert!(fs::read_to_string(file.path()).unwrap().contains("#F5A66F"));
    app.expect_none(Role::Label, "Test’s client changed 2 lines");
}

#[test]
fn a_file_of_the_system_s_is_saved_by_the_person_alone() {
    let (mut app, _folder, _file) = super::system::sshd_config(dukui::FileSaving::AsAdministrator);
    app.run(EditorCommand::LetClients(true));
    let document = documents(&mut app).remove(0);
    let save = json!({ "document": document["document"] });
    let refused = allow(&mut app, "text.save-file", save);
    assert!(refused.is_error() && refused.text().contains("Only the person"), "{}", refused.text());
}

#[test]
fn a_client_opens_a_new_document_and_shows_a_line_of_one() {
    let (mut app, _folder, _file) = shared_file("colors.json", COLORS);
    let document = documents(&mut app).remove(0);
    let with = json!({ "document": document["document"], "line": 9 });
    let shown = allow(&mut app, "text.go-to-line", with);
    assert!(shown.is_ok(), "{}", shown.text());
    assert_eq!(app.find(Role::Button, "Go to line…").value(), "Ln 9, Col 1");

    let windows = app.windows();
    let made = allow(&mut app, "text.create", json!({ "text": "# Trip\n", "kind": "markdown" }));
    assert!(made.is_ok(), "{}", made.text());
    app.settle();
    assert_eq!(app.windows(), windows + 1);
    let made = &made.structured().unwrap()["document"];
    let all = documents(&mut app);
    let made = all.iter().find(|document| document["document"] == *made).unwrap();
    assert_eq!((&made["name"], &made["kind"]), (&json!(null), &json!("markdown")));
}

#[test]
fn mistakes_are_told_with_their_lines() {
    let (mut app, _folder, _file) = shared_file("a.json", "{\n  \"a\": nope\n}\n");
    super::checking::checked(&mut app, "1 mistake");
    let document = documents(&mut app).remove(0);
    let with = json!({ "document": document["document"] });
    let told = allow(&mut app, "text.mistakes", with);
    let told = told.structured().unwrap();
    assert_eq!(told["version"], document["version"]);
    assert_eq!(
        (&told["found"][0]["line"], &told["found"][0]["mistake"]),
        (&json!(2), &json!(true))
    );
}

#[test]
fn a_link_to_a_file_of_secrets_is_as_closed_as_the_file() {
    let mut app = editor_on(shared());
    let folder = app.test_folder();
    folder.file(".env", "TOKEN=1\n");
    let link = folder.file("notes.txt", "");
    fs::remove_file(link.path()).unwrap();
    std::os::unix::fs::symlink(folder.path().join(".env"), link.path()).unwrap();
    open(&mut app, &link);
    app.settle();
    assert!(documents(&mut app).is_empty());
}

#[test]
fn a_file_that_gets_a_private_name_while_it_is_open_is_told_of_no_more() {
    let (mut app, folder, file) = shared_file("notes.txt", "{}\n");
    assert_eq!(documents(&mut app).len(), 1);
    fs::rename(file.path(), folder.path().join("private.json")).unwrap();
    wait_for(&mut app, "its new name", |app| app.window(0).title() == "private.json");
    app.settle();
    app.expect(Role::PopupButton, "JSON");
    assert!(documents(&mut app).is_empty());
}

#[test]
fn a_client_hears_that_a_file_that_is_gone_was_not_saved() {
    for is_known in [false, true] {
        let (mut app, _folder, file) = shared_file("colors.json", COLORS);
        let document = documents(&mut app).remove(0);
        change_colors(&mut app);
        fs::remove_file(file.path()).unwrap();
        if is_known {
            wait_for(&mut app, "the file is gone", |app| app.has(Role::Button, "Save it again"));
        }
        let saved = allow(&mut app, "text.save-file", json!({ "document": document["document"] }));
        assert!(saved.is_error() && saved.text().contains("not all"), "{}", saved.text());
        assert!(!file.path().exists());
    }
}

#[test]
fn a_client_hears_that_another_program_changed_the_file_too() {
    for is_known in [false, true] {
        let (mut app, _folder, file) = shared_file("colors.json", COLORS);
        let document = documents(&mut app).remove(0);
        change_colors(&mut app);
        fs::write(file.path(), "{}\n").unwrap();
        if is_known {
            wait_for(&mut app, "another's change", |app| app.has(Role::Button, "Keep mine"));
        }
        let saved = allow(&mut app, "text.save-file", json!({ "document": document["document"] }));
        assert!(saved.is_error() && saved.text().contains("Another program"), "{}", saved.text());
        assert_eq!(fs::read_to_string(file.path()).unwrap(), "{}\n");
    }
}
