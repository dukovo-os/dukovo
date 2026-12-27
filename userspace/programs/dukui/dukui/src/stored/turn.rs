// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One program of an app at a time: a lock on the file `turn.lock`, which
//! says who has it and its process id. Another asks for it by writing
//! `turn.asked`. The holder writes what it has, frees the lock and then
//! removes that file, so that a program that watches the folder knows when to
//! try again. The system frees the lock of a program that ends in any way.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};

use dukui_platform::files::write_private;

use crate::FileError;

const LOCK: &str = "turn.lock";
const ASKED: &str = "turn.asked";

/// The most bytes read of a program's word for itself.
const WHO_MOST: u64 = 64;

/// The right to use the files of a folder, which one program of an app has
/// at a time: its window or its command in a terminal, say, that go on with
/// the same game.
///
/// ```no_run
/// use dukui::stored::{NoTurn, Turn};
///
/// # fn look(folder: &std::path::Path) {
/// match Turn::take(folder, "terminal") {
///     Ok(turn) => {
///         // Read, play and write. When `Turn::asked(folder)` gives a name:
///         turn.let_go();
///     }
///     Err(NoTurn::Theirs(who)) => {
///         println!("The game is open in the {who}.");
///         // Once the person wants it here, ask, and take it a while later.
///         let _asked = Turn::ask(folder, "terminal");
///     }
///     Err(NoTurn::Failed(why)) => println!("Nothing can be kept here: {why}"),
/// }
/// # }
/// ```
///
/// Read what the files hold after the turn is taken, and never before. It
/// is let go of when it is dropped, and by the system when the program ends.
#[derive(Debug)]
#[must_use = "the turn is let go of when it is dropped"]
pub struct Turn {
    // Closing the file frees the lock, in whatever way the program ends.
    lock: File,
    asked: PathBuf,
}

/// Why a program has no [`Turn`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoTurn {
    /// Another program has it, and this is the word it took it with: empty
    /// for one that was still to be written, or could not be on a full disk.
    Theirs(String),
    /// The folder cannot be locked, as one that may not be written. Whether
    /// another program is there cannot be told.
    Failed(FileError),
}

impl Turn {
    /// Takes the turn in `folder`, which is made if it is not there. `who`
    /// is the program's word for itself, such as `"window"`, that another is
    /// told. A request that nobody answered goes.
    ///
    /// # Errors
    ///
    /// Who has it, or why it could not be taken.
    pub fn take(folder: &Path, who: &str) -> Result<Turn, NoTurn> {
        let failed = |error: io::Error| NoTurn::Failed(error.into());
        fs::create_dir_all(folder).map_err(failed)?;
        let mut open = File::options();
        let open = open.read(true).write(true).create(true).truncate(false);
        let lock = open.open(folder.join(LOCK)).map_err(failed)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(NoTurn::Theirs(word(&lock))),
            Err(TryLockError::Error(error)) => return Err(failed(error)),
        }
        // The lock holds whether or not a full disk takes the word.
        let _ = write_word(&lock, who);
        let asked = folder.join(ASKED);
        remove(&asked);
        Ok(Turn { lock, asked })
    }

    /// Asks the program that has the turn in `folder` for it, with this one's
    /// word for itself. [`Turn::take`] gives it once that one let go.
    ///
    /// # Errors
    ///
    /// The folder cannot be written.
    pub fn ask(folder: &Path, who: &str) -> Result<(), FileError> {
        Ok(write_private(&folder.join(ASKED), who.as_bytes())?)
    }

    /// Who asks for the turn in `folder`, if a program does. The holder then
    /// writes what it has and [lets go](Turn::let_go).
    ///
    /// It reads the disk, so a window calls it in `cx.spawn_blocking`, once
    /// `watch(FileRef::at(folder), ..)` tells of a change there.
    #[must_use]
    pub fn asked(folder: &Path) -> Option<String> {
        File::open(folder.join(ASKED)).ok().map(|asked| word(&asked))
    }

    /// Lets go of the turn and answers the request for it. Everything is to
    /// be on the disk by then: in a window `cx.let_go` waits for that.
    pub fn let_go(self) {
        // Closed alone, the file stays locked for as long as a program that
        // another thread starts at this moment has a copy of it.
        let _ = self.lock.unlock();
        drop(self.lock);
        remove(&self.asked);
    }

    /// Whether the turn in `folder`, which is taken, is this very process's
    /// own, had with the word `who`.
    pub(super) fn is_ours(folder: &Path, who: &str) -> bool {
        let lock = File::open(folder.join(LOCK));
        lock.is_ok_and(|lock| start(&lock) == holder(who))
    }
}

/// The word in `file`, or none that can be read. The file of the lock has
/// the holder's process id below it.
fn word(file: &File) -> String {
    start(file).lines().next().unwrap_or_default().to_owned()
}

/// The start of `file`, or nothing that is no text.
fn start(file: &File) -> String {
    let mut start = String::new();
    let read = file.take(WHO_MOST).read_to_string(&mut start);
    if read.is_ok() { start } else { String::new() }
}

/// What the lock's file holds while this process has the turn as `who`.
fn holder(who: &str) -> String {
    format!("{who}\n{}", std::process::id())
}

fn write_word(mut lock: &File, who: &str) -> io::Result<()> {
    lock.set_len(0)?;
    lock.rewind()?;
    lock.write_all(holder(who).as_bytes())
}

/// Removes the request at `asked`, if there is one. One that stays would only
/// have the next holder let go for nobody.
fn remove(asked: &Path) {
    if let Err(error) = fs::remove_file(asked)
        && error.kind() != ErrorKind::NotFound
    {
        crate::log::info(format_args!("{} stays: {error}", asked.display()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Folder;

    #[test]
    fn one_program_has_the_turn_and_another_is_told_which_and_may_ask() {
        let folder = Folder::new();
        let folder = &folder.0;
        let window = Turn::take(folder, "window").unwrap();
        let taken = Turn::take(folder, "terminal").unwrap_err();
        assert_eq!(taken, NoTurn::Theirs("window".to_owned()));
        assert_eq!(Turn::asked(folder), None);
        Turn::ask(folder, "terminal").unwrap();
        assert_eq!(Turn::asked(folder).as_deref(), Some("terminal"));
        window.let_go();
        assert_eq!(Turn::asked(folder), None, "the request is answered");

        Turn::ask(folder, "terminal").unwrap();
        let _terminal = Turn::take(folder, "terminal").unwrap();
        assert_eq!(Turn::asked(folder), None, "a request nobody answered is gone");
        let taken = Turn::take(folder, "window").unwrap_err();
        assert_eq!(taken, NoTurn::Theirs("terminal".to_owned()));
    }

    #[test]
    fn a_turn_that_is_dropped_is_let_go_of() {
        let folder = Folder::new();
        drop(Turn::take(&folder.0, "window").unwrap());
        assert!(Turn::take(&folder.0, "terminal").is_ok());
    }

    #[test]
    fn a_turn_is_let_go_of_at_once_while_a_program_being_started_has_a_copy() {
        let folder = Folder::new();
        let window = Turn::take(&folder.0, "window").unwrap();
        let _copy = window.lock.try_clone().unwrap();
        window.let_go();
        assert!(Turn::take(&folder.0, "terminal").is_ok());
    }

    #[test]
    fn a_word_that_cannot_be_read_leaves_the_turn_a_turn() {
        let folder = Folder::new();
        let _window = Turn::take(&folder.0, "window").unwrap();
        for word in [&b""[..], &[0xff, 0xfe]] {
            fs::write(folder.0.join(LOCK), word).unwrap();
            let taken = Turn::take(&folder.0, "terminal").unwrap_err();
            assert_eq!(taken, NoTurn::Theirs(String::new()));
        }
    }

    #[test]
    fn a_folder_that_cannot_be_locked_says_why() {
        let folder = Folder::new();
        fs::create_dir(folder.0.join(LOCK)).unwrap();
        assert!(matches!(Turn::take(&folder.0, "window"), Err(NoTurn::Failed(_))));
    }
}
