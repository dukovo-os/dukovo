// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Notes app with a million notes, held to the budgets of section 44.1:
//! the list shows and scrolls within a frame's budget, and a change to one
//! note's title costs each window one note's place, however many notes there
//! are.
//!
//! Costs are counted, never timed: a window's `place` calls (`listing::placed`),
//! the rows its list describes (`window::described`), and the positions of
//! its list that a change moves. A frame's build time is printed for
//! whoever reads the log, and never asserted, as a loaded machine or a debug
//! build changes it tenfold.

use std::time::Duration;

use dukui::Keys;
use dukui::layout::Vector;
use dukui::testing::{self, Role, TestApp};

use crate::library::{Library, NoteCommand};
use crate::listing::{NoteList, placed};
use crate::order::NoteSection;
use crate::store::{Note, NoteId, NoteStore};
use crate::tests::{at, loaded};
use crate::window::{NotesCommand, described, notes_app};

/// A million, the size of the largest library the design holds to its
/// budgets.
const MILLION: u64 = 1_000_000;

/// How often a note is pinned: every thousandth.
const PIN_EVERY: u64 = 1_000;

/// How long after the note before it each note changed.
const APART: Duration = Duration::from_secs(10);

/// `count` notes, numbered from 1, called "Note 1" and on. Each changed
/// ten seconds after the one before, so a million notes span 116 days, and
/// every thousandth is pinned.
fn many_notes(count: u64) -> Vec<Note> {
    let first = at("2026-01-01T00:00:00Z");
    (1..=count)
        .map(|id| Note {
            title: format!("Note {id}"),
            pinned: id % PIN_EVERY == 0,
            changed: first
                .checked_add(APART * u32::try_from(id).expect("a test count fits in 32 bits"))
                .expect("a test instant is before the year 9999"),
            ..Note::new(NoteId(id), first)
        })
        .collect()
}

/// The sections `count` notes of `many_notes` fall under: the pinned notes,
/// and a day for each day their changes span.
fn sections_of(count: u64) -> usize {
    let days = count * APART.as_secs() / (24 * 60 * 60) + 1;
    1 + usize::try_from(days).expect("a test count of days fits a usize")
}

/// The app over a million notes, read, with a small window.
fn million_notes_app() -> TestApp {
    let mut app = TestApp::new(notes_app(NoteStore::in_memory(many_notes(MILLION))));
    app.resize(400, 300);
    app.settle();
    app
}

#[test]
fn a_million_notes_list_and_scroll_within_a_frame_s_budget() {
    let mut app = million_notes_app();
    let shown = app.find(Role::List, "Notes").items();
    assert!(
        shown.len() < 200,
        "a million notes describe a screen around the view: {}",
        shown.len()
    );
    assert_eq!(shown.first().map(String::as_str), Some("Note 1000000"));
    assert_eq!(app.find(Role::Heading, "Pinned").description(), "1,000 items");

    let rows = described();
    let times = app.frame_times(|app| {
        app.click(Role::ListItem, "Note 1000000");
        app.press("End");
        for _ in 0..10 {
            app.scroll(Role::List, "Notes", Vector::new(0.0, -120.0));
        }
    });
    let frames = times.count();
    assert!(frames > 0);
    println!("a million notes: {frames} frames, build p99 {:?}", times.build_p99());
    // A frame describes the screens around the view at most, whatever the
    // length of the list.
    let described = described() - rows;
    assert!(
        described <= frames * shown.len(),
        "{described} rows described in {frames} frames of at most {} rows",
        shown.len()
    );
    // The view moved to the end of the list: the newest notes are gone and
    // the oldest are near the view's top.
    let after = app.find(Role::List, "Notes").items();
    app.expect_none(Role::ListItem, "Note 1000000");
    let first: u64 = after
        .first()
        .and_then(|name| name.strip_prefix("Note "))
        .and_then(|number| number.parse().ok())
        .expect("a note's row is named for its title");
    assert!(first < 1_000, "the first row shown is {:?}", after.first());
    app.expect(Role::ListItem, "Note 1");
}

#[test]
fn opening_the_oldest_of_a_million_notes_scrolls_the_list_to_it() {
    let mut app = million_notes_app();
    app.expect_none(Role::ListItem, "Note 1");
    app.run(NotesCommand::Open(NoteId(1)));
    app.settle();
    assert!(app.find(Role::ListItem, "Note 1").is_selected());
    app.expect_none(Role::ListItem, "Note 1000000");
}

#[test]
fn a_title_changed_in_a_million_notes_places_one_note_and_its_save_places_none() {
    let mut app = million_notes_app();
    // The oldest pinned note, which the change brings to the top of the list.
    let note = NoteId(PIN_EVERY);
    let before = (placed(), described());
    let times = app.frame_times(|app| {
        app.run(NoteCommand::SetTitle { note, title: "Plans for May".into() });
        app.settle();
    });
    assert_eq!(
        placed() - before.0,
        1,
        "the change places its note, and the save that follows none"
    );
    assert!(times.count() > 0);
    println!("a million notes, one title changed: build p99 {:?}", times.build_p99());
    assert!(
        described() - before.1 <= times.count() * 200,
        "{} rows described in {} frames",
        described() - before.1,
        times.count()
    );
    app.expect(Role::ListItem, "Plans for May");
}

/// What one title change costs `windows` lists of `count` notes: how many
/// notes each placed, and how many positions of its list moved.
fn cost_of_a_title_change(count: u64, windows: usize) -> (Vec<usize>, Vec<usize>) {
    let mut library = Library::new(NoteStore::in_memory(Vec::new()));
    testing::run(&mut library, loaded(many_notes(count)));
    let mut lists: Vec<NoteList> = (0..windows)
        .map(|_| {
            let mut list = NoteList::new();
            list.place_all(&library);
            list
        })
        .collect();
    let before: Vec<Keys<NoteId>> = lists.iter().map(NoteList::keys).collect();

    // The oldest note becomes the newest: it moves the whole list's length.
    let rename = NoteCommand::SetTitle { note: NoteId(1), title: "Plans for May".into() };
    let touched = Keys::from(testing::run(&mut library, rename).touched::<NoteId>());
    let (mut places, mut moved) = (Vec::new(), Vec::new());
    for (list, before) in lists.iter_mut().zip(&before) {
        let started = placed();
        list.place(&library, &touched);
        places.push(placed() - started);
        let ranges = list.keys().changes_since(before).expect("both lists are of one order");
        moved.push(ranges.iter().map(ExactSizeIterator::len).sum());
    }
    (places, moved)
}

#[test]
fn a_title_change_costs_two_windows_the_same_with_a_million_notes_as_with_a_thousand() {
    let (small_places, small_moved) = cost_of_a_title_change(1_000, 2);
    let (large_places, large_moved) = cost_of_a_title_change(MILLION, 2);
    assert_eq!(small_places, [1, 1]);
    assert_eq!(large_places, [1, 1]);
    // A change finds its note's old and new place in the tree, so only the
    // leaves the note leaves and enters differ, each at most 64 keys wide.
    for moved in small_moved.iter().chain(&large_moved) {
        assert!((1..=2 * 64).contains(moved), "{moved} positions moved");
    }
}

#[test]
fn a_million_notes_fall_under_a_section_for_each_day_and_one_for_the_pinned() {
    let mut library = Library::new(NoteStore::in_memory(Vec::new()));
    testing::run(&mut library, loaded(many_notes(MILLION)));
    let mut list = NoteList::new();
    list.place_all(&library);
    let sections = list.sections();
    assert_eq!(sections.len(), sections_of(MILLION));
    assert_eq!(sections.iter().map(|(_, notes)| notes).sum::<usize>(), list.len());
    assert_eq!(sections[0], (NoteSection::Pinned, usize::try_from(MILLION / PIN_EVERY).unwrap()));
}
