use dukui::access::Role;
use dukui::testing::TestApp;

use super::*;

/// Types `title` into the field for a new task and presses Add.
fn add(app: &mut TestApp, title: &str) {
    app.click(Role::TextField, "New task");
    app.type_text(title);
    app.click(Role::Button, "Add");
}

#[test]
fn a_task_is_added_found_by_the_filter_and_finished() {
    let mut app = TestApp::new(tasks());
    add(&mut app, "Water the plants");
    add(&mut app, "Call the bakery");
    app.click(Role::SearchField, "Find a task");
    app.type_text("bak");
    app.expect_none(Role::Row, "Water the plants");
    app.click(Role::Row, "Call the bakery");
    app.click(Role::Button, "Finish");
    assert!(
        !app.find(Role::Button, "Finish").is_enabled(),
        "it is done already"
    );
    let kept = app.stored::<Tasks>();
    assert_eq!(kept.tasks.len(), 2);
    assert!(kept.tasks[1].done && !kept.tasks[0].done);
}

#[test]
fn finished_tasks_are_cleared_and_undo_brings_them_back() {
    let mut app = TestApp::new(tasks());
    add(&mut app, "One");
    add(&mut app, "Two");
    assert!(!app.find(Role::Button, "Clear finished").is_enabled());
    app.click(Role::Row, "One");
    app.click(Role::Button, "Finish");
    app.click(Role::Button, "Clear finished");
    app.expect_none(Role::Row, "One");
    app.expect(Role::Row, "Two");
    app.press("Ctrl+Z");
    app.expect(Role::Row, "One");
}

#[test]
fn an_empty_title_adds_nothing_and_a_long_one_is_cut() {
    let mut app = TestApp::new(tasks());
    app.expect(Role::Button, "Add");
    assert!(!app.find(Role::Button, "Add").is_enabled());
    add(&mut app, &"x".repeat(MOST_TITLE + 50));
    assert_eq!(app.stored::<Tasks>().tasks[0].title.len(), MOST_TITLE);
    assert_eq!(tidy("  a\tb\n "), "ab");
}

#[test]
fn a_recording_brings_the_table_back_as_it_was_sorted() {
    let mut app = TestApp::new(tasks());
    add(&mut app, "Water the plants");
    add(&mut app, "Call the bakery");
    app.click(Role::ColumnHeader, "Task");
    app.click(Role::Row, "Water the plants");
    app.click(Role::Button, "Delete");
    app.press("Ctrl+Z");
    let recording = app.recording();
    drop(app);
    let mut app = TestApp::new(tasks());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    app.expect(Role::Row, "Water the plants");
    app.expect(Role::Row, "Call the bakery");
    assert_eq!(app.stored::<Tasks>().last, 2);
}
