// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a desktop came up, and what follows when one that a sign-in
//! started did not (desktop(1), ADR 0891).
//!
//! A desktop that starts at sign-in stands between a person and their
//! console's prompt. So it is not started where it would not show:
//!
//! - on a start with the kernel's word `no-desktop`, which the start
//!   menu's Troubleshooting gives (dukovo-boot(7));
//! - after a sign-in at which it did not come up: its window server
//!   was started as often as `desktop` starts one and ended each time,
//!   and none had shown a frame. `desktop` then leaves a note among the
//!   person's files, and their next sign-in starts no desktop while the
//!   note is there. A desktop that shows a frame, as one they start by
//!   hand does once what was wrong is put right, takes the note away.

use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

/// The kernel's command line (dukovo-boot(7)).
const COMMAND_LINE: &str = "/kernel/cmdline";

/// The word of the kernel's command line for a start without the
/// desktop.
const NO_DESKTOP: &str = "no-desktop";

/// The note of a desktop that did not come up at sign-in, from the
/// person's home folder.
pub const NOTE: &str = ".local/state/windowd/did-not-come-up";

/// What the note says to a person who reads it.
const NOTE_SAYS: &str = "\
The desktop was started when you signed in at a console, and did not
come up: its window server ended each time it was started, before it
showed anything. While this file is here, the desktop is not started
when you sign in. `desktop` starts it by hand, and takes this file
away once the desktop shows. `log desktop windowd` shows what was said.
";

/// What `desktop --signed-in` says on a start without the desktop.
pub const WITHOUT: &str = "This start is without the desktop, as the start menu's \
                           Troubleshooting asked. `desktop` starts it by hand.";

/// What `desktop --signed-in` says while the note is there.
pub const NOT_STARTED: &str = "The desktop did not come up when you last signed in, so it is not \
                               started now. `desktop` starts it by hand; `log desktop windowd` \
                               shows what was said.";

/// Whether the kernel's command line `line` has the word for a start
/// without the desktop, among the words before a lone `--`, which are
/// the kernel's.
fn without_desktop_in(line: &str) -> bool {
    line.split_ascii_whitespace().take_while(|&word| word != "--").any(|word| word == NO_DESKTOP)
}

/// Whether this start is one without the desktop.
pub fn without_desktop() -> bool {
    fs::read_to_string(COMMAND_LINE).is_ok_and(|line| without_desktop_in(&line))
}

/// The person's note, if the environment says where their home folder
/// is.
pub fn note() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(Path::new(&home).join(NOTE))
}

/// Leaves the note `note`, in a folder that is the person's alone.
fn leave(note: &Path) -> io::Result<()> {
    if let Some(folder) = note.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    fs::write(note, NOTE_SAYS)
}

/// What a desktop's keeper knows of whether the desktop came up.
#[derive(Debug, Default)]
pub struct CameUp {
    /// The person's note, if their home folder is known.
    note: Option<PathBuf>,
    /// Whether the person's sign-in started the desktop.
    at_sign_in: bool,
    /// Whether a window server of this desktop has shown a frame.
    shown: bool,
}

impl CameUp {
    /// Of a desktop whose person's note is `note`, which their sign-in
    /// started if `at_sign_in`.
    pub fn new(note: Option<PathBuf>, at_sign_in: bool) -> CameUp {
        CameUp { note, at_sign_in, shown: false }
    }

    /// A window server showed a frame: the desktop came up, and a note
    /// that it did not is taken away.
    pub fn shown(&mut self) {
        if self.shown {
            return;
        }
        self.shown = true;
        // No note is the usual case.
        let _ = self.note.as_deref().map(fs::remove_file);
    }

    /// The desktop ends because its window server ended each time it
    /// was started. If a sign-in started it and it never showed a
    /// frame, the note is left, and what to say of that is returned.
    pub fn gave_up(&self) -> Option<String> {
        if !self.at_sign_in || self.shown {
            return None;
        }
        let note = self.note.as_deref()?;
        Some(match leave(note) {
            Ok(()) => format!(
                "the desktop did not come up, so it is not started when you next sign in; \
                 `desktop` starts it by hand, and `log desktop windowd` shows what was said \
                 ({} is the note of it)",
                note.display()
            ),
            Err(why) => format!(
                "the desktop did not come up; {} could not be written ({why}), so your next \
                 sign-in starts it again",
                note.display()
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_is_without_the_desktop_by_a_word_of_the_kernel_s() {
        assert!(without_desktop_in("no-desktop root=UUID=1234 slot=a panic=10 quiet\n"));
        assert!(without_desktop_in("root=UUID=1234 no-desktop -- other"));
        assert!(!without_desktop_in("root=UUID=1234 slot=a panic=10 quiet"));
        // A word after the lone `--` is not the kernel's, and a longer
        // word is another.
        assert!(!without_desktop_in("root=UUID=1234 -- no-desktop"));
        assert!(!without_desktop_in("no-desktop=1 no-desktops"));
    }

    /// A folder of the test's own, which is gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let folder =
                std::env::temp_dir().join(format!("came-up-{name}-{}", std::process::id()));
            fs::create_dir(&folder).unwrap();
            Folder(folder)
        }

        fn note(&self) -> PathBuf {
            self.0.join(NOTE)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_desktop_of_a_sign_in_that_never_showed_leaves_the_note() {
        let folder = Folder::new("left");
        let came_up = CameUp::new(Some(folder.note()), true);
        let said = came_up.gave_up().unwrap();
        assert!(said.starts_with("the desktop did not come up, so it is not started"), "{said}");
        assert!(said.contains(folder.note().to_str().unwrap()), "{said}");
        assert_eq!(fs::read_to_string(folder.note()).unwrap(), NOTE_SAYS);
        // The folder it is in is the person's alone.
        use std::os::unix::fs::PermissionsExt;
        let folder = fs::metadata(folder.note().parent().unwrap()).unwrap();
        assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn a_desktop_started_by_hand_or_one_that_showed_leaves_none() {
        let folder = Folder::new("none");
        assert_eq!(CameUp::new(Some(folder.note()), false).gave_up(), None);
        let mut shown = CameUp::new(Some(folder.note()), true);
        shown.shown();
        assert_eq!(shown.gave_up(), None);
        // A person with no home folder has no note.
        assert_eq!(CameUp::new(None, true).gave_up(), None);
        assert!(!folder.note().exists());
    }

    #[test]
    fn a_desktop_that_shows_takes_the_note_away() {
        let folder = Folder::new("taken");
        CameUp::new(Some(folder.note()), true).gave_up().unwrap();
        assert!(folder.note().exists());
        // One started by hand, as the person does once it works again.
        let mut by_hand = CameUp::new(Some(folder.note()), false);
        by_hand.shown();
        assert!(!folder.note().exists());
        // A second frame, and a desktop with no note, change nothing.
        by_hand.shown();
        CameUp::new(None, false).shown();
    }

    #[test]
    fn a_note_that_cannot_be_left_is_said() {
        let folder = Folder::new("refused");
        // A file where the note's folder would be.
        fs::write(folder.0.join(".local"), "").unwrap();
        let said = CameUp::new(Some(folder.note()), true).gave_up().unwrap();
        assert!(said.contains("could not be written"), "{said}");
        assert!(said.ends_with("so your next sign-in starts it again"), "{said}");
    }
}
