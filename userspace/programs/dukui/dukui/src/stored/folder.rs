// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's folder with the files it reads and writes itself, opened for one
//! of its programs: the turn, what the files hold, and what the person is
//! told where something is wrong.

use std::path::{Path, PathBuf};

use super::StoredFile;
use super::file::{peek, read};
use super::turn::{NoTurn, Turn};
use crate::FileError;

/// A folder of files that an app writes when it says so, opened by one of its
/// programs. It takes the [`Turn`], reads the files, and says what the person
/// is to be told: which files were damaged, and why nothing can be kept.
///
/// ```no_run
/// use dukui::prelude::*;
/// use dukui::stored::Folder;
///
/// #[derive(Stored, Clone, Default)]
/// #[stored(name = "results", yesterday)]
/// struct Results {
///     best: Vec<u32>,
/// }
///
/// # fn open(path: std::path::PathBuf) {
/// // A window does this in `cx.spawn_blocking`.
/// let mut folder = Folder::open(path, "window");
/// let results: Results = folder.read().unwrap_or_default();
/// for aside in folder.set_aside() {
///     println!("{} was damaged and is kept as {}.", aside.file, aside.name);
/// }
/// # }
/// ```
///
/// What it holds is written with `cx.write_stored` in a window and with
/// [`write()`](super::write()) elsewhere, to the folder that
/// [`Folder::writable`] gives while it is this program's to write. A folder
/// that the system refuses is still this program's: what is made can be used,
/// and [`Folder::refused`] says why it is not kept.
#[derive(Debug, Default)]
pub struct Folder {
    /// None for one that is nowhere.
    path: Option<PathBuf>,
    who: String,
    held: Held,
    aside: Vec<SetAside>,
    refused: Option<FileError>,
}

/// Which program has the folder.
#[derive(Debug)]
enum Held {
    /// This one, with no turn where none could be taken.
    Here(Option<Turn>),
    /// Another, by its word for itself, and whether it was asked for it.
    There { who: String, asked: bool },
}

impl Default for Held {
    fn default() -> Held {
        Held::Here(None)
    }
}

/// A damaged file that got another name, which the person is told of once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetAside {
    /// The [`StoredFile::NAME`] of the type it was to hold.
    pub file: &'static str,
    /// The name it has in the folder from here on.
    pub name: String,
    /// Whether the copy of the day before took its place.
    pub yesterday: bool,
}

impl SetAside {
    /// Whether it was to hold a `T`.
    #[must_use]
    pub fn holds<T: StoredFile>(&self) -> bool {
        self.file == T::NAME
    }
}

impl Folder {
    /// Opens the folder at `path`, which is made if it is not there, for the
    /// program whose word for itself is `who`, such as `"window"`.
    ///
    /// It waits for the disk, so a window calls it in `cx.spawn_blocking` and
    /// reads the files there too. Where it may be opened again before the
    /// first answer is there, a model that [has the turn](Folder::has_turn)
    /// passes the second answer over: that one found the first one's turn.
    #[must_use]
    pub fn open(path: impl Into<PathBuf>, who: &str) -> Folder {
        let path = path.into();
        let mut refused = None;
        let held = match Turn::take(&path, who) {
            Ok(turn) => Held::Here(Some(turn)),
            Err(NoTurn::Theirs(who)) => Held::There { who, asked: false },
            Err(NoTurn::Failed(error)) => {
                refused = Some(error);
                Held::Here(None)
            }
        };
        Folder { path: Some(path), who: who.to_owned(), held, aside: Vec::new(), refused }
    }

    /// The value of the type `T` that the folder holds: none where there is
    /// none yet, and where it was damaged and has no copy of the day before.
    /// What another program has is read as that one wrote it last, and a
    /// damaged file is that one's to set aside.
    pub fn read<T: StoredFile>(&mut self) -> Option<T> {
        let path = self.path.as_deref()?;
        let read = if self.is_here() {
            read::<T>(path).map(|found| {
                let yesterday = found.yesterday;
                let aside = |name| SetAside { file: T::NAME, name, yesterday };
                (found.value, found.set_aside.map(aside))
            })
        } else {
            peek(path).map(|value| (value, None))
        };
        match read {
            Ok((value, aside)) => {
                self.aside.extend(aside);
                value
            }
            Err(error) => {
                self.refused = Some(error);
                None
            }
        }
    }

    /// The damaged files that [`Folder::read`] found, each of which it tells
    /// of once.
    #[must_use]
    pub fn set_aside(&self) -> &[SetAside] {
        &self.aside
    }

    /// Why something can't be kept here, if so: the system refused it, or a
    /// newer version of the app wrote it.
    #[must_use]
    pub fn refused(&self) -> Option<&FileError> {
        self.refused.as_ref()
    }

    /// Where this program may write; none while another program has the
    /// folder, and for one that is nowhere.
    #[must_use]
    pub fn writable(&self) -> Option<&Path> {
        self.path.as_deref().filter(|_| self.is_here())
    }

    /// Whether no other program has the folder.
    #[must_use]
    pub fn is_here(&self) -> bool {
        matches!(self.held, Held::Here(_))
    }

    /// Whether this program holds the turn, which another may ask it for.
    /// `watch(FileRef::at(folder), ..)` tells of that, and
    /// [`Turn::asked`] says who asks.
    #[must_use]
    pub fn has_turn(&self) -> bool {
        matches!(self.held, Held::Here(Some(_)))
    }

    /// The word of the other program that has the folder. It is empty where
    /// that could not be read.
    #[must_use]
    pub fn elsewhere(&self) -> Option<&str> {
        match &self.held {
            Held::Here(_) => None,
            Held::There { who, .. } => Some(who),
        }
    }

    /// Asks the other program that has the folder for it. Open it again a
    /// while later, for that one to have let go. Asking when the folder is
    /// here does nothing, and neither does asking this program itself, which
    /// opened it before. It knows itself by its process and its word, so a
    /// test that plays another program takes a word of its own.
    pub fn ask(&mut self) {
        let (Some(path), Held::There { asked, .. }) = (&self.path, &mut self.held) else { return };
        if Turn::is_ours(path, &self.who) {
            return;
        }
        match Turn::ask(path, &self.who) {
            Ok(()) => *asked = true,
            Err(error) => self.refused = Some(error),
        }
    }

    /// Whether the other program was asked for the folder.
    #[must_use]
    pub fn is_asked_for(&self) -> bool {
        matches!(self.held, Held::There { asked: true, .. })
    }

    /// Leaves the folder to the program whose word is `who`, which asked for
    /// it, and gives the turn to let go of: with `cx.let_go` in a window,
    /// which waits for what is still written, and with [`Turn::let_go`]
    /// elsewhere.
    #[must_use = "the turn is let go of when it is dropped, before the last write"]
    pub fn hand_over(&mut self, who: &str) -> Option<Turn> {
        let there = Held::There { who: who.to_owned(), asked: false };
        match std::mem::replace(&mut self.held, there) {
            Held::Here(turn) => turn,
            Held::There { .. } => None,
        }
    }

    /// A folder that another program has, for a preview or a test of what the
    /// window shows then.
    #[must_use]
    pub fn held_by(who: &str) -> Folder {
        let held = Held::There { who: who.to_owned(), asked: false };
        Folder { held, ..Folder::default() }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::file::tests::Folder as Made;
    use crate::stored::write;
    use crate::{FileErrorKind, Stored};

    #[derive(Stored, Clone, Debug, Default, PartialEq)]
    #[stored(name = "folder-results", yesterday)]
    struct Results {
        best: Vec<u32>,
    }

    #[derive(Stored, Clone, Debug, Default, PartialEq)]
    #[stored(name = "folder-game")]
    struct Game {
        moves: u32,
    }

    #[test]
    fn what_a_program_wrote_the_next_one_reads() {
        let made = Made::new();
        let mut folder = Folder::open(&made.0, "window");
        assert_eq!(folder.read::<Results>(), None, "there is no file yet");
        let results = Results { best: vec![12, 3] };
        write(folder.writable().unwrap(), &results).unwrap();
        drop(folder);
        let mut folder = Folder::open(&made.0, "terminal");
        assert_eq!(folder.read(), Some(results));
        assert!(folder.has_turn() && folder.set_aside().is_empty());
        assert_eq!(folder.refused(), None);
    }

    #[test]
    fn a_damaged_file_is_told_of_by_what_it_held() {
        let made = Made::new();
        fs::write(made.0.join("folder-game.toml"), "moves = \"many\"").unwrap();
        let mut folder = Folder::open(&made.0, "window");
        assert_eq!(folder.read::<Results>(), None);
        assert_eq!(folder.read::<Game>(), None);
        let [aside] = folder.set_aside() else { panic!("one file was damaged") };
        assert!(aside.holds::<Game>() && !aside.holds::<Results>() && !aside.yesterday);
        assert!(made.0.join(&aside.name).exists());
        assert!(folder.writable().is_some(), "the others are kept as ever");
    }

    #[test]
    fn a_folder_goes_from_one_program_to_the_one_that_asked() {
        let made = Made::new();
        let mut window = Folder::open(&made.0, "window");
        write(window.writable().unwrap(), &Game { moves: 4 }).unwrap();
        let mut terminal = Folder::open(&made.0, "terminal");
        assert_eq!(terminal.elsewhere(), Some("window"));
        assert!(!terminal.is_here() && !terminal.is_asked_for());
        assert_eq!(terminal.writable(), None);
        assert_eq!(terminal.read(), Some(Game { moves: 4 }), "it can be shown there");

        terminal.ask();
        assert!(terminal.is_asked_for());
        let who = Turn::asked(&made.0).unwrap();
        window.hand_over(&who).unwrap().let_go();
        assert_eq!((window.elsewhere(), window.writable()), (Some("terminal"), None));
        let mut terminal = Folder::open(&made.0, "terminal");
        assert_eq!(terminal.read(), Some(Game { moves: 4 }));
        assert!(terminal.has_turn());
    }

    #[test]
    fn a_program_that_opened_a_folder_before_is_not_asked_by_itself() {
        let made = Made::new();
        let _first = Folder::open(&made.0, "window");
        let mut second = Folder::open(&made.0, "window");
        assert_eq!(second.elsewhere(), Some("window"));
        second.ask();
        assert!(!second.is_asked_for());
        assert_eq!(Turn::asked(&made.0), None);
    }

    #[test]
    fn a_damaged_file_stays_where_another_program_has_the_folder() {
        let made = Made::new();
        let mut window = Folder::open(&made.0, "window");
        assert_eq!(window.read::<Game>(), None);
        let damaged = made.0.join("folder-game.toml");
        fs::write(&damaged, "moves = \"many\"").unwrap();
        let mut terminal = Folder::open(&made.0, "terminal");
        assert_eq!(terminal.read::<Game>(), None);
        assert!(terminal.set_aside().is_empty());
        assert!(damaged.exists(), "it is the window's to set aside");
    }

    #[test]
    fn a_folder_the_system_refuses_is_this_program_s_and_says_why() {
        let made = Made::new();
        let file = made.0.join("a-file");
        fs::write(&file, "").unwrap();
        let folder = Folder::open(&file, "window");
        assert!(folder.is_here() && !folder.has_turn());
        assert!(folder.refused().is_some());
    }

    #[test]
    fn a_file_of_a_newer_version_is_refused_and_the_rest_is_read() {
        let made = Made::new();
        let newer = "stored-version = 9\nmoves = 3\n";
        fs::write(made.0.join("folder-game.toml"), newer).unwrap();
        write(&made.0, &Results { best: vec![7] }).unwrap();
        let mut folder = Folder::open(&made.0, "window");
        assert_eq!(folder.read::<Game>(), None);
        assert_eq!(folder.refused().map(FileError::kind), Some(FileErrorKind::Newer));
        assert_eq!(folder.read(), Some(Results { best: vec![7] }));
    }

    #[test]
    fn a_folder_that_is_nowhere_keeps_nothing() {
        let mut folder = Folder::default();
        assert_eq!((folder.is_here(), folder.read::<Game>()), (true, None));
        assert_eq!((folder.writable(), folder.refused()), (None, None));
        let mut held = Folder::held_by("terminal");
        held.ask();
        assert_eq!((held.elsewhere(), held.is_asked_for()), (Some("terminal"), false));
    }
}
