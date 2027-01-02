// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which app each runner on a desktop is of (ADR 1098): what
//! [`Authd::app_desktop`](super::Authd::app_desktop) and
//! [`Authd::app_again`](super::Authd::app_again) go by when a runner asks
//! for the window server, or to start its app again.
//!
//! authd writes a note of each runner before it runs, a file named by its
//! process in [`FOLDER`], which only root enters. A process number is never
//! used twice while the machine runs, and the folder is empty when it
//! starts, so a note is of that runner and of no other program. It is on
//! disk so that authd still knows the runners after it was started again,
//! as apps go on meanwhile and a window server may be started again later
//! (ADR 0866). It goes when the runner ends; those that ended while no
//! authd ran are pruned as the next one starts.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::bundles::protocol::Started;

/// The folder of the notes.
pub(crate) const FOLDER: &str = "/system/live/authd/runs";

/// What authd knows of a runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    /// The account it runs an app for.
    pub(crate) uid: u32,
    /// The screen session on whose desktop the app shows its windows; none
    /// for the desktop its person started at a console.
    pub(crate) screen: Option<u64>,
    /// How the app came to be started.
    pub(crate) how: Started,
    /// The app's full ID.
    pub(crate) id: String,
}

impl Note {
    fn text(&self) -> String {
        let screen = self.screen.map_or_else(|| "-".to_owned(), |screen| screen.to_string());
        format!("{} {screen} {} {}\n", self.uid, self.how.word(), self.id)
    }

    /// The note in `text`: none in one that was not written to its end.
    fn read(text: &str) -> Option<Note> {
        let mut words = text.strip_suffix('\n')?.split(' ');
        let note = Note {
            uid: words.next()?.parse().ok()?,
            screen: match words.next()? {
                "-" => None,
                screen => Some(screen.parse().ok()?),
            },
            how: Started::from_word(words.next()?).ok()?,
            id: words.next()?.to_string(),
        };
        (words.next().is_none() && manifest::bundle::check_full_id(&note.id).is_ok())
            .then_some(note)
    }
}

/// Notes in `folder` that the runner `process` is of `note`'s app.
///
/// # Errors
///
/// When it cannot be written, or there is a note of that process.
pub(crate) fn write(folder: &Path, process: u64, note: &Note) -> io::Result<()> {
    let path = folder.join(process.to_string());
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(note.text().as_bytes())
}

/// The note in `folder` of `process`, a program of the account `uid`, if
/// authd started it as the runner of an app on a desktop.
pub(super) fn read(folder: &Path, process: u64, uid: u32) -> Option<Note> {
    let text = fs::read_to_string(folder.join(process.to_string())).ok()?;
    Note::read(&text).filter(|note| note.uid == uid)
}

/// The processes noted in `folder` as runners of the app `id` of the account
/// `uid`. One that ended a moment ago may be among them.
pub(crate) fn of_app(folder: &Path, uid: u32, id: &str) -> Vec<u64> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let numbers = entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    numbers.filter(|process| read(folder, *process, uid).is_some_and(|n| n.id == id)).collect()
}

/// Takes the note of `process`, which ended, away from `folder`, if there
/// is one.
pub(super) fn forget(folder: &Path, process: u64) {
    match fs::remove_file(folder.join(process.to_string())) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            eprintln!("authd: the note of the app process {process} ran: {err}");
        }
        _ => {}
    }
}

/// Takes the notes of the runners that ended away from `folder`: those that
/// `runs` does not hold for.
pub(super) fn prune(folder: &Path, runs: impl Fn(u64) -> bool) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let process = entry.file_name().to_str().and_then(|name| name.parse().ok());
        if let Some(process) = process
            && !runs(process)
        {
            forget(folder, process);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    use super::*;

    /// A folder of the test's own.
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("authd-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        folder
    }

    fn mail() -> Note {
        let id = "org.example.mail".into();
        Note { uid: 1000, screen: Some(412), how: Started::Launched, id }
    }

    #[test]
    fn a_runner_is_known_by_its_process_until_it_ends() {
        let folder = folder("known");
        write(&folder, 640, &mail()).unwrap();
        assert_eq!(read(&folder, 640, 1000), Some(mail()));
        assert_eq!(read(&folder, 641, 1000), None);
        assert_eq!(read(&folder, 640, 1001), None, "a program of another account");
        assert_eq!(of_app(&folder, 1000, "org.example.mail"), [640]);
        assert_eq!(of_app(&folder, 1000, "org.example.notes"), [0; 0]);
        assert_eq!(of_app(&folder, 1001, "org.example.mail"), [0; 0]);
        let mode = fs::metadata(folder.join("640")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // A process is noted once.
        let other = Note { id: "org.example.notes".into(), ..mail() };
        assert!(write(&folder, 640, &other).is_err());
        assert_eq!(read(&folder, 640, 1000), Some(mail()));
        forget(&folder, 640);
        forget(&folder, 640);
        assert_eq!(read(&folder, 640, 1000), None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_notes_of_runners_that_ended_are_pruned_alone() {
        let folder = folder("pruned");
        for process in [640, 641, 642] {
            write(&folder, process, &mail()).unwrap();
        }
        prune(&folder, |process| process == 641);
        let left = [640, 641, 642].map(|process| read(&folder, process, 1000).is_some());
        assert_eq!(left, [false, true, false]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_note_cut_short_or_of_another_form_is_none() {
        assert_eq!(mail().text(), "1000 412 launched org.example.mail\n");
        for note in [mail(), Note { screen: None, how: Started::Asked, ..mail() }] {
            assert_eq!(Note::read(&note.text()), Some(note));
        }
        for text in [
            "",
            "1000 412 asked org.example.mail",
            "1000 412 asked org.exam",
            "1000 412 asked\n",
            "1000 412 org.example.mail\n",
            "x 412 asked org.example.mail\n",
            "1000 x asked org.example.mail\n",
            "1000 412 asked org.example.mail org.example.notes\n",
            "1000 412 asked ../mail\n",
        ] {
            assert_eq!(Note::read(text), None, "{text:?}");
        }
    }
}
