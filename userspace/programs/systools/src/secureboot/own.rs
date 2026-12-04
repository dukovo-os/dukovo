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

use authenticode::pe;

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

/// The most of a boot program read back from a partition: more than any
/// program of this system or Windows, and room for the signatures added
/// to it.
pub(crate) const PROGRAM_MOST: usize = 64 << 20;

/// Whether `held`, a boot program as a partition holds it, is the program
/// `release` is: the same bytes, or the same program with signatures
/// added to it. Both are PE files whose bytes without signatures are
/// equal, and every signature of `release` is among `held`'s, which is how
/// a file `secureboot sign` added the owner's signature to stays the
/// release's, and is never written again for that signature alone.
#[must_use]
pub fn signed_alike(held: &[u8], release: &[u8]) -> bool {
    if held == release {
        return true;
    }
    let (Ok(held_bare), Ok(release_bare)) = (pe::strip(held), pe::strip(release)) else {
        return false;
    };
    if held_bare != release_bare {
        return false;
    }
    let (Ok(held_signatures), Ok(wanted)) = (pe::signatures(held), pe::signatures(release)) else {
        return false;
    };
    wanted.iter().all(|signature| held_signatures.contains(signature))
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

/// What the tests of every writer that compares a boot program with the
/// release's need, which `secureboot::fixtures` keeps from other modules.
#[cfg(test)]
pub(crate) mod testing {
    use authenticode::auth2::Time;
    use authenticode::{pe, pkcs7};

    pub(crate) use crate::secureboot::fixtures::{program, scratch, signed};

    /// `image` with a second signature, made by a key other than the test
    /// key, as the owner's is.
    pub(crate) fn signed_again(image: &[u8]) -> Vec<u8> {
        let made = Time { year: 2026, month: 12, day: 4, hour: 0, minute: 0, second: 0 };
        let owner = crate::secureboot::keygen::machine_key(made).unwrap();
        let hash = pe::image_hash(image).unwrap();
        let signature = pkcs7::authenticode(&hash, &owner, &[]).unwrap();
        pe::add_signature(image, &signature).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::signed_again;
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

    #[test]
    fn a_program_the_owner_signed_beside_dukovos_signature_is_the_release() {
        let release = fixtures::signed(&fixtures::program(1));
        let owned = signed_again(&release);
        assert_ne!(owned, release);
        assert!(signed_alike(&owned, &release));
        assert!(signed_alike(&release, &release));
        let twice = signed_again(&owned);
        assert!(signed_alike(&twice, &release));
        assert!(signed_alike(&twice, &owned));
    }

    #[test]
    fn a_program_that_lacks_a_signature_of_the_release_or_is_another_is_not() {
        let release = fixtures::signed(&fixtures::program(1));
        let owned = signed_again(&release);
        // The release carries a signature that the held file does not.
        assert!(!signed_alike(&release, &owned));
        let bare = fixtures::program(1);
        assert!(!signed_alike(&bare, &release));
        // Another program, signed alike, differs without signatures.
        let other = signed_again(&fixtures::signed(&fixtures::program(2)));
        assert!(!signed_alike(&other, &release));
    }

    #[test]
    fn what_is_no_program_is_the_release_only_when_the_bytes_are_equal() {
        assert!(signed_alike(b"kernel", b"kernel"));
        assert!(!signed_alike(b"kernel", b"kernex"));
        assert!(!signed_alike(b"", fixtures::program(1).as_slice()));
        let release = fixtures::signed(&fixtures::program(1));
        assert!(!signed_alike(b"grub", &release));
        assert!(!signed_alike(&release, b"grub"));
    }

    #[test]
    fn an_unsigned_release_is_held_by_the_same_program_with_any_signatures() {
        let release = fixtures::program(3);
        assert!(signed_alike(&fixtures::signed(&release), &release));
    }
}
