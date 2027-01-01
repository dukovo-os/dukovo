// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is found wrong with a text, when it shows, and what mends it.

use super::*;

const BROKEN: &str = "{\n  \"port\": 8080\n  \"name\": \"web\"\n}\n";

/// What the foot says of the checks.
fn stands(app: &mut TestApp) -> String {
    let name = "List of what is wrong";
    if app.has(Role::Button, name) { app.find(Role::Button, name).value() } else { String::new() }
}

/// Waits for the check that runs after the text rested.
pub(super) fn checked(app: &mut TestApp, says: &str) {
    app.advance(Duration::from_millis(400));
    wait_for(app, says, |app| stands(app) == says);
}

#[test]
fn a_mistake_is_said_in_the_foot_and_in_a_list_and_its_button_mends_it() {
    let (mut app, _folder, _file) = editor_of("web.json", BROKEN);
    checked(&mut app, "1 mistake");
    app.click(Role::Button, "List of what is wrong");
    app.find_containing(Role::Button, "A comma is missing after");
    app.click(Role::Button, "Add the comma");
    assert_eq!(text(&mut app), "{\n  \"port\": 8080,\n  \"name\": \"web\"\n}\n");
    checked(&mut app, "No mistakes");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), BROKEN);
}

#[test]
fn a_mistake_in_the_line_that_is_typed_in_waits_until_the_line_is_left() {
    let (mut app, _folder, _file) = editor_of("web.toml", "a = 1\n");
    checked(&mut app, "No mistakes");
    type_at_end(&mut app, "b = ");
    app.advance(Duration::from_millis(400));
    thread::sleep(Duration::from_millis(100));
    app.settle();
    assert_eq!(stands(&mut app), "No mistakes");
    app.press("Up");
    assert_eq!(stands(&mut app), "1 mistake");
}

#[test]
fn nothing_is_checked_by_itself_when_the_person_prefers_so_and_check_now_checks() {
    let prefs = Prefs { checks: false, ..Prefs::default() };
    let (mut app, _folder, _file) = editor_of_with(prefs, "web.json", BROKEN);
    app.advance(Duration::from_secs(5));
    app.expect_none(Role::Button, "List of what is wrong");
    app.run(EditorCommand::CheckNow);
    wait_for(&mut app, "the list", |app| app.has(Role::Button, "Add the comma"));
}

#[test]
fn tidying_up_is_one_step_of_undo() {
    let (mut app, _folder, _file) = editor_of("web.json", "{\"a\":1,\n\"b\":2}");
    app.press("Alt+Shift+F");
    assert_eq!(text(&mut app), "{\n  \"a\": 1,\n  \"b\": 2\n}");
    app.run(EditorCommand::OneLine);
    assert_eq!(text(&mut app).lines().count(), 1);
    app.press("Ctrl+Z");
    app.press("Ctrl+Z");
    assert_eq!(text(&mut app), "{\"a\":1,\n\"b\":2}");
}

#[test]
fn a_text_with_a_mistake_is_not_tidied_and_the_mistake_is_shown() {
    let (mut app, _folder, _file) = editor_of("web.json", BROKEN);
    app.run(EditorCommand::Tidy);
    assert_eq!(text(&mut app), BROKEN);
    assert!(app.note().is_some());
}
