use dukui::access::Role;
use dukui::testing::TestApp;

use super::*;

/// The app, started, over a data folder that holds `files`.
fn started(files: &[(&str, &str)]) -> TestApp {
    let mut app = TestApp::new(notes());
    for (name, words) in files {
        std::fs::write(app.data_folder().join(name), words).unwrap();
    }
    app.settle();
    app
}

fn file(app: &TestApp, name: &str) -> Option<String> {
    std::fs::read_to_string(app.data_folder().join(name)).ok()
}

#[test]
fn a_new_note_is_typed_into_a_file_of_its_own() {
    let mut app = started(&[]);
    app.click(Role::Button, "New note");
    app.type_text("Shopping\nmilk");
    app.settle();
    app.expect(Role::ListItem, "Shopping");
    assert_eq!(file(&app, "1.txt").as_deref(), Some("Shopping\nmilk"));
}

#[test]
fn deleting_takes_the_file_away_and_undo_brings_it_back() {
    let mut app = started(&[("1.txt", "Old"), ("2.txt", "Trip to the coast")]);
    assert!(
        !app.find(Role::Button, "Delete").is_enabled(),
        "nothing is selected"
    );
    app.click(Role::ListItem, "Trip to the coast");
    app.click(Role::Button, "Delete");
    app.settle();
    app.expect_none(Role::ListItem, "Trip to the coast");
    app.expect(Role::ListItem, "Old");
    assert_eq!(file(&app, "2.txt"), None);
    app.press("Ctrl+Z");
    app.settle();
    app.expect(Role::ListItem, "Trip to the coast");
    assert_eq!(file(&app, "2.txt").as_deref(), Some("Trip to the coast"));
}

#[test]
fn a_file_too_large_to_be_a_note_is_left_and_said() {
    let large = "a".repeat(4 * MOST_CHARS + 1);
    let mut app = started(&[
        ("1.txt", "Fine"),
        ("2.txt", &large),
        ("notes.md", "not a note"),
    ]);
    app.expect(Role::ListItem, "Fine");
    app.expect_none(Role::ListItem, "not a note");
    app.expect(Role::Status, "One note could not be read.");
    app.click(Role::Button, "New note");
    app.settle();
    assert_eq!(
        file(&app, "2.txt").map(|text| text.len()),
        Some(large.len()),
        "it stays"
    );
}

#[test]
fn a_recording_brings_the_notes_back_as_they_were() {
    let mut app = started(&[("1.txt", "Old"), ("2.txt", "Trip to the coast")]);
    app.click(Role::Button, "New note");
    app.type_text("Shopping");
    app.settle();
    app.click(Role::ListItem, "Old");
    app.click(Role::Button, "Delete");
    app.settle();
    let recording = app.recording();
    drop(app);
    let mut app = TestApp::new(notes());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    app.expect(Role::ListItem, "Shopping");
    app.expect(Role::ListItem, "Trip to the coast");
    app.expect_none(Role::ListItem, "Old");
}
