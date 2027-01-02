// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which window shows a file, what the tab says, and what closing asks.

use super::*;
use crate::prefs::Lines;

#[test]
fn an_empty_tab_gives_its_place_to_the_file_that_is_opened() {
    let (mut app, _folder, _file) = editor_of("web.toml", "port = 1\n");
    assert_eq!(app.windows(), 1);
    assert_eq!(app.window(0).title(), "web.toml");
    assert_eq!(text(&mut app), "port = 1\n");
}

#[test]
fn a_file_that_is_open_is_shown_and_not_opened_twice() {
    let (mut app, folder, first) = editor_of("one.txt", "one");
    let second = folder.file("two.txt", "two");
    open(&mut app, &second);
    assert_eq!(app.windows(), 2);
    assert_eq!(app.window(0).tabs().len(), 2, "both are tabs of one frame");
    open(&mut app, &first);
    assert_eq!(app.windows(), 2);
}

#[test]
fn a_tab_with_words_in_it_keeps_its_place() {
    let mut app = editor();
    app.type_text("Milk");
    let folder = app.test_folder();
    open(&mut app, &folder.file("one.txt", "one"));
    assert_eq!(app.windows(), 2);
}

#[test]
fn files_open_in_windows_of_their_own_when_the_person_prefers_so() {
    let prefs = Prefs { opens_in: OpensIn::Window, ..Prefs::default() };
    let (mut app, folder, _) = editor_of_with(prefs, "one.txt", "one");
    open(&mut app, &folder.file("two.txt", "two"));
    assert_eq!((app.windows(), app.window(0).tabs().len()), (2, 1));
}

#[test]
fn a_window_says_that_it_is_not_saved_until_the_change_is_taken_back() {
    let (mut app, _folder, _file) = editor_of("one.toml", "one");
    assert!(!app.window(0).is_edited());
    app.expect(Role::Label, "Saved");
    type_at_end(&mut app, "s");
    assert!(app.window(0).is_edited());
    app.expect(Role::Label, "Not saved");
    app.press("Ctrl+Z");
    app.advance(PAUSE);
    assert!(!app.window(0).is_edited());
    app.expect(Role::Label, "Saved");
}

#[test]
fn text_and_markdown_save_by_themselves_unless_the_person_says_what_they_are() {
    let (mut app, folder, file) = editor_of("one.txt", "one");
    type_at_end(&mut app, "s");
    app.expect(Role::Label, "Saves by itself");
    app.advance(PAUSE);
    assert_eq!(file.bytes(), b"ones");
    app.expect(Role::Label, "Saved");

    let rules = folder.file("rules", "one");
    open(&mut app, &rules);
    app.window(1);
    app.run(EditorCommand::BeKind(Kind::Toml));
    type_at_end(&mut app, "s");
    app.expect(Role::Label, "Not saved");
    app.advance(PAUSE);
    assert_eq!(rules.bytes(), b"one", "a program may read it as it changes");
}

#[test]
fn what_was_not_saved_comes_back_after_a_crash() {
    let (mut app, _folder, file) = editor_of("one.toml", "one");
    type_at_end(&mut app, " = 1");
    app.advance(PAUSE);
    let mut app = app.restarted(Ending::Crash, crate::app());
    app.settle();
    assert_eq!(text(&mut app), "one = 1");
    assert_eq!(file.bytes(), b"one");
    app.expect(Role::Label, "Not saved");
}

#[test]
fn closing_asks_about_what_is_not_saved() {
    let (mut app, _folder, file) = editor_of("one.toml", "one");
    type_at_end(&mut app, "!");
    app.press("Ctrl+W");
    assert_eq!(app.windows(), 1);
    app.press("Escape");
    app.press("Ctrl+W");
    app.click(Role::Button, "Save");
    is_closed(&mut app);
    app.finish_writes();
    assert_eq!(file.bytes(), b"one!");
}

#[test]
fn closing_without_saving_leaves_the_file_as_it_was() {
    let (mut app, _folder, file) = editor_of("one.toml", "one");
    type_at_end(&mut app, "!");
    app.press("Ctrl+W");
    app.click(Role::Button, "Don't save");
    assert_eq!(file.bytes(), b"one");
    is_closed(&mut app);
}

#[test]
fn an_empty_untitled_text_closes_without_a_question() {
    let mut app = editor();
    app.press("Ctrl+W");
    is_closed(&mut app);
}

#[test]
fn what_was_open_comes_back_when_the_editor_starts_again() {
    let (mut app, folder, _first) = editor_of("one.txt", "one");
    open(&mut app, &folder.file("two.txt", "two"));
    let mut app = app.restarted(Ending::Quit, crate::app());
    app.settle();
    assert_eq!(app.windows(), 2);
    let titles = [app.window(0).title(), app.window(1).title()];
    assert_eq!(titles, ["one.txt", "two.txt"]);
}

#[test]
fn tabs_that_are_closed_together_come_back_together() {
    let (mut app, folder, _first) = editor_of("one.txt", "one");
    open(&mut app, &folder.file("two.txt", "two"));
    app.window(0).close();
    app.window(0).close();
    is_closed(&mut app);
    let mut app = app.restarted(Ending::Quit, crate::app());
    app.settle();
    assert_eq!(app.windows(), 2);
}

#[test]
fn nothing_comes_back_when_the_person_prefers_so() {
    let prefs = Prefs { brings_back: false, ..Prefs::default() };
    let (app, _folder, _file) = editor_of_with(prefs, "one.txt", "one");
    let mut app = app.restarted(Ending::Quit, crate::app());
    app.settle();
    assert_eq!((app.windows(), &*app.window(0).title()), (1, "Untitled"));
}

#[test]
fn a_reader_can_read_the_window() {
    let (mut app, _folder, _file) = editor_of("web.toml", "port = 1\n");
    app.check_accessibility();
}

#[test]
fn the_choices_in_preferences_are_put_back_as_they_were_built() {
    let mut app =
        editor_with(Prefs { size: 20, lines: Lines::Wide, pairs: false, ..Prefs::default() });
    app.run_standard(dukui::Standard::Preferences);
    app.window(1);
    app.click(Role::Link, "Put all back as built");
    assert_eq!(app.stored::<Prefs>(), Prefs::default());
}
