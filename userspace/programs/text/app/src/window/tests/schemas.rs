// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file is held to: a schema the person chose, or one it names.

use super::*;

pub(super) const SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "$schema": {},
    "port": { "type": "integer", "description": "Where the shop listens." },
    "name": { "type": "string" }
  }
}"#;

fn stands(app: &mut TestApp, says: &str) {
    wait_for(app, says, |app| {
        app.advance(Duration::from_millis(400));
        let name = "List of what is wrong";
        app.has(Role::Button, name) && app.find(Role::Button, name).value() == says
    });
}

#[test]
fn a_file_is_held_to_the_schema_that_the_person_chooses_until_they_leave_it() {
    let (mut app, folder, _file) = editor_of("shop.toml", "port = \"8080\"\n");
    stands(&mut app, "No mistakes");
    let schema = folder.file("shop.json", SCHEMA);
    app.run(EditorCommand::ChooseSchema);
    app.answer_file_chooser([schema.path()]);
    stands(&mut app, "1 mistake");
    app.expect(Role::PopupButton, "TOML: shop.json");
    app.run(EditorCommand::FindSchema);
    stands(&mut app, "No mistakes");
    app.expect(Role::PopupButton, "TOML");
}

#[test]
fn a_file_is_held_to_the_schema_beside_it_that_it_names() {
    let mut app = editor();
    let folder = app.test_folder();
    folder.file("shop.json", SCHEMA);
    let file = folder.file("web.json", "{\"$schema\": \"./shop.json\", \"nane\": \"web\"}\n");
    open(&mut app, &file);
    stands(&mut app, "1 mistake");
    app.expect(Role::PopupButton, "JSON: shop.json");
}

#[test]
fn a_schema_on_the_web_is_said_and_not_fetched() {
    let address = "https://example.org/shop.json";
    let (mut app, _folder, _file) =
        editor_of("web.json", format!("{{\"$schema\": \"{address}\"}}\n"));
    wait_for(&mut app, "the bar", |app| app.has(Role::Button, "Copy address"));
    app.expect(Role::Status, "This names a schema on the web. Not fetched.");
    app.click(Role::Button, "Copy address");
    assert_eq!(app.clipboard(), Some(dukui::clipboard::ClipboardData::text(address)));
}

#[test]
fn a_schema_that_cannot_be_used_says_why() {
    let mut app = editor();
    let folder = app.test_folder();
    folder.file("shop.json", "{");
    open(&mut app, &folder.file("web.json", "{\"$schema\": \"shop.json\"}\n"));
    let words = "This schema cannot be read, since it is not written as JSON.";
    wait_for(&mut app, words, |app| app.has(Role::Status, words));
}

#[test]
fn a_file_that_the_person_does_not_want_checked_is_never_checked() {
    let (mut app, _folder, file) = editor_of("web.json", "{,}\n");
    app.run(EditorCommand::Unchecked(true));
    app.advance(Duration::from_secs(3));
    app.expect_none(Role::Button, "List of what is wrong");
    let mut app = app.restarted(Ending::Quit, crate::app());
    open(&mut app, &file);
    app.advance(Duration::from_secs(3));
    app.expect_none(Role::Button, "List of what is wrong");
}

#[test]
fn resting_on_a_setting_says_what_it_does() {
    let mut app = editor();
    let folder = app.test_folder();
    folder.file("shop.json", SCHEMA);
    open(&mut app, &folder.file("web.json", "{\"$schema\": \"shop.json\", \"port\": 1}\n"));
    wait_for(&mut app, "the schema", |app| app.has(Role::PopupButton, "JSON: shop.json"));
    let at = text(&mut app).find("port").unwrap();
    app.run(EditorCommand::GoTo(at..at));
    app.press("Ctrl+F1");
    app.expect(Role::Label, "Where the shop listens.");
    app.expect(Role::Label, "a whole number");
}
