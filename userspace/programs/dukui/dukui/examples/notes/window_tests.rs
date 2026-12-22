// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Notes window of appendix A.1 driven as a person drives it: through
//! the screen reader's tree, the keyboard and the pointer.

use dukui::app;
use dukui::prelude::{Component, Shared};
use dukui::testing::{Explore, Modifiers, Role, TestApp};
use dukui::time::TimeZone;
use dukui::{Keys, Text, t};

use crate::library::{Library, NoteCommand};
use crate::order::NoteOrder;
use crate::prefs::{NotesPrefs, NotesPrefsCommand};
use crate::store::{Note, NoteId, NoteStore, StoreError};
use crate::tests::{at, loaded, sample_notes};
use crate::window::{NotesCommand, NotesWindow, notes_app, notes_app_with};

/// The app as `main` makes it, over `notes`, with the notes read.
fn app_over(notes: Vec<Note>) -> TestApp {
    let mut app = TestApp::new(notes_app(NoteStore::in_memory(notes)));
    app.settle();
    app
}

/// The app over Groceries, Plans and Recipes.
fn app() -> TestApp {
    app_over(sample_notes())
}

/// A note whose text and pin are given, changed on `changed`.
fn note(id: u64, title: &str, text: &str, pinned: bool, changed: &str) -> Note {
    Note {
        title: title.to_owned(),
        text: text.to_owned(),
        pinned,
        ..Note::new(NoteId(id), at(changed))
    }
}

/// Whether the row of the note called `title` says it is pinned.
fn pinned(app: &mut TestApp, title: &str) -> bool {
    app.find(Role::ListItem, title).description().starts_with("Pinned")
}

/// The names of the notes the list shows, in order.
fn listed(app: &mut TestApp) -> Vec<String> {
    app.find(Role::List, "Notes").items()
}

#[test]
fn the_window_lists_every_note_under_the_day_it_changed() {
    let mut app = app();
    assert_eq!(listed(&mut app), ["Groceries", "Plans", "Recipes"]);
    let day = app.find(Role::Heading, "Dec 1, 2026");
    assert_eq!(day.description(), "3 items");
}

#[test]
fn notes_group_under_the_days_they_changed_newest_day_first() {
    let mut app = app_over(vec![
        note(1, "Monday", "", false, "2026-12-07T09:00:00Z"),
        note(2, "Tuesday early", "", false, "2026-12-08T06:00:00Z"),
        note(3, "Tuesday late", "", false, "2026-12-08T18:00:00Z"),
    ]);
    assert_eq!(listed(&mut app), ["Tuesday late", "Tuesday early", "Monday"]);
    assert_eq!(app.find(Role::Heading, "Dec 8, 2026").description(), "2 items");
    assert_eq!(app.find(Role::Heading, "Dec 7, 2026").description(), "1 item");
}

#[test]
fn a_search_lists_only_the_notes_whose_title_or_text_holds_it() {
    let mut app = app_over(vec![
        note(1, "Groceries", "milk and eggs", false, "2026-12-01T08:00:00Z"),
        note(2, "Plans", "visit the market", false, "2026-12-01T08:00:00Z"),
        note(3, "Recipes", "", false, "2026-12-01T08:00:00Z"),
    ]);
    app.run(NotesCommand::SetSearch("MARKET".into()));
    app.settle();
    assert_eq!(listed(&mut app), ["Plans"]);
    app.run(NotesCommand::SetSearch("gro".into()));
    app.settle();
    assert_eq!(listed(&mut app), ["Groceries"]);
    app.run(NotesCommand::SetSearch(String::new()));
    app.settle();
    assert_eq!(listed(&mut app), ["Groceries", "Plans", "Recipes"]);
}

#[test]
fn a_list_with_no_notes_says_so() {
    app_over(Vec::new()).expect(Role::Label, "No notes yet");
}

#[test]
fn a_search_that_matches_no_note_says_so() {
    let mut app = app();
    app.run(NotesCommand::SetSearch("zzz".into()));
    app.settle();
    app.expect(Role::Label, "No notes match your search");
}

#[test]
fn the_title_order_sorts_by_title_and_the_changed_order_brings_the_days_back() {
    let mut app = app_over(vec![
        note(1, "banana", "", false, "2026-12-03T08:00:00Z"),
        note(2, "Apple", "", false, "2026-12-01T08:00:00Z"),
        note(3, "cherry", "", false, "2026-12-02T08:00:00Z"),
    ]);
    assert_eq!(listed(&mut app), ["banana", "cherry", "Apple"]);
    app.run(NotesPrefsCommand::Order(NoteOrder::Title));
    app.settle();
    assert_eq!(listed(&mut app), ["Apple", "banana", "cherry"]);
    app.expect(Role::Heading, "Other notes");
    app.expect_none(Role::Heading, "Dec 3, 2026");
    app.run(NotesPrefsCommand::Order(NoteOrder::Changed));
    app.settle();
    assert_eq!(listed(&mut app), ["banana", "cherry", "Apple"]);
    app.expect(Role::Heading, "Dec 3, 2026");
}

#[test]
fn pinning_a_note_moves_it_under_a_heading_of_pinned_notes_at_the_top() {
    let mut app = app();
    app.click(Role::ListItem, "Recipes");
    app.click(Role::CheckBox, "Pinned");
    assert_eq!(listed(&mut app), ["Recipes", "Groceries", "Plans"]);
    assert_eq!(app.find(Role::Heading, "Pinned").description(), "1 item");
    assert_eq!(app.find(Role::Heading, "Dec 1, 2026").description(), "2 items");
    assert!(app.find(Role::ListItem, "Recipes").description().starts_with("Pinned"));
    assert_eq!(app.find(Role::ListItem, "Groceries").description(), "12/1/26");
}

#[test]
fn a_row_is_read_with_its_pin_its_day_and_the_start_of_its_text() {
    let mut app = app_over(vec![note(1, "Milk", "and eggs", true, "2026-12-01T08:00:00Z")]);
    assert_eq!(app.find(Role::ListItem, "Milk").description(), "Pinned, 12/1/26, and eggs");
}

#[test]
fn a_note_stands_under_the_day_it_changed_where_the_person_is() {
    let mut app = app_over(vec![note(1, "Late", "", false, "2026-12-08T04:58:00Z")]);
    app.expect(Role::Heading, "Dec 8, 2026");
    app.set_time_zone(TimeZone::named("America/Denver").expect("a zone of the database"));
    app.expect(Role::Heading, "Dec 7, 2026");
    assert_eq!(app.find(Role::ListItem, "Late").description(), "12/7/26");
}

#[test]
fn a_search_finds_a_word_without_its_accents() {
    let mut app = app_over(vec![note(1, "Éclair", "", false, "2026-12-01T08:00:00Z")]);
    app.run(NotesCommand::SetSearch("eclair".into()));
    app.settle();
    assert_eq!(listed(&mut app), ["Éclair"]);
}

#[test]
fn clicking_a_note_selects_and_opens_it() {
    let mut app =
        app_over(vec![note(1, "Groceries", "milk and eggs", false, "2026-12-01T08:00:00Z")]);
    app.expect(Role::Label, "Pick a note, or make a new one");
    app.click(Role::ListItem, "Groceries");
    assert!(app.find(Role::ListItem, "Groceries").is_selected());
    assert_eq!(app.find(Role::TextField, "Title").value(), "Groceries");
    assert_eq!(app.find(Role::TextField, "Text").value(), "milk and eggs");
}

#[test]
fn typing_letters_in_the_list_finds_a_note_by_its_title() {
    let mut app = app();
    app.click(Role::ListItem, "Groceries");
    app.type_text("rec");
    assert!(app.find(Role::ListItem, "Recipes").is_selected());
}

#[test]
fn deleting_notes_can_be_undone() {
    let mut app = app();
    app.click(Role::ListItem, "Groceries");
    app.press("Delete");
    app.expect_none(Role::ListItem, "Groceries");
    app.press("Ctrl+Z");
    app.expect(Role::ListItem, "Groceries");
}

#[test]
fn undoing_a_delete_selects_the_notes_it_brings_back() {
    let mut app = app();
    app.click(Role::ListItem, "Groceries");
    app.click_with(Role::ListItem, "Plans", Modifiers::CTRL);
    app.press("Delete");
    assert_eq!(listed(&mut app), ["Recipes"]);
    app.press("Ctrl+Z");
    assert!(app.find(Role::ListItem, "Groceries").is_selected());
    assert!(app.find(Role::ListItem, "Plans").is_selected());
    assert!(!app.find(Role::ListItem, "Recipes").is_selected());
}

#[test]
fn an_undo_opens_the_note_it_changed() {
    let mut app = app();
    app.click(Role::ListItem, "Groceries");
    app.click(Role::CheckBox, "Pinned");
    app.click(Role::ListItem, "Plans");
    app.press("Ctrl+Z");
    assert!(app.find(Role::ListItem, "Groceries").is_selected());
    assert_eq!(app.find(Role::TextField, "Title").value(), "Groceries");
    app.press("Delete");
    app.press("Ctrl+Z");
    assert_eq!(app.find(Role::TextField, "Title").value(), "Groceries");
}

#[test]
fn a_deleted_note_closes_in_the_editor_and_leaves_the_selection() {
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    app.press("Delete");
    app.expect_none(Role::ListItem, "Plans");
    app.expect_none(Role::TextField, "Title");
    app.expect(Role::Label, "Pick a note, or make a new one");
}

#[test]
fn a_note_deleted_by_a_client_leaves_the_list_in_the_same_frame() {
    let mut app = app();
    app.run(NoteCommand::Delete { notes: Keys::from([NoteId(1)]) });
    app.expect_none(Role::ListItem, "Groceries");
}

#[test]
fn a_title_a_client_changes_moves_its_row_to_the_top_and_each_save_adds_no_undo_step() {
    let mut app = app();
    app.run(NoteCommand::SetTitle { note: NoteId(2), title: "Plans for May".into() });
    app.settle();
    assert_eq!(listed(&mut app), ["Plans for May", "Groceries", "Recipes"]);
    assert_eq!(app.find(Role::Heading, "Dec 12, 2026").description(), "1 item");
    assert_eq!(app.find(Role::Heading, "Dec 1, 2026").description(), "2 items");
    assert_eq!(app.undo_names().len(), 1, "the change is a step, and its save is none");
    app.press("Ctrl+Z");
    // The undo is a rename too, so the note stays the one changed last.
    assert_eq!(listed(&mut app), ["Plans", "Groceries", "Recipes"]);
}

#[test]
fn a_run_of_edits_to_one_note_is_one_undo_step() {
    // The pin edits a value of the note, as a title's field would, so its
    // run of clicks merges as a run of typed letters does.
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    for _ in 0..3 {
        app.click(Role::CheckBox, "Pinned");
    }
    assert!(pinned(&mut app, "Plans"));
    assert_eq!(app.undo_names().len(), 1);
    app.press("Ctrl+Z");
    assert!(!pinned(&mut app, "Plans"));
}

#[test]
fn a_save_finishing_between_edits_does_not_end_the_run() {
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    for _ in 0..3 {
        app.click(Role::CheckBox, "Pinned");
        app.settle();
    }
    assert!(pinned(&mut app, "Plans"));
    assert_eq!(app.undo_names().len(), 1);
}

#[test]
fn the_newest_search_is_the_one_listed() {
    let mut app = app();
    app.run(NotesCommand::SetSearch("r".into()));
    app.run(NotesCommand::SetSearch("gro".into()));
    app.settle();
    assert_eq!(listed(&mut app), ["Groceries"]);
}

#[test]
fn a_note_changed_while_a_search_is_placed_is_not_lost() {
    let mut app = app();
    app.run(NotesCommand::SetSearch("plan".into()));
    app.run(NoteCommand::SetTitle { note: NoteId(1), title: "Plan B".into() });
    app.settle();
    assert_eq!(listed(&mut app), ["Plan B", "Plans"]);
}

#[test]
fn changing_the_order_keeps_the_selection() {
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    app.run(NotesPrefsCommand::Order(NoteOrder::Title));
    app.settle();
    assert!(app.find(Role::ListItem, "Plans").is_selected());
    assert_eq!(app.find(Role::TextField, "Title").value(), "Plans");
}

#[test]
#[should_panic(
    expected = "notes-window.open is refused by command_state, so it is not run: The note is gone."
)]
fn opening_a_note_that_is_gone_is_refused() {
    app().run(NotesCommand::Open(NoteId(9)));
}

#[test]
fn a_new_note_waits_for_the_notes_to_load() {
    let library = Shared::new(Library::new(NoteStore::in_memory(sample_notes())));
    let window = NotesWindow::on(library, Shared::new(NotesPrefs::default()));
    let state = window.command_state(&NotesCommand::New);
    assert_eq!(state.reason(), Some(&Text::message("note-still-loading")));
    assert!(!window.ready());
}

#[test]
fn undo_passes_over_a_note_that_is_gone_from_the_library() {
    let mut app = app();
    app.click(Role::ListItem, "Groceries");
    app.click(Role::CheckBox, "Pinned");
    app.click(Role::ListItem, "Plans");
    app.run(NoteCommand::SetTitle { note: NoteId(2), title: "Plans for May".into() });
    // The notes are read again without Plans. No undo step records that, as
    // another window's delete would, so the rename's step is the next to undo.
    let mut kept = sample_notes();
    kept[0].pinned = true;
    kept.remove(1);
    app.run(loaded(kept));
    app.expect_none(Role::ListItem, "Plans for May");
    assert_eq!(app.undo_names().len(), 2);

    app.press("Ctrl+Z"); // the rename names a note that is gone: dropped, and said
    assert!(pinned(&mut app, "Groceries"));
    assert_eq!(app.undo_names().len(), 1);
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["Rename can no longer be undone: The note is gone."]);
    app.press("Ctrl+Z"); // so this undoes the pin
    assert!(!pinned(&mut app, "Groceries"));
}

#[test]
fn a_new_note_is_listed_selected_and_open() {
    let mut app = app();
    app.press("Ctrl+N");
    app.settle();
    assert!(app.find(Role::ListItem, "Untitled").is_selected());
    assert_eq!(app.find(Role::TextField, "Title").value(), "");
}

#[test]
fn a_title_of_spaces_alone_is_listed_as_untitled() {
    let mut app = app();
    app.press("Ctrl+N");
    app.settle();
    app.type_text(" ");
    assert!(app.find(Role::ListItem, "Untitled").is_selected());
}

#[test]
fn a_note_the_library_could_not_make_is_announced_by_its_reason() {
    let mut app = app();
    app.run(NotesCommand::Created(Err(t!("note-still-loading"))));
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["The notes are still loading."]);
}

#[test]
fn a_new_note_ends_a_search_that_would_hide_it() {
    let mut app = app();
    app.run(NotesCommand::SetSearch("gro".into()));
    app.settle();
    app.run(NotesCommand::New);
    app.settle();
    assert!(app.find(Role::ListItem, "Untitled").is_selected());
    assert_eq!(listed(&mut app).len(), 4);
}

/// The app as `main` makes it, in a data folder of its own that holds
/// Groceries, Plans and Recipes.
fn app_in_folder() -> TestApp {
    let mut app = TestApp::new(notes_app_with(|| NoteStore::in_folder(app::data_folder())));
    crate::store::write_samples(&app.data_folder());
    app.settle();
    app
}

/// The palette's entries for the two orders read with their order, both in
/// the window whose menu offers them and in one where only their keys
/// reach them.
#[test]
fn the_palette_names_each_sort_order() {
    let mut app = app();
    for window in [0, 1] {
        if window == 1 {
            app.click(Role::MenuItem, "Help");
            app.click(Role::MenuItem, "About");
            app.window(1);
        }
        app.press("Ctrl+Shift+P");
        for letter in ["s", "o", "r", "t"] {
            app.press(letter);
        }
        app.expect(Role::ListItem, "Sort notes by: Title");
        app.expect(Role::ListItem, "Sort notes by: Last changed");
        app.check_accessibility();
        app.press("Escape");
    }
}

/// Random commands find nothing that breaks.
#[test]
fn notes_survive_random_use() {
    let fresh = || notes_app(NoteStore::in_memory(sample_notes()));
    let run = Explore::steps(1_000).seed(7);
    TestApp::new(fresh()).explore(run.fresh(fresh));
}

#[test]
fn notes_are_read_from_and_written_to_one_file_each() {
    let mut app = app_in_folder();
    assert_eq!(listed(&mut app), ["Groceries", "Plans", "Recipes"]);
    let file = app.data_folder().join("1.note");

    app.click(Role::ListItem, "Groceries");
    app.press("Delete");
    app.settle();
    assert!(!file.exists());

    app.press("Ctrl+Z");
    app.settle();
    assert!(file.exists());
}

#[test]
fn typing_a_title_is_one_undo_step() {
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    app.click(Role::TextField, "Title");
    app.press("End");
    app.type_text(" for May");
    app.expect(Role::ListItem, "Plans for May");
    app.press("Ctrl+Z");
    app.expect(Role::ListItem, "Plans");
}

#[test]
fn a_new_note_opens_with_its_title_ready_to_type() {
    let mut app = app();
    app.press("Ctrl+N");
    app.settle();
    app.type_text("Ideas");
    app.settle();
    app.expect(Role::ListItem, "Ideas");
}

#[test]
fn a_file_that_cannot_be_read_hides_no_other_note_and_stays() {
    let mut app = TestApp::new(notes_app_with(|| NoteStore::in_folder(app::data_folder())));
    crate::store::write_samples(&app.data_folder());
    let damaged = app.data_folder().join("9.note");
    std::fs::write(&damaged, "").expect("the test's folder can be written");
    app.settle();
    assert_eq!(listed(&mut app), ["Groceries", "Plans", "Recipes"]);
    app.expect(Role::Status, "One note could not be read. Its file is still in the notes' folder.");
    assert!(damaged.exists());
}

#[test]
fn a_note_keeps_what_a_newer_version_wrote_in_its_file() {
    let mut app = TestApp::new(notes_app_with(|| NoteStore::in_folder(app::data_folder())));
    crate::store::write_samples(&app.data_folder());
    let file = app.data_folder().join("1.note");
    let newer = std::fs::read_to_string(&file).expect("a note's file") + "color = \"red\"\n";
    std::fs::write(&file, newer).expect("the test's folder can be written");
    app.settle();
    app.click(Role::ListItem, "Groceries");
    app.click(Role::CheckBox, "Pinned");
    app.settle();
    let kept = std::fs::read_to_string(&file).expect("a note's file");
    assert!(kept.contains("color = \"red\"") && kept.contains("pinned = true"), "{kept}");
}

#[test]
fn a_save_that_fails_is_said_until_one_works() {
    let store = NoteStore::in_memory(sample_notes());
    let mut app = TestApp::new(notes_app(store.clone()));
    app.settle();
    let said = "Some notes could not be saved. The disk is full.";
    app.click(Role::ListItem, "Groceries");
    store.fail_with(Some(StoreError::DiskFull));
    app.click(Role::CheckBox, "Pinned");
    app.settle();
    app.expect(Role::Alert, said);
    app.check_accessibility();
    app.click(Role::Button, "Save again");
    app.settle();
    app.expect(Role::Alert, said);
    store.fail_with(None);
    app.click(Role::Button, "Save again");
    app.settle();
    app.expect_none(Role::Alert, said);
}

#[test]
fn the_window_keeps_the_rules_of_accessibility() {
    let mut app = app();
    app.check_accessibility();
    app.click(Role::ListItem, "Groceries");
    app.check_accessibility();
    app.press("F10");
    app.press("Down");
    app.check_accessibility();
}

#[test]
fn a_person_who_reads_german_reads_in_german_what_is_translated() {
    let mut app = app_over(vec![note(1, "Milch", "Zwei Liter", true, "2026-12-01T10:00:00Z")]);
    app.set_languages(&["de"], "de");
    app.expect(Role::Label, "Wählen Sie eine Notiz oder legen Sie eine neue an");
    assert!(app.find(Role::ListItem, "Milch").description().starts_with("Angeheftet"));
    app.expect(Role::List, "Notes");
}
