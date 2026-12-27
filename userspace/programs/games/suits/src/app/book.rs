// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages know of the games that ended and of those under way: the
//! app's model [`Book`], which reads and writes the files of [`kept`].
//!
//! The window records a game here when it ends and hands on the one it plays
//! after each move, and every page reads the results from here. The files
//! are read in a task and written by DukUI, off the UI thread.
//!
//! [`kept`]: crate::kept

use std::path::PathBuf;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::stored::{Folder, SetAside};
use dukui::{ActsOn, FileError, StoredFile};

use super::words;
use crate::kept::{self, Ended, Game, Opened, Recorded, Results, UnderWay};
use crate::rules::{KINDS, Kind};

/// Something about the files that the person is told once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    /// A damaged file.
    Aside(SetAside),
    /// The games can't be kept, and why.
    NotKept(FileError),
    /// Another program keeps the games of this folder.
    Elsewhere,
}

/// The app's results and its games under way.
#[derive(Debug)]
pub(crate) struct Book {
    /// Where the folder is that all of it is kept in; none for a preview.
    path: Option<PathBuf>,
    /// That folder once it is open.
    folder: Folder,
    /// Whether the files were read.
    is_read: bool,
    pub(crate) results: Results,
    /// The games under way, the one played last at the end.
    games: Vec<Arc<Game>>,
    /// What "Start over" took away, or its undo did, each under the number
    /// that [`BookCommand::PutBack`] names. What is recorded meanwhile goes in
    /// here too, so that no way back loses a game played since.
    set_aside: Vec<Results>,
    /// What the last game that ended brought.
    pub(crate) recorded: Recorded,
    notices: Vec<Notice>,
    /// Whether the person was told that nothing can be kept.
    told: bool,
    /// Whether the file of the games under way still has one that is won,
    /// until the results that tell of it are written.
    has_ended: bool,
}

impl Book {
    /// The book of the files in the folder at `path`, which are read once the app runs.
    pub(crate) fn of(path: PathBuf) -> Book {
        Book { path: Some(path), is_read: false, ..Book::with(Results::default()) }
    }

    /// A book that is kept nowhere, with these `results`.
    pub(crate) fn with(results: Results) -> Book {
        Book {
            path: None,
            folder: Folder::default(),
            is_read: true,
            results,
            games: Vec::new(),
            set_aside: Vec::new(),
            recorded: Recorded::default(),
            notices: Vec::new(),
            told: false,
            has_ended: false,
        }
    }

    /// The same book with `game` under way.
    #[cfg(test)]
    pub(crate) fn playing(mut self, game: Game) -> Book {
        self.games.push(Arc::new(game));
        self
    }

    /// The same book after a game that brought `recorded`.
    #[cfg(test)]
    pub(crate) fn after(self, recorded: Recorded) -> Book {
        Book { recorded, ..self }
    }

    /// The same book with something to tell.
    #[cfg(test)]
    pub(crate) fn telling(mut self, notice: Notice) -> Book {
        self.notices.push(notice);
        self
    }

    /// The game of `kind` under way.
    pub(crate) fn under_way(&self, kind: Kind) -> Option<&Arc<Game>> {
        self.games.iter().find(|game| game.kind() == kind)
    }

    /// The solitaires with a game under way.
    pub(crate) fn kinds(&self) -> Vec<Kind> {
        KINDS.into_iter().filter(|&kind| self.under_way(kind).is_some()).collect()
    }

    /// What the person is to be told next.
    pub(crate) fn notice(&self) -> Option<&Notice> {
        self.notices.first()
    }

    /// Takes `game` as the one of its solitaire that is under way.
    fn keep(&mut self, game: Arc<Game>, cx: &mut ModelCx<Book>) {
        self.games.retain(|other| other.kind() != game.kind());
        self.games.push(game);
        self.save_games(cx);
    }

    /// Counts a game that ended. One that is won stays in its file until the
    /// results are in theirs: where the computer stops between the two, or
    /// the disk is full, the game is there at the next start.
    fn end(&mut self, ended: &Ended, cx: &mut ModelCx<Book>) {
        self.recorded = self.results.record(ended);
        for aside in &mut self.set_aside {
            aside.record(ended);
        }
        if ended.won {
            self.games.retain(|game| game.kind() != ended.choice.kind());
            self.has_ended = true;
        }
        self.save_results(cx);
    }

    fn save_games(&mut self, cx: &mut ModelCx<Book>) {
        self.has_ended = false;
        let games = self.games.iter().map(|game| Game::clone(game)).collect();
        self.write(UnderWay { games }, BookCommand::Written, cx);
    }

    fn save_results(&self, cx: &mut ModelCx<Book>) {
        self.write(self.results.clone(), BookCommand::ResultsWritten, cx);
    }

    /// Writes `value` to its file, while that is this program's to write, and
    /// hears by `how` it went.
    fn write(
        &self,
        value: impl StoredFile,
        how: fn(Result<(), FileError>) -> BookCommand,
        cx: &mut ModelCx<Book>,
    ) {
        if let Some(folder) = self.folder.writable() {
            cx.write_stored(folder, value, how);
        }
    }

    fn opened(&mut self, opened: Opened) {
        self.is_read = true;
        self.folder = opened.folder;
        self.notices.extend(self.folder.set_aside().iter().cloned().map(Notice::Aside));
        if !self.folder.is_here() {
            self.notices.push(Notice::Elsewhere);
        }
        if let Some(why) = self.folder.refused().cloned() {
            self.not_kept(why);
        }
        self.results = opened.results;
        self.games = opened.under_way.games.into_iter().map(Arc::new).collect();
    }

    fn not_kept(&mut self, why: FileError) {
        if !self.told {
            self.told = true;
            self.notices.push(Notice::NotKept(why));
        }
    }
}

/// What changes the book.
#[derive(Commands)]
#[commands(model = Book, prefix = "book")]
pub(crate) enum BookCommand {
    /// The files were read.
    #[command(internal)]
    Opened(Carried<Opened>),
    /// A file was written, or could not be and why.
    #[command(internal)]
    Written(Result<(), FileError>),
    /// The same for the results.
    #[command(internal)]
    ResultsWritten(Result<(), FileError>),
    /// The person has read the notice.
    #[command(internal)]
    Dismiss,
    /// Keeps the game under way as it stands now.
    #[command(internal)]
    Keep(Arc<Game>),
    /// Takes a game that ended.
    #[command(internal)]
    Ended(Ended),
    /// Empties the statistics: the counts, the runs of wins, the days and
    /// the deals that were won.
    #[command(destructive, confirm, always_ask)]
    StartOver,
    /// Puts the results back that were set aside with this number, and sets
    /// those there are aside in their place: "Start over" undone, and done
    /// again.
    #[command(internal)]
    PutBack(usize),
}

impl Model for Book {
    type Command = BookCommand;

    fn declare(d: &mut Declare<Book>) {
        d.queries();
    }

    fn start(&self, cx: &mut ModelCx<Book>) {
        if let Some(path) = self.path.clone() {
            cx.spawn_blocking(move || kept::open(&path), BookCommand::Opened).latest("open");
        }
    }

    fn ready(&self) -> bool {
        self.is_read
    }

    fn command_state(&self, command: &BookCommand) -> CommandState {
        let is_elsewhere = self.folder.elsewhere().is_some();
        if matches!(command, BookCommand::StartOver) && is_elsewhere {
            return CommandState::unavailable(t!("statistics-elsewhere"));
        }
        CommandState::available()
    }

    fn acts_on(&self, command: &BookCommand, on: &mut ActsOn) {
        if matches!(command, BookCommand::StartOver) {
            let (mut played, mut won) = (0_u32, 0_u32);
            for tally in &self.results.tallies {
                played = played.saturating_add(tally.played);
                won = won.saturating_add(tally.won);
            }
            on.text(t!("book-holds-games"), t!("wins-of", won = won, played = played));
            on.text(t!("book-holds-days"), format::number(self.results.days.len()));
        }
    }

    fn run(&mut self, command: BookCommand, cx: &mut ModelCx<Book>) {
        match command {
            BookCommand::Opened(opened) => self.opened(opened.into_inner()),
            BookCommand::Written(Ok(())) => {}
            BookCommand::ResultsWritten(Ok(())) => {
                if self.has_ended {
                    self.save_games(cx);
                }
            }
            BookCommand::Written(Err(why)) | BookCommand::ResultsWritten(Err(why)) => {
                self.not_kept(why);
            }
            BookCommand::Dismiss => {
                self.notices.drain(..1.min(self.notices.len()));
            }
            BookCommand::Keep(game) => self.keep(game, cx),
            BookCommand::Ended(ended) => self.end(&ended, cx),
            BookCommand::StartOver => {
                self.set_aside.push(std::mem::take(&mut self.results));
                self.save_results(cx);
                cx.undo(BookCommand::PutBack(self.set_aside.len() - 1));
            }
            BookCommand::PutBack(number) => {
                if let Some(aside) = self.set_aside.get_mut(number) {
                    std::mem::swap(&mut self.results, aside);
                    self.save_results(cx);
                    cx.undo(BookCommand::PutBack(number));
                }
            }
        }
    }
}

/// The counts of a solitaire with its choices, as a client gets them.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Row {
    /// The solitaire and its choices, such as "Klondike, draw one, can be
    /// won".
    pub(crate) game: String,
    /// The games played without help.
    pub(crate) played: u32,
    /// Those of them that were won.
    pub(crate) won: u32,
    /// The seconds of the fastest win.
    pub(crate) fastest_seconds: Option<u64>,
    /// The moves of the shortest win.
    pub(crate) fewest_moves: Option<u32>,
}

#[queries]
impl Book {
    /// The games played and won of each solitaire and its choices.
    fn statistics(&self) -> Vec<Row> {
        let row = |tally: &kept::Tally| Row {
            game: words::said(&words::whole_choice(tally.choice)),
            played: tally.played,
            won: tally.won,
            fastest_seconds: tally.fastest_ms.map(|ms| ms / 1000),
            fewest_moves: tally.fewest,
        };
        self.results.tallies.iter().map(row).collect()
    }
}
