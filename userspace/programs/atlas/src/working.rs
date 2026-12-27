// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the rows look that work is under way on: those that are being deleted
//! for good are dimmed, and stand there until they are gone from the drive.

use file_kit::work::{Asked, Working};

use crate::halves::Halves;

/// Dims the rows of `halves` that `working` is deleting for good.
pub fn mark(working: &Working, halves: &mut Halves) {
    for asked in working.deleting() {
        for rows in halves.rows_of(&asked.place) {
            rows.begin_deleting(asked.job, asked.rows.iter().cloned());
        }
    }
}

/// Has the rows of `halves` that `asked` did not delete stand as the others
/// do.
pub fn unmark(asked: &Asked, halves: &mut Halves) {
    if asked.deletes() {
        for rows in halves.rows_of(&asked.place) {
            rows.end_deleting_of(&asked.rows);
        }
    }
}
