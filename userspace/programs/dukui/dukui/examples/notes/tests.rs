// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model and the preferences run alone with `dukui::testing`. When one
//! fails, read `Effects`' `Debug` output first: it lists what the command
//! asked for.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use dukui::{CommandState, DateTime, Keys, Model, Origin, Priority, Reason, Text, testing};

use crate::library::{Library, NoteCommand};
use crate::order::NoteOrder;
use crate::prefs::{NotesPrefs, NotesPrefsCommand};
use crate::store::{Found, Note, NoteId, NoteStore, StoreError};

pub(crate) fn at(text: &str) -> DateTime {
    text.parse().expect("a test instant is RFC 3339")
}

/// Groceries, Plans and Recipes, in that order.
pub(crate) fn sample_notes() -> Vec<Note> {
    let made = at("2026-12-01T08:00:00Z");
    ["Groceries", "Plans", "Recipes"]
        .into_iter()
        .zip(1..)
        .map(|(title, id)| Note { title: title.to_owned(), ..Note::new(NoteId(id), made) })
        .collect()
}

/// A library that has read `notes` from its store.
pub(crate) fn loaded_library(notes: Vec<Note>) -> Library {
    let mut library = Library::new(NoteStore::in_memory(notes.clone()));
    testing::run(&mut library, loaded(notes));
    library
}

/// The output of a future that never waits, as every call of the in-memory
/// store is.
fn ready<F: Future>(future: F) -> F::Output {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the in-memory store waited"),
    }
}

/// What the library hears when it has read `notes` from disk.
pub(crate) fn loaded(notes: Vec<Note>) -> NoteCommand {
    NoteCommand::Loaded(Ok(Found { notes, unread: 0 }).into())
}

pub(crate) fn delete(note: NoteId) -> NoteCommand {
    NoteCommand::Delete { notes: [note].into() }
}

fn failed_write(note: NoteId, error: StoreError) -> NoteCommand {
    NoteCommand::Written { note, result: Err(error).into() }
}

#[test]
fn loading_fills_the_library_and_touches_everything() {
    let notes = sample_notes();
    let mut library = Library::new(NoteStore::in_memory(notes.clone()));
    assert!(!library.ready());

    let effects = testing::run(&mut library, loaded(notes.clone()));

    assert!(library.ready());
    assert_eq!(library.notes.len(), 3);
    assert_eq!(library.notes[&NoteId(2)], notes[1]);
    assert!(effects.touched_all());
    assert!(effects.tasks().is_empty());
    assert_eq!(effects.failed(), None);
}

#[test]
fn a_failed_load_is_kept_and_the_library_is_ready() {
    let mut library = Library::new(NoteStore::in_memory(Vec::new()));

    testing::run(&mut library, NoteCommand::Loaded(Err(StoreError::Unreadable).into()));

    assert_eq!(library.load_error, Some(StoreError::Unreadable));
    assert!(library.notes.is_empty());
    assert!(library.ready());
}

// ANCHOR: test
#[test]
fn new_replies_with_a_seeded_id_and_writes_the_note() {
    let mut library = loaded_library(sample_notes());

    let effects = testing::run(&mut library, NoteCommand::New);

    let id = effects.reply::<NoteId>().expect("New answers with the note's ID");
    assert_eq!(library.notes[&id], Note::new(id, at("2026-12-12T12:00:00Z")));
    assert_eq!(effects.touched::<NoteId>(), [id]);
    assert_eq!(effects.undo_step(), [delete(id)]);
    let [task] = effects.tasks() else { panic!("one write: {effects:?}") };
    assert_eq!(task.key::<NoteId>(), Some(id));
    assert_eq!(task.key::<u64>(), None);
    assert_eq!(task.priority(), Priority::UserInitiated);
    assert!(!task.reports_progress());

    let mut other = loaded_library(sample_notes());
    let again = testing::run(&mut other, NoteCommand::New);
    assert_eq!(again.reply::<NoteId>(), Some(id), "the generator is seeded the same every run");
}

// ANCHOR_END: test

#[test]
#[should_panic(expected = "the reply is not a ")]
fn a_reply_of_another_type_is_a_test_error() {
    let mut library = loaded_library(Vec::new());
    let effects = testing::run(&mut library, NoteCommand::New);
    let _ = effects.reply::<String>();
}

#[test]
fn delete_records_an_undo_step_that_restores() {
    let notes = sample_notes();
    let mut library = loaded_library(notes.clone());
    let groceries = notes[0].clone();

    let effects = testing::run(&mut library, delete(groceries.id));

    assert!(!library.notes.contains_key(&groceries.id));
    assert_eq!(effects.undo_step(), [NoteCommand::Restore(vec![groceries.clone()])]);
    assert_eq!(effects.touched::<NoteId>(), [groceries.id]);

    let [restore] = effects.undo_step() else { unreachable!() };
    let undone = testing::run(&mut library, restore.clone());
    assert_eq!(library.notes[&groceries.id], groceries);
    assert_eq!(undone.undo_step(), [delete(groceries.id)]);
}

#[test]
fn deleting_writes_by_removing_the_file() {
    let notes = sample_notes();
    let mut library = loaded_library(notes.clone());
    let effects = testing::run(&mut library, delete(NoteId(1)));
    let [task] = effects.tasks() else { panic!("one write: {effects:?}") };
    assert_eq!(task.key::<NoteId>(), Some(NoteId(1)));
    assert!(task.latest(), "the write is `.latest`, so a newer one replaces it");
    assert_eq!(task.priority(), Priority::UserInitiated, "the person's chain sets the priority");
}

#[test]
fn pinning_records_the_old_state() {
    let mut library = loaded_library(sample_notes());
    let pin = NoteCommand::SetPinned { note: NoteId(2), pinned: true };

    let effects = testing::run(&mut library, pin);

    assert!(library.notes[&NoteId(2)].pinned);
    assert_eq!(effects.undo_step(), [NoteCommand::SetPinned { note: NoteId(2), pinned: false }]);
    assert_eq!(effects.touched::<NoteId>(), [NoteId(2)]);
}

#[test]
fn title_and_text_undo_with_their_old_values_and_write_the_newest() {
    let mut library = loaded_library(sample_notes());
    let title = NoteCommand::SetTitle { note: NoteId(3), title: "Dinners".into() };
    let text = NoteCommand::SetText { note: NoteId(3), text: "Soup".into() };

    let renamed = testing::run(&mut library, title);
    let written = testing::run(&mut library, text);

    assert_eq!(library.notes[&NoteId(3)].title, "Dinners");
    assert_eq!(library.notes[&NoteId(3)].text, "Soup");
    assert_eq!(
        renamed.undo_step(),
        [NoteCommand::SetTitle { note: NoteId(3), title: "Recipes".into() }]
    );
    assert_eq!(
        written.undo_step(),
        [NoteCommand::SetText { note: NoteId(3), text: String::new() }]
    );
    for effects in [&renamed, &written] {
        let [task] = effects.tasks() else { panic!("one write: {effects:?}") };
        assert_eq!(task.key::<NoteId>(), Some(NoteId(3)), "`.latest(note)` keys the write");
        assert!(task.latest(), "a write is `.latest`, not `.replacing`");
    }

    let [inverse] = written.undo_step() else { unreachable!() };
    testing::run(&mut library, inverse.clone());
    assert_eq!(library.notes[&NoteId(3)].text, "");
}

#[test]
fn a_write_that_fails_marks_the_note_unsaved_and_fails_the_command() {
    let mut library = loaded_library(sample_notes());

    let effects = testing::run(&mut library, failed_write(NoteId(1), StoreError::DiskFull));

    assert_eq!(effects.failed(), Some(StoreError::DiskFull.reason()));
    assert!(library.unsaved.contains(&NoteId(1)));
    assert_eq!(library.save_error, Some(StoreError::DiskFull));

    let saved =
        testing::run(&mut library, NoteCommand::Written { note: NoteId(1), result: Ok(()).into() });
    assert_eq!(saved.failed(), None);
    assert!(library.unsaved.is_empty());
    assert_eq!(library.save_error, None);
}

#[test]
fn one_failed_write_stays_while_another_note_is_unsaved() {
    let mut library = loaded_library(sample_notes());
    testing::run(&mut library, failed_write(NoteId(1), StoreError::DiskFull));
    testing::run(&mut library, failed_write(NoteId(2), StoreError::DiskFull));

    testing::run(&mut library, NoteCommand::Written { note: NoteId(1), result: Ok(()).into() });

    assert_eq!(library.unsaved.len(), 1);
    assert!(library.save_error.is_some());
}

#[test]
fn save_again_writes_each_unsaved_note_once() {
    let mut library = loaded_library(sample_notes());
    testing::run(&mut library, failed_write(NoteId(1), StoreError::DiskFull));
    testing::run(&mut library, failed_write(NoteId(3), StoreError::DiskFull));

    let effects = testing::run(&mut library, NoteCommand::SaveAgain);

    let mut keyed: Vec<NoteId> =
        effects.tasks().iter().filter_map(testing::SpawnedTask::key::<NoteId>).collect();
    keyed.sort();
    assert_eq!(keyed, [NoteId(1), NoteId(3)]);
    assert!(library.unsaved.is_empty());
    assert!(effects.undo_step().is_empty());
}

#[test]
fn command_state_refuses_what_cannot_run() {
    let mut library = Library::new(NoteStore::in_memory(sample_notes()));
    let loading = library.command_state(&NoteCommand::New);
    assert_eq!(loading.reason(), Some(&Text::message("note-still-loading")));
    assert!(!loading.is_available() && !loading.is_gone());

    testing::run(&mut library, loaded(sample_notes()));
    assert!(library.command_state(&NoteCommand::New).is_available());

    let nothing = library.command_state(&NoteCommand::Delete { notes: Keys::new() });
    assert_eq!(nothing.reason(), Some(&Text::message("note-nothing-selected")));
    assert!(!nothing.is_gone());

    let gone = library.command_state(&delete(NoteId(9)));
    assert_eq!(gone, CommandState::gone(Text::message("note-missing")));
    for command in [
        NoteCommand::SetPinned { note: NoteId(9), pinned: true },
        NoteCommand::SetTitle { note: NoteId(9), title: String::new() },
        NoteCommand::SetText { note: NoteId(9), text: String::new() },
    ] {
        assert!(library.command_state(&command).is_gone(), "{command:?}");
    }

    let saved = library.command_state(&NoteCommand::SaveAgain);
    assert_eq!(saved.reason(), Some(&Text::message("note-all-saved")));
}

#[test]
#[should_panic(expected = "note.new is refused by command_state")]
fn run_fails_for_a_command_that_is_still_loading() {
    let mut library = Library::new(NoteStore::in_memory(sample_notes()));
    testing::run(&mut library, NoteCommand::New);
}

#[test]
#[should_panic(expected = "note.delete is refused by command_state")]
fn run_fails_for_nothing_selected() {
    let mut library = loaded_library(sample_notes());
    testing::run(&mut library, NoteCommand::Delete { notes: Keys::new() });
}

#[test]
#[should_panic(expected = "note.set-title is refused by command_state")]
fn run_fails_for_a_note_that_is_gone() {
    let mut library = loaded_library(sample_notes());
    testing::run(&mut library, NoteCommand::SetTitle { note: NoteId(9), title: String::new() });
}

#[test]
fn an_internal_command_is_not_asked_of_command_state() {
    let mut library = Library::new(NoteStore::in_memory(Vec::new()));
    testing::run(&mut library, loaded(Vec::new()));
    assert!(library.loaded);
}

#[test]
fn run_at_fixes_the_clock() {
    let mut library = loaded_library(sample_notes());
    let when = at("2026-03-01T09:30:00Z");
    let title = |title: &str| NoteCommand::SetTitle { note: NoteId(1), title: title.into() };

    testing::run_at(&mut library, title("Shopping"), when);
    assert_eq!(library.notes[&NoteId(1)].changed, when);

    testing::run(&mut library, title("Errands"));
    assert_eq!(library.notes[&NoteId(1)].changed, at("2026-12-12T12:00:00Z"));
}

#[test]
fn run_as_sets_the_origin_its_chain_gives_tasks_their_priority() {
    let rename = || NoteCommand::SetTitle { note: NoteId(1), title: "Shopping".into() };
    let priority_as = |origin: Origin| {
        let mut library = loaded_library(sample_notes());
        let effects = testing::run_as(origin, &mut library, rename());
        effects.tasks()[0].priority()
    };

    assert_eq!(priority_as(Origin::client("Terminal")), Priority::UserInitiated);
    assert_eq!(priority_as(Origin::Person), Priority::UserInitiated);
    assert_eq!(priority_as(Origin::App), Priority::Utility);
}

#[test]
fn the_store_keeps_what_is_saved_until_it_is_made_to_fail() {
    let notes = sample_notes();
    let store = NoteStore::in_memory(notes.clone());
    assert_eq!(ready(store.load_all()), Ok(Found { notes: notes.clone(), unread: 0 }));

    let renamed = Note { title: "Shopping".into(), ..notes[0].clone() };
    assert_eq!(ready(store.save(renamed.clone())), Ok(()));
    assert_eq!(ready(store.remove(NoteId(2))), Ok(()));
    assert_eq!(store.saved(), [renamed, notes[2].clone()]);

    store.fail_with(Some(StoreError::DiskFull));
    assert_eq!(ready(store.save(notes[1].clone())), Err(StoreError::DiskFull));
    assert_eq!(ready(store.remove(NoteId(1))), Err(StoreError::DiskFull));
    assert_eq!(ready(store.load_all()), Err(StoreError::DiskFull));
    store.fail_with(None);
    assert_eq!(ready(store.remove(NoteId(1))), Ok(()));
}

#[test]
fn preview_lines_stay_in_range() {
    let prefs = NotesPrefs::default();
    assert!(!prefs.command_state(&NotesPrefsCommand::PreviewLines(7)).is_available());
}

#[test]
fn a_new_order_is_not_an_undo_step() {
    let mut prefs = NotesPrefs::default();
    let effects = testing::run(&mut prefs, NotesPrefsCommand::Order(NoteOrder::Title));
    assert_eq!(prefs.order, NoteOrder::Title);
    assert!(effects.undo_step().is_empty());
}
