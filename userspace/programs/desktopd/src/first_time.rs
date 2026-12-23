// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one notice of the first time: how to begin for a new person, and
//! what moved for one who used the window server's own desktop.
//!
//! The person is told apart by what that desktop kept in their home folder,
//! windowd.json(5) or the places of their windows. Once the notice has
//! shown, a file in `~/.local/state/desktopd/` keeps it from showing again.

use std::io;
use std::path::Path;

use crate::store;

/// The mark that the notice has shown, below the home folder.
pub const SHOWN: &str = ".local/state/desktopd/first-time";

/// What the window server's own desktop left below the home folder.
const BEFORE: [&str; 2] = [".config/windowd.json", ".config/windowd-session.json"];

/// Which notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// For a new person.
    New,
    /// For one who used the window server's own desktop.
    Moved,
}

/// The notice to show the person whose home folder is `home`, if it has not
/// shown. It is asked before the window server has kept anything of this
/// session.
#[must_use]
pub fn due(home: &Path) -> Option<Notice> {
    if home.join(SHOWN).exists() {
        return None;
    }
    let before = BEFORE.iter().any(|file| home.join(file).exists());
    Some(if before { Notice::Moved } else { Notice::New })
}

/// Keeps that the notice has shown.
///
/// # Errors
///
/// Why that cannot be kept; the notice then shows again.
pub fn shown(home: &Path) -> io::Result<()> {
    store::replace(&home.join(SHOWN), b"")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn each_person_gets_their_notice_once() {
        for (kept, notice) in [
            (None, Notice::New),
            (Some(BEFORE[0]), Notice::Moved),
            (Some(BEFORE[1]), Notice::Moved),
        ] {
            let home = crate::scratch::folder("first");
            if let Some(file) = kept {
                fs::create_dir_all(home.join(".config")).unwrap();
                fs::write(home.join(file), "{}").unwrap();
            }
            assert_eq!(due(&home), Some(notice), "{kept:?}");
            assert_eq!(due(&home), Some(notice), "asking is not showing");
            shown(&home).unwrap();
            assert_eq!(due(&home), None);
            fs::remove_dir_all(home).unwrap();
        }
    }
}
