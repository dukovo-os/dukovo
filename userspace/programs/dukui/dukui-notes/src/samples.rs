// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notes made in any number, the same ones for every program that asks, so
//! that the budget tests and the speed program hold the same library.

use std::time::Duration;

use dukui::DateTime;

use crate::store::{Note, NoteId};

/// How often a note is pinned: every thousandth.
pub const PIN_EVERY: u64 = 1_000;

/// How long after the note before it each note changed.
pub const APART: Duration = Duration::from_secs(10);

/// `count` notes, numbered from 1, called "Note 1" and on. Each changed
/// ten seconds after the one before, so a million notes span 116 days, and
/// every thousandth is pinned.
///
/// # Panics
///
/// If `count` is over `u32::MAX`, or the last note would have changed after
/// the year 9999.
pub fn many_notes(count: u64) -> Vec<Note> {
    let first: DateTime =
        "2026-01-01T00:00:00Z".parse().expect("the first note's time is written as RFC 3339");
    (1..=count)
        .map(|id| Note {
            title: format!("Note {id}"),
            pinned: id % PIN_EVERY == 0,
            changed: first
                .checked_add(APART * u32::try_from(id).expect("the count of notes fits in 32 bits"))
                .expect("the last note changed before the year 9999"),
            ..Note::new(NoteId(id), first)
        })
        .collect()
}
