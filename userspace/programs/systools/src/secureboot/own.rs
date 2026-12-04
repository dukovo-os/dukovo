// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The owner's own keys (ADR 0967; design 1.2 step 1b, 5.3): the folder
//! `secureboot keys create` keeps them in, and the note `secureboot enroll
//! own` leaves there, which says whether Dukovo's signature alone still
//! starts a program here.
//!
//! When it does not, everything that writes a boot program on the EFI
//! system partitions (a stage's slot folder, a newer boot manager, a newer
//! Rescue) holds it until `secureboot sign` adds the owner's signature:
//! the firmware would refuse it before.

use std::io;
use std::path::Path;

/// The folder of the owner's keys and the note, root's alone.
pub const STATE: &str = "/system/state/secureboot";

/// The note's name in [`STATE`].
pub const NOTE: &str = "own";

/// The note's text when Dukovo's certificate stayed in db.
const KEEP_DUKOVO: &str = "keep-dukovo";

/// What `enroll own` put in db, as its note says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enrolled {
    /// The owner's db certificate without Dukovo's: a program starts only
    /// once the owner signs it.
    Alone,
    /// The owner's beside Dukovo's: Dukovo's signature still starts a
    /// program, and updates need nothing more.
    KeepDukovo,
}

impl Enrolled {
    fn text(self) -> &'static str {
        match self {
            Enrolled::Alone => "alone\n",
            Enrolled::KeepDukovo => "keep-dukovo\n",
        }
    }
}

/// What the note in `state` says; `None` when there is none, which is a
/// machine without the owner's own keys. A note that does not read as
/// [`Enrolled::KeepDukovo`] is [`Enrolled::Alone`], which holds updates
/// for the owner's signature: that is safe either way, where the other
/// guess may leave a program the firmware refuses.
#[must_use]
pub fn enrolled(state: &Path) -> Option<Enrolled> {
    let note = state.join(NOTE);
    match std::fs::read_to_string(&note) {
        Ok(text) if text.trim() == KEEP_DUKOVO => Some(Enrolled::KeepDukovo),
        Ok(_) => Some(Enrolled::Alone),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(Enrolled::Alone),
    }
}

/// Whether a boot program signed by Dukovo alone waits for `secureboot
/// sign` before it is offered at startup, on this machine.
#[must_use]
pub fn holds_for_signature() -> bool {
    enrolled(Path::new(STATE)) == Some(Enrolled::Alone)
}

/// Leaves the note in `state`, which exists, after an enrollment of the
/// owner's keys.
///
/// # Errors
///
/// If it cannot be written.
pub fn note(state: &Path, enrolled: Enrolled) -> io::Result<()> {
    crate::util::replace_whole(&state.join(NOTE), enrolled.text(), 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secureboot::fixtures;

    #[test]
    fn no_note_is_no_own_keys_and_a_note_says_which_way() {
        let state = fixtures::scratch("own-note");
        assert_eq!(enrolled(&state), None);
        note(&state, Enrolled::KeepDukovo).unwrap();
        assert_eq!(enrolled(&state), Some(Enrolled::KeepDukovo));
        note(&state, Enrolled::Alone).unwrap();
        assert_eq!(enrolled(&state), Some(Enrolled::Alone));
    }

    #[test]
    fn a_note_that_does_not_read_holds_updates() {
        let state = fixtures::scratch("own-odd-note");
        std::fs::write(state.join(NOTE), "keep dukovo, please").unwrap();
        assert_eq!(enrolled(&state), Some(Enrolled::Alone));
        let unreadable = fixtures::scratch("own-unreadable-note");
        std::fs::create_dir(unreadable.join(NOTE)).unwrap();
        assert_eq!(enrolled(&unreadable), Some(Enrolled::Alone));
    }
}
