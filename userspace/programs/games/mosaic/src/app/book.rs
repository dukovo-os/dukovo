// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages know of the games that ended and of the board under way:
//! the app's model [`Book`], which reads and writes the files of [`kept`].
//!
//! The window records a board here when it is won or lost and hands on the
//! one it plays at every move, and every page reads the results from here.
//! The files are read in a task and written by DukUI, off the UI thread.
//!
//! The book plays only while the games are [here](Folder). Another window
//! asks for them by a file in the folder, whose names the book follows. Then
//! the window gives its board back and says so ([`BookCommand::LetGo`]), and
//! DukUI lets go of the turn once all is written.
//!
//! [`kept`]: crate::kept

use std::path::PathBuf;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::stored::{Folder, SetAside, Turn};
use dukui::{ActsOn, Carried, FileError, StoredFile};

use super::words;
use crate::kept::{self, Opened, Recorded, Results, UnderWay};
use crate::preferences::BoardSize;
use crate::rules::{Game, Kind};

/// How long the game's window has to give the board back to another one.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// Something about the files that the person is told once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    /// A damaged file.
    Aside(SetAside),
    /// The games can't be kept, and why.
    NotKept(FileError),
}

/// The app's results and its board under way.
#[derive(Debug)]
pub(crate) struct Book {
    /// Where the folder is that all of it is kept in; none for a preview.
    path: Option<PathBuf>,
    /// That folder once it is open, which says where the games are.
    folder: Folder,
    /// Whether the files were read.
    is_read: bool,
    /// Whether the files were there as at a first start: no game was ever
    /// played, and there was nothing to tell.
    is_new: bool,
    pub(crate) results: Results,
    /// The board that a window can go on with.
    game: Option<Arc<Game>>,
    /// Whether the board under way is from before the app started.
    pub(crate) was_closed: bool,
    /// What "Start over" took away, or its undo did, each under the number
    /// that [`BookCommand::PutBack`] names. What is recorded meanwhile goes in
    /// here too, so that no way back loses a game played since.
    set_aside: Vec<Results>,
    /// What the last game that ended brought.
    pub(crate) recorded: Recorded,
    notices: Vec<Notice>,
    /// Whether the person was told that nothing can be kept.
    told: bool,
    /// Whether another window asked for the board, until it has it.
    asked: bool,
    /// Whether the file of the board under way still has one that is over,
    /// until the results that tell of it are written.
    has_ended: bool,
}

impl Book {
    /// The book of the files in the folder at `path`, which are read once
    /// the app runs.
    pub(crate) fn of(path: PathBuf) -> Book {
        Book { path: Some(path), is_read: false, ..Book::with(Results::default()) }
    }

    /// A book that is kept nowhere, with these `results`.
    pub(crate) fn with(results: Results) -> Book {
        Book {
            path: None,
            folder: Folder::default(),
            is_read: true,
            is_new: false,
            results,
            game: None,
            was_closed: false,
            set_aside: Vec::new(),
            recorded: Recorded::default(),
            notices: Vec::new(),
            told: false,
            asked: false,
            has_ended: false,
        }
    }

    /// The same book with `game` under way since before the app started.
    #[cfg(test)]
    pub(crate) fn since_before(mut self, game: Arc<Game>) -> Book {
        (self.game, self.was_closed) = (Some(game), true);
        self
    }

    /// The same book of games that are in another window.
    #[cfg(test)]
    pub(crate) fn elsewhere_now(self) -> Book {
        Book { folder: Folder::held_by(kept::WINDOW), ..self }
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

    /// The board that a window can go on with.
    pub(crate) fn under_way(&self) -> Option<&Arc<Game>> {
        self.game.as_ref()
    }

    /// Whether the board was asked for, when it is in another window.
    pub(crate) fn elsewhere(&self) -> Option<bool> {
        (!self.folder.is_here()).then(|| self.folder.is_asked_for())
    }

    /// Whether the window is to give its board back, for another one that
    /// asked for it.
    pub(crate) fn is_asked(&self) -> bool {
        self.asked
    }

    /// Whether this is the first start of all. The game itself shows then,
    /// and not the home page.
    pub(crate) fn is_new(&self) -> bool {
        self.is_new
    }

    /// What the person is to be told next.
    pub(crate) fn notice(&self) -> Option<&Notice> {
        self.notices.first()
    }

    /// Takes `game` as the one under way.
    fn keep(&mut self, game: Arc<Game>, cx: &mut ModelCx<Book>) {
        (self.was_closed, self.has_ended) = (false, false);
        self.write(UnderWay::of(&game), BookCommand::Written, cx);
        self.game = Some(game);
    }

    /// Forgets the board under way, whose place another takes.
    fn forget(&mut self, cx: &mut ModelCx<Book>) {
        if self.game.take().is_some() {
            self.empty(cx);
        }
    }

    /// Takes `game`, which was won or lost. Its board stays in its file until
    /// the results are in theirs: where the computer stops between the two,
    /// or the disk is full, the board is there at the next start.
    fn end(&mut self, game: &Game, cx: &mut ModelCx<Book>) {
        let (seen, today) = (game.seen(), cx.today());
        self.recorded = self.results.record(&seen, today);
        for aside in &mut self.set_aside {
            aside.record(&seen, today);
        }
        (self.game, self.has_ended) = (None, true);
        self.save_results(cx);
    }

    /// The results are written: a board they tell of is not under way.
    fn results_written(&mut self, cx: &mut ModelCx<Book>) {
        if self.has_ended {
            self.empty(cx);
        }
    }

    /// Writes that no board is under way.
    fn empty(&mut self, cx: &mut ModelCx<Book>) {
        self.has_ended = false;
        self.write(UnderWay::default(), BookCommand::Written, cx);
    }

    fn save_results(&self, cx: &mut ModelCx<Book>) {
        self.write(self.results.clone(), BookCommand::ResultsWritten, cx);
    }

    /// Writes `value` to its file, while that is this window's to write, and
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

    /// Reads the files if the games can be had here, for which the other
    /// window is asked where `wanted`.
    fn open(&self, wanted: bool, cx: &mut ModelCx<Book>) {
        if let Some(path) = self.path.clone() {
            let work = move || kept::open(&path, wanted);
            cx.spawn_blocking(work, BookCommand::Opened).latest("open");
        }
    }

    fn opened(&mut self, opened: Opened, cx: &mut ModelCx<Book>) {
        if self.folder.has_turn() {
            // This one waited behind the one that has the files now.
            return;
        }
        let from_there = std::mem::replace(&mut self.is_read, true);
        self.folder = opened.folder;
        self.notices.extend(self.folder.set_aside().iter().cloned().map(Notice::Aside));
        if let Some(why) = self.folder.refused().cloned() {
            self.not_kept(why);
        }
        if !self.folder.is_here() {
            return;
        }
        if from_there {
            // The other window may have written the preferences meanwhile.
            cx.read_stored_again();
        }
        self.results = opened.results;
        self.game = opened.under_way.map(Arc::new);
        self.was_closed = self.game.is_some();
        self.is_new = !from_there
            && self.notices.is_empty()
            && self.results.last.is_empty()
            && self.game.is_none();
    }

    fn not_kept(&mut self, why: FileError) {
        if !self.told {
            self.told = true;
            self.notices.push(Notice::NotKept(why));
        }
    }

    /// Looks whether another window asked for the board, or has let go of
    /// it.
    fn look(&self, cx: &mut ModelCx<Book>) {
        if self.folder.is_asked_for() {
            self.open(true, cx);
        } else if let Some(path) = self.path.clone().filter(|_| self.folder.has_turn()) {
            let work = move || Turn::asked(&path).is_some();
            cx.spawn_blocking(work, BookCommand::Asked).latest("asked");
        }
    }

    /// Lets go of the games for the window that asked, once what this one
    /// has just given back is written.
    fn let_go(&mut self, cx: &mut ModelCx<Book>) {
        if !std::mem::take(&mut self.asked) {
            return;
        }
        if self.has_ended {
            self.empty(cx);
        }
        if let Some(turn) = self.folder.hand_over(kept::WINDOW) {
            cx.let_go(turn);
        }
        self.game = None;
    }
}

/// What changes the book.
#[derive(Commands)]
#[commands(model = Book, prefix = "book")]
pub(crate) enum BookCommand {
    /// The files were read, or the games are elsewhere.
    #[command(internal)]
    Opened(Carried<Opened>),
    /// A file was written, or could not be and why.
    #[command(internal)]
    Written(Result<(), FileError>),
    /// The same for the results.
    #[command(internal)]
    ResultsWritten(Result<(), FileError>),
    /// Looks whether another window asked for the board or let it go.
    #[command(internal)]
    Look,
    /// Whether another window asks for the board.
    #[command(internal)]
    Asked(bool),
    /// Lets go of the board, which the window has given back.
    #[command(internal)]
    LetGo,
    /// Asks the window the board is in for it.
    #[command(not_scriptable)]
    BringItHere,
    /// The person has read the notice.
    #[command(internal)]
    Dismiss,
    /// Keeps the board under way as it stands now.
    #[command(internal)]
    Keep(Arc<Game>),
    /// Forgets the board under way, whose place another takes.
    #[command(internal)]
    Forget,
    /// Takes a board that was won or lost.
    #[command(internal)]
    Ended(Arc<Game>),
    /// Empties the statistics: the best times, the counts, the days and the
    /// pictures found.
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
        self.open(false, cx);
    }

    fn ready(&self) -> bool {
        self.is_read
    }

    fn command_state(&self, command: &BookCommand) -> CommandState {
        // The files are the other window's, and what they hold was not read.
        if matches!(command, BookCommand::StartOver) && !self.folder.is_here() {
            return CommandState::unavailable(t!("elsewhere"));
        }
        CommandState::available()
    }

    fn acts_on(&self, command: &BookCommand, on: &mut ActsOn) {
        if matches!(command, BookCommand::StartOver) {
            let all = self.results.all();
            on.text(t!("book-holds-boards"), t!("cleared-of", won = all.won, played = all.played));
            on.text(t!("book-holds-pictures"), format::number(self.results.pictures.len()));
        }
    }

    fn subscriptions(&self) -> Subscriptions<BookCommand> {
        let held = self.path.as_ref().filter(|_| self.folder.has_turn());
        // A program that ended without a word changed no name in the folder.
        let asking = self.folder.is_asked_for();
        subscriptions![
            // With the game's window closed and another of the app's open
            // nobody gives anything back, and all is written.
            self.asked.then(|| after(ANSWERS_WITHIN, |_| BookCommand::LetGo)),
            held.map(|path| watch(FileRef::at(path), |_| BookCommand::Look)),
            asking.then(|| every(Duration::from_secs(1), |_| BookCommand::Look)),
        ]
    }

    fn run(&mut self, command: BookCommand, cx: &mut ModelCx<Book>) {
        match command {
            BookCommand::Opened(opened) => self.opened(opened.into_inner(), cx),
            BookCommand::Written(Ok(())) => {}
            BookCommand::ResultsWritten(Ok(())) => self.results_written(cx),
            BookCommand::Written(Err(why)) | BookCommand::ResultsWritten(Err(why)) => {
                self.not_kept(why);
            }
            BookCommand::Look => self.look(cx),
            BookCommand::Asked(asked) => self.asked = asked,
            BookCommand::LetGo => self.let_go(cx),
            BookCommand::BringItHere => {
                if !self.folder.is_here() && !self.folder.is_asked_for() {
                    self.open(true, cx);
                }
            }
            BookCommand::Dismiss => {
                self.notices.drain(..1.min(self.notices.len()));
            }
            BookCommand::Keep(game) => self.keep(game, cx),
            BookCommand::Forget => self.forget(cx),
            BookCommand::Ended(game) => self.end(&game, cx),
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

/// A row of the statistics, as a client gets it.
#[derive(Clone, Debug, PartialEq, QueryValue)]
pub(crate) struct Row {
    /// The size and what is promised about the board, such as "Large ·
    /// Never a guess". Sizes of one's own stand together.
    pub(crate) game: String,
    /// The games that ended.
    pub(crate) played: u32,
    /// Those that were won.
    pub(crate) won: u32,
    /// The best time in milliseconds, which sizes of one's own have none of.
    pub(crate) best_ms: Option<u32>,
}

#[queries]
impl Book {
    /// The counts and the best time of each size and kind that was played.
    fn statistics(&self) -> Vec<Row> {
        let row = |size: BoardSize, kind: Kind| {
            let counts = self.results.counts(size, kind);
            let game = match size {
                BoardSize::Yours => dukui::Choices::label(&size),
                _ => words::size_and_kind(size, kind),
            };
            (counts.played > 0).then(|| Row {
                game: words::said(&game),
                played: counts.played,
                won: counts.won,
                best_ms: self.results.best(size, kind).first().map(|best| best.ms),
            })
        };
        let rows = words::LISTS.into_iter().filter_map(|(size, kind)| row(size, kind));
        rows.chain(row(BoardSize::Yours, Kind::Any)).collect()
    }
}
