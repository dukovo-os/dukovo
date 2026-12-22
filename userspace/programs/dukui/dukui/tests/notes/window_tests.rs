// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Notes window of appendix A.1 driven as a person drives it: through
//! the screen reader's tree, the keyboard and the commands a search field
//! and an editor will send.

use dukui::prelude::{Component, Shared};
use dukui::testing::{Modifiers, Role, TestApp};
use dukui::{Keys, Text, t};

use crate::library::{Library, NoteCommand};
use crate::order::NoteOrder;
use crate::store::{Note, NoteId, NoteStore};
use crate::window::{NotesCommand, NotesWindow, notes_app};
use crate::{at, loaded, sample_notes};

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
    app.find(Role::ListItem, title).description().starts_with("Pinned.")
}

/// The names of the notes the list shows, in order.
fn listed(app: &mut TestApp) -> Vec<String> {
    app.find(Role::List, "Notes").items()
}

#[test]
fn the_window_lists_every_note_under_the_day_it_changed() {
    let mut app = app();
    assert_eq!(listed(&mut app), ["Groceries", "Plans", "Recipes"]);
    let day = app.find(Role::Heading, "2026-12-01");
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
    assert_eq!(app.find(Role::Heading, "2026-12-08").description(), "2 items");
    assert_eq!(app.find(Role::Heading, "2026-12-07").description(), "1 item");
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
    app.run(NotesCommand::SetOrder(NoteOrder::Title));
    app.settle();
    assert_eq!(listed(&mut app), ["Apple", "banana", "cherry"]);
    app.expect(Role::Heading, "Other notes");
    app.expect_none(Role::Heading, "2026-12-03");
    app.run(NotesCommand::SetOrder(NoteOrder::Changed));
    app.settle();
    assert_eq!(listed(&mut app), ["banana", "cherry", "Apple"]);
    app.expect(Role::Heading, "2026-12-03");
}

#[test]
fn pinning_a_note_moves_it_under_a_heading_of_pinned_notes_at_the_top() {
    let mut app = app();
    app.click(Role::ListItem, "Recipes");
    app.click(Role::CheckBox, "Pinned");
    assert_eq!(listed(&mut app), ["Recipes", "Groceries", "Plans"]);
    assert_eq!(app.find(Role::Heading, "Pinned").description(), "1 item");
    assert_eq!(app.find(Role::Heading, "2026-12-01").description(), "2 items");
    assert!(app.find(Role::ListItem, "Recipes").description().starts_with("Pinned."));
    assert_eq!(app.find(Role::ListItem, "Groceries").description(), "");
}

#[test]
fn clicking_a_note_selects_and_opens_it() {
    let mut app =
        app_over(vec![note(1, "Groceries", "milk and eggs", false, "2026-12-01T08:00:00Z")]);
    app.expect(Role::Label, "Pick a note, or make a new one");
    app.click(Role::ListItem, "Groceries");
    assert!(app.find(Role::ListItem, "Groceries").is_selected());
    app.expect(Role::Heading, "Groceries");
    app.expect(Role::Label, "milk and eggs");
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
fn a_deleted_note_closes_in_the_editor_and_leaves_the_selection() {
    let mut app = app();
    app.click(Role::ListItem, "Plans");
    app.press("Delete");
    app.expect_none(Role::ListItem, "Plans");
    app.expect_none(Role::Heading, "Plans");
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
    assert_eq!(app.find(Role::Heading, "2026-12-12").description(), "1 item");
    assert_eq!(app.find(Role::Heading, "2026-12-01").description(), "2 items");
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
    app.run(NotesCommand::SetOrder(NoteOrder::Title));
    app.settle();
    assert!(app.find(Role::ListItem, "Plans").is_selected());
    app.expect(Role::Heading, "Plans");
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
    let window = NotesWindow::on(library);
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
    app.expect(Role::Heading, "Untitled");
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

#[test]
fn a_person_who_reads_german_reads_in_german_what_is_translated() {
    let mut app = app_over(vec![note(1, "Milch", "Zwei Liter", true, "2026-12-01T10:00:00Z")]);
    app.set_languages(&["de"], "de");
    app.expect(Role::Label, "Wählen Sie eine Notiz oder legen Sie eine neue an");
    assert_eq!(app.find(Role::ListItem, "Milch").description(), "Angeheftet. Zwei Liter");
    app.expect(Role::List, "Notes");
}
