// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Large files, long lines, logs that are followed, and the other things
//! the bar says (drawing 06).

use std::io::{Seek, SeekFrom, Write};

use dukui::Edit;

use super::*;
use crate::follow::{self, Found, Spot};
use crate::sizes::{HUGE, PART};

/// A log of over [`HUGE`] bytes, of which only the first part and the last
/// are written: the disk holds nothing of the rest.
fn huge_log(folder: &TestFolder) -> TestFile {
    let log = folder.file("access.log", "");
    let mut file = fs::File::options().write(true).open(log.path()).unwrap();
    let line = "2026-12-26 09:40:02 INFO  web: GET / 200 in 4 ms\n";
    let lines = usize::try_from(PART).unwrap() / line.len() + 10;
    let part = line.repeat(lines);
    file.write_all(part.as_bytes()).unwrap();
    file.seek(SeekFrom::Start(HUGE)).unwrap();
    file.write_all(part.as_bytes()).unwrap();
    log
}

fn append(file: &TestFile, words: &str) {
    let mut file = fs::File::options().append(true).open(file.path()).unwrap();
    file.write_all(words.as_bytes()).unwrap();
}

/// Lets a second pass, and what is looked for in it come.
fn a_second(app: &mut TestApp, what: &str, is_there: impl FnMut(&mut TestApp) -> bool) {
    app.advance(Duration::from_secs(1));
    wait_for(app, what, is_there);
}

#[test]
fn a_huge_file_asks_which_part_is_read_and_its_end_is_followed() {
    let mut app = editor();
    let folder = app.test_folder();
    let log = huge_log(&folder);
    open(&mut app, &log);
    app.expect(Role::Heading, "access.log is 220 MB");
    app.click(Role::Button, "The end");
    is_read(&mut app);
    // The question is answered, and no step to undo.
    app.press("Ctrl+Z");
    app.settle();
    app.find_containing(Role::Status, "This is the end of a large file, only for reading.");
    assert_eq!(app.find(Role::Button, "Follow").value(), "Following");
    append(&log, "the newest\n");
    a_second(&mut app, "what came", |app| {
        app.window(0).document_bytes().ends_with(b"the newest\n")
    });
    app.run(EditorCommand::Follow(false));
    append(&log, "later\n");
    app.settle();
    app.expect_none(Role::Heading, "access.log is 220 MB");
}

#[test]
fn a_file_that_is_no_longer_followed_is_what_it_holds_by_then() {
    let (mut app, _folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::Follow(true));
    append(&log, "two\n");
    a_second(&mut app, "two", |app| text(app) == "one\ntwo\n");
    assert!(!app.window(0).is_edited());
    append(&log, "three\n");
    app.run(EditorCommand::Follow(false));
    app.settle();
    assert_eq!(text(&mut app), "one\ntwo\nthree\n");
}

#[test]
fn a_log_that_begins_anew_is_followed_after_a_line_between() {
    let (mut app, _folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::Follow(true));
    append(&log, "two\n");
    a_second(&mut app, "two", |app| text(app) == "one\ntwo\n");
    fs::remove_file(log.path()).unwrap();
    fs::write(log.path(), "three\n").unwrap();
    a_second(&mut app, "the line between", |app| text(app).ends_with("anew ───\n"));
    a_second(&mut app, "three", |app| text(app).ends_with("anew ───\nthree\n"));
}

#[test]
fn what_two_looks_find_in_a_log_is_added_once() {
    let (mut app, _folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::Follow(true));
    append(&log, "two\n");
    a_second(&mut app, "two", |app| text(app) == "one\ntwo\n");
    // One that was asked for before the other's answer came.
    let from = Spot::new(log.path().to_owned(), 4);
    let found = follow::look(&from);
    assert!(matches!(&found, Ok(Found::More { bytes, .. }) if bytes == b"two\n"));
    app.run(EditorCommand::Added(dukui::Carried::new((from, found))));
    assert_eq!(text(&mut app), "one\ntwo\n");
}

#[test]
fn a_log_holds_still_while_the_person_looks_elsewhere_and_counts_what_came() {
    let (mut app, _folder, log) = editor_of("shop.log", "a line\n".repeat(400));
    app.run(EditorCommand::Follow(true));
    app.run(EditorCommand::AtEnd(false));
    append(&log, "one\ntwo\n");
    a_second(&mut app, "2 new lines", |app| app.has(Role::Button, "2 new lines"));
    app.click(Role::Button, "2 new lines");
    app.expect_none(Role::Button, "2 new lines");
}

#[test]
fn a_large_text_is_not_colored_and_checked_by_itself() {
    // Reading so much from a disk takes a test build many seconds.
    let text = format!("# {}\n", "x".repeat(99_997)).repeat(210);
    let mut app = editor();
    app.run(EditorCommand::Edit(Edit::replace(0..0, text)));
    app.run(EditorCommand::BeKind(Kind::Toml));
    let words = "Large file. No colors, and no checks by themselves.";
    wait_for(&mut app, words, |app| app.has(Role::Status, words));
    app.advance(Duration::from_secs(1));
    app.expect_none(Role::Button, "List of what is wrong");
}

#[test]
fn a_text_that_is_all_in_one_line_is_tidied_up_in_a_tab_of_its_own() {
    let packed = format!("[{}1]", "1,".repeat(6000));
    let (mut app, _folder, file) = editor_of("packed.json", &packed);
    app.expect(Role::Status, "All in one line. 12,003 letters.");
    app.click(Role::Button, "Tidy up in a new tab");
    assert_eq!(app.windows(), 2);
    assert_eq!(file.bytes(), packed.as_bytes());
    assert_eq!(app.window(1).title(), "Untitled");
}

#[test]
fn characters_that_do_not_show_are_counted_shown_and_taken_out() {
    let (mut app, _folder, _file) = editor_of("notes.txt", "pay\u{202e}load\nze\u{200b}ro\n");
    let words = "2 characters here do not show.";
    app.advance(Duration::from_millis(400));
    wait_for(&mut app, words, |app| app.has(Role::Status, words));
    app.click(Role::Button, "Take them out");
    assert_eq!(text(&mut app), "payload\nzero\n");
}

#[test]
fn a_file_of_secrets_says_so_and_why() {
    let (mut app, _folder, _file) = editor_of(".env", "TOKEN=abc\n");
    app.expect(Role::Status, ".env holds secrets. AI clients cannot read it.");
    app.click(Role::Button, "Why");
    app.expect(Role::Heading, ".env holds secrets");
}

#[test]
fn a_part_of_a_file_is_not_saved_over_the_file() {
    let mut app = editor();
    let folder = app.test_folder();
    let log = huge_log(&folder);
    let size = fs::metadata(log.path()).unwrap().len();
    let link = folder.path().join("link.log");
    std::os::unix::fs::symlink(log.path(), &link).unwrap();
    open(&mut app, &log);
    app.click(Role::Button, "The beginning");
    is_read(&mut app);
    for place in [log.path(), &link] {
        app.press("Ctrl+Shift+S");
        app.answer_file_chooser([place]);
        app.settle();
        is_saved(&mut app);
        assert_eq!(fs::metadata(log.path()).unwrap().len(), size);
        app.find_containing(Role::Status, "This is the beginning of a large file");
    }
    app.click(Role::PopupButton, "View");
    assert!(!app.find(Role::CheckMenuItem, "Follow").is_enabled(), "more would come at once");
}

#[test]
fn a_copy_of_a_log_that_is_followed_takes_nothing_from_the_log() {
    let (mut app, folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::Follow(true));
    app.press("Ctrl+Shift+S");
    let copy = folder.path().join("copy.log");
    app.answer_file_chooser([&copy]);
    is_saved(&mut app);
    assert_eq!(app.window(0).title(), "copy.log");
    append(&log, "two\n");
    app.advance(Duration::from_secs(1));
    app.settle();
    app.expect_none(Role::Button, "Follow");
    assert_eq!(text(&mut app), "one\n");
    // It is a file as any other again.
    fs::write(&copy, "another\n").unwrap();
    wait_for(&mut app, "what the copy holds", |app| text(app) == "another\n");
}

#[test]
fn a_log_that_was_read_whole_is_what_it_holds_once_it_is_not_followed() {
    let (mut app, _folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::ReadAll);
    is_read(&mut app);
    app.run(EditorCommand::Follow(true));
    app.advance(Duration::from_secs(1));
    app.settle();
    fs::write(log.path(), "2\n").unwrap();
    a_second(&mut app, "the line between", |app| text(app).ends_with("anew ───\n"));
    app.run(EditorCommand::Follow(false));
    wait_for(&mut app, "the file", |app| !app.has(Role::ProgressBar, "") && text(app) == "2\n");
}

#[test]
fn a_log_that_cannot_be_read_any_more_is_read_again_once_it_can() {
    let (mut app, _folder, log) = editor_of("shop.log", "one\n");
    app.run(EditorCommand::Follow(true));
    fs::remove_file(log.path()).unwrap();
    fs::create_dir(log.path()).unwrap();
    app.advance(Duration::from_secs(1));
    app.settle();
    a_second(&mut app, "that it stopped", |app| !app.has(Role::Button, "Follow"));
    fs::remove_dir(log.path()).unwrap();
    fs::write(log.path(), "another\n").unwrap();
    wait_for(&mut app, "the file", |app| text(app) == "another\n");
    assert!(!app.window(0).is_edited());
}

#[test]
fn a_text_that_is_only_read_is_changed_by_nothing() {
    let (mut app, _folder, file) = editor_of("shop.log", "pay\u{202e}load\n");
    type_at_end(&mut app, "two\n");
    save(&mut app);
    let holds = file.bytes();
    let words = "1 character here does not show.";
    app.advance(Duration::from_millis(400));
    wait_for(&mut app, words, |app| app.has(Role::Status, words));
    app.run(EditorCommand::OnlyReading(true));
    assert!(!app.find(Role::Button, "Take them out").is_enabled());
    app.press("Ctrl+Z");
    app.settle();
    assert!(!app.window(0).is_edited());
    app.run(EditorCommand::OnlyReading(false));
    app.run(EditorCommand::Follow(true));
    app.press("Ctrl+Z");
    app.settle();
    assert_eq!(app.window(0).document_bytes(), holds);
}
