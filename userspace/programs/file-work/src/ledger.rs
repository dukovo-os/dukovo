// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ledgers: files in a person's home with a line for each thing that came to
//! its place, for whoever has to know that when the thing itself may be
//! gone, or renamed, or in the Trash. "Bring in photos" goes by one: a photo
//! that was brought in once does not count as new again.
//!
//! Whoever asks docd(8) for a copy or a move names a ledger
//! ([`Work::ledger`](crate::ask::Work::ledger)) and gives each file an
//! entry ([`Item::entry`](crate::plan::Item::entry)), whose words are its
//! own. The job adds the entry once the file is whole at its place, written
//! out and, if copies are checked, read back; a move takes the old file away
//! after that. So a file that has an entry did come, whatever happened to
//! the power, and one that is gone from its old place has one.
//!
//! A ledger only grows:
//! - A job that was cut off and goes on may add an entry a second time, so
//!   two that are the same count as one.
//! - Undoing the job takes none out: what was brought in and taken back does
//!   not come again by itself.
//! - A line can be cut short by a full disk or a power cut. The next entry
//!   begins on a line of its own all the same, and a reader passes over what
//!   it cannot read.

use crate::join;

/// The folder of the ledgers in a home.
const FOLDER: &str = ".local/state/files/ledgers";

/// The most bytes an entry has.
pub const ENTRY_MAX: usize = 4096;

/// The path of the ledger `name` of the person with this home.
#[must_use]
pub fn path(home: &str, name: &str) -> String {
    join(&join(home, FOLDER), name)
}

/// Whether a ledger can have this name: one part of a path, not hidden.
#[must_use]
pub fn is_name(name: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '-';
    !name.is_empty() && name.len() <= 64 && name.chars().all(is_part)
}

/// Whether this can be an entry: one line, and not a long one.
#[must_use]
pub fn is_entry(entry: &str) -> bool {
    !entry.is_empty() && entry.len() <= ENTRY_MAX && !entry.contains(['\n', '\0'])
}

#[cfg(test)]
mod tests {
    use super::{ENTRY_MAX, is_entry, is_name, path};

    #[test]
    fn a_name_leads_to_no_other_folder_and_an_entry_is_a_line() {
        assert_eq!(path("/users/dana", "photos"), "/users/dana/.local/state/files/ledgers/photos");
        assert!(is_name("photos") && is_name("photos-2"));
        for name in ["", ".", "..", ".photos", "a/b", "/a", "a b", "\u{e9}", &"a".repeat(65)] {
            assert!(!is_name(name), "{name:?}");
        }
        assert!(is_entry("{\"name\":\"a b\"}") && is_entry(&"a".repeat(ENTRY_MAX)));
        for entry in ["", "a\nb", "a\n", "a\0", &"a".repeat(ENTRY_MAX + 1)] {
            assert!(!is_entry(entry), "{entry:?}");
        }
    }
}
