// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a note goes in a window's list (appendix A.1 and A.2): the order a
//! person picks, the sort key a `Sorted` keeps each note by, and the section
//! each key falls in.
//!
//! The sections follow the order: pinned notes, then a section for each day
//! in the newest-first order. In the title order only the pinned notes are
//! set apart, since titles do not keep a day's notes together.

use std::cmp::Reverse;

use dukui::{CommandArg, DateTime};

use crate::store::{Note, NoteId};

/// How the list of notes is sorted. Pinned notes come first in either order.
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteOrder {
    /// The note changed last first.
    #[default]
    Changed,
    /// By title, in the order of the letters' lowercase forms.
    Title,
}

/// Where a note sorts: pinned notes first, then in the order, then by ID, so
/// no two notes sort the same.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NoteSortKey {
    pinned: Reverse<bool>,
    within: Within,
    id: NoteId,
}

/// A note's place among the notes of its pin state.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Within {
    Newest(Reverse<DateTime>),
    /// The title in lowercase. DukUI has no collation yet (section 14.3), so
    /// titles compare by their lowercase letters, and titles that differ
    /// by case alone sort by the notes' IDs.
    Title(String),
}

/// The group of a list a note is shown under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NoteSection {
    /// The notes pinned to the top.
    Pinned,
    /// The notes last changed on one day, as `2026-12-12`. DukUI has no
    /// time zones until section 14.3, so the day is the one in UTC.
    Day(String),
    /// The notes that are not pinned, in an order that does not group them
    /// by day.
    Rest,
}

impl NoteOrder {
    /// Where `note` sorts in this order.
    pub fn sort_key(self, note: &Note) -> NoteSortKey {
        let within = match self {
            NoteOrder::Changed => Within::Newest(Reverse(note.changed)),
            NoteOrder::Title => Within::Title(note.title.to_lowercase()),
        };
        NoteSortKey { pinned: Reverse(note.pinned), within, id: note.id }
    }
}

impl NoteSortKey {
    /// The section a note with this key is listed under.
    pub fn section(&self) -> NoteSection {
        let Reverse(pinned) = self.pinned;
        if pinned {
            return NoteSection::Pinned;
        }
        match &self.within {
            Within::Newest(Reverse(changed)) => NoteSection::Day(day_of(*changed)),
            Within::Title(_) => NoteSection::Rest,
        }
    }
}

/// The calendar day of `instant` in UTC, as RFC 3339 writes it.
fn day_of(instant: DateTime) -> String {
    let text = instant.to_string();
    let (day, _) = text.split_once('T').expect("an RFC 3339 instant names a time of day");
    day.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u64, title: &str, changed: &str, pinned: bool) -> Note {
        let changed: DateTime = changed.parse().expect("a test instant is RFC 3339");
        Note { title: title.to_owned(), pinned, ..Note::new(NoteId(id), changed) }
    }

    fn order_of(order: NoteOrder, notes: &[Note]) -> Vec<u64> {
        let mut sorted: Vec<&Note> = notes.iter().collect();
        sorted.sort_by_key(|note| order.sort_key(note));
        sorted.iter().map(|note| note.id.0).collect()
    }

    #[test]
    fn the_changed_order_puts_pinned_notes_first_then_the_newest() {
        let notes = [
            note(1, "Old", "2026-12-01T08:00:00Z", false),
            note(2, "New", "2026-12-03T08:00:00Z", false),
            note(3, "Pinned and old", "2026-11-01T08:00:00Z", true),
        ];
        assert_eq!(order_of(NoteOrder::Changed, &notes), [3, 2, 1]);
    }

    #[test]
    fn the_title_order_ignores_case_and_keeps_pinned_notes_first() {
        let notes = [
            note(1, "banana", "2026-12-01T08:00:00Z", false),
            note(2, "Apple", "2026-12-01T08:00:00Z", false),
            note(3, "Cherry", "2026-12-01T08:00:00Z", true),
        ];
        assert_eq!(order_of(NoteOrder::Title, &notes), [3, 2, 1]);
    }

    #[test]
    fn titles_that_differ_by_case_alone_sort_by_id() {
        let notes = [
            note(9, "apple", "2026-12-01T08:00:00Z", false),
            note(4, "Apple", "2026-12-01T08:00:00Z", false),
            note(6, "APPLE", "2026-12-01T08:00:00Z", false),
        ];
        assert_eq!(order_of(NoteOrder::Title, &notes), [4, 6, 9]);
    }

    #[test]
    fn notes_alike_in_everything_else_sort_by_id() {
        let notes = [
            note(7, "Same", "2026-12-01T08:00:00Z", false),
            note(5, "Same", "2026-12-01T08:00:00Z", false),
        ];
        assert_eq!(order_of(NoteOrder::Changed, &notes), [5, 7]);
        assert_eq!(order_of(NoteOrder::Title, &notes), [5, 7]);
    }

    #[test]
    fn a_key_falls_under_pinned_or_the_day_it_changed() {
        let day = |pinned| {
            NoteOrder::Changed.sort_key(&note(1, "A", "2026-12-12T23:59:59Z", pinned)).section()
        };
        assert_eq!(day(false), NoteSection::Day("2026-12-12".to_owned()));
        assert_eq!(day(true), NoteSection::Pinned);
    }

    #[test]
    fn the_title_order_has_one_section_besides_the_pinned_one() {
        let section = |pinned| {
            NoteOrder::Title.sort_key(&note(1, "A", "2026-12-12T08:00:00Z", pinned)).section()
        };
        assert_eq!(section(false), NoteSection::Rest);
        assert_eq!(section(true), NoteSection::Pinned);
    }

    #[test]
    fn the_day_changes_at_midnight_in_utc() {
        let day = |instant| NoteOrder::Changed.sort_key(&note(1, "A", instant, false)).section();
        assert_ne!(day("2026-12-12T23:59:59Z"), day("2026-12-13T00:00:00Z"));
    }
}
