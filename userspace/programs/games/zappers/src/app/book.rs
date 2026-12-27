// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages know of the games that ended and of the one under way: the
//! app's model [`Book`], which reads and writes the files of [`kept`].
//!
//! The window hands on a stage that is cleared, a game that ended and the
//! one it plays whenever the loop gives it, and every page reads the results
//! from here. The files are read in a task and written by DukUI, off the UI
//! thread.
//!
//! The book plays only while the games are [here](Folder). Another window of
//! the game asks for them by a file in the folder, whose names the book
//! follows. Then the window has the loop give its game back and says so
//! ([`BookCommand::LetGo`]), and DukUI lets go of the turn once all is
//! written.
//!
//! [`kept`]: crate::kept

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dukui::prelude::*;
use dukui::stored::{Folder, SetAside, Turn};
use dukui::{ActsOn, FileError, StoredFile};

use super::words;
use crate::kept::{self, List, Opened, Recorded, Results, UnderWay, Way};
use crate::rules::{Choice, Game};

/// How long the game's window has to give the game back to another one.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// Something about the files that the person is told once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    /// A damaged file.
    Aside(SetAside),
    /// The games can't be kept, and why.
    NotKept(FileError),
}

/// The app's results and its game under way.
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
    game: Option<Arc<Game>>,
    /// Whether the game under way is from before the app started.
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
    /// Whether another window asked for the game, until it has it.
    asked: bool,
    /// Whether the file of the game under way still has one that is over,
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

    /// The game that a window can go on with.
    pub(crate) fn under_way(&self) -> Option<&Arc<Game>> {
        self.game.as_ref()
    }

    /// Whether the game was asked for, when it is in another window.
    pub(crate) fn elsewhere(&self) -> Option<bool> {
        (!self.folder.is_here()).then(|| self.folder.is_asked_for())
    }

    /// Whether the window is to give its game back, for another one that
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

    /// Takes `game`, which is over. It stays in its file until the results
    /// are in theirs: where the computer stops between the two, or the disk
    /// is full, the game is there at the next start.
    fn end(&mut self, game: &Game, cx: &mut ModelCx<Book>) {
        let (seen, today) = (game.seen(), cx.today());
        self.recorded = self.results.record(&seen, game.choice(), today);
        for aside in &mut self.set_aside {
            aside.record(&seen, game.choice(), today);
        }
        (self.game, self.has_ended) = (None, true);
        self.save_results(cx);
    }

    /// Writes that no game is under way.
    fn empty(&mut self, cx: &mut ModelCx<Book>) {
        self.has_ended = false;
        self.write(UnderWay::default(), BookCommand::Written, cx);
    }

    /// The results, and those that were set aside: what is cleared or made
    /// now is in all of them.
    fn every_results(&mut self) -> impl Iterator<Item = &mut Results> {
        std::iter::once(&mut self.results).chain(&mut self.set_aside)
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

    /// Looks whether another window asked for the game, or has let go of it.
    fn look(&self, cx: &mut ModelCx<Book>) {
        if self.folder.is_asked_for() {
            self.open(true, cx);
        } else if let Some(path) = self.path.clone().filter(|_| self.folder.has_turn()) {
            let work = move || Turn::asked(&path).is_some();
            cx.spawn_blocking(work, BookCommand::Asked).latest("asked");
        }
    }

    /// Lets go of the game for the window that asked, once what this one has
    /// just given back is written.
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
    /// Looks whether another window asked for the game or let it go.
    #[command(internal)]
    Look,
    /// Whether another window asks for the game.
    #[command(internal)]
    Asked(bool),
    /// Lets go of the game, which the window has given back.
    #[command(internal)]
    LetGo,
    /// Asks the window the game is in for it.
    #[command(not_scriptable)]
    BringItHere,
    /// The person has read the notice.
    #[command(internal)]
    Dismiss,
    /// Keeps the game under way as it stands now.
    #[command(internal)]
    Keep(Arc<Game>),
    /// Forgets the game under way, whose place another takes.
    #[command(internal)]
    Forget,
    /// Puts the figure of the stage that this game has cleared in the sky.
    #[command(internal)]
    Cleared(Arc<Game>),
    /// Takes a game that ended.
    #[command(internal)]
    Ended(Arc<Game>),
    /// Empties the statistics: the sky, the best lists and the counts.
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
            on.text(t!("book-holds-figures"), format::number(self.results.sky.len()));
            on.text(t!("book-holds-games"), format::number(self.results.unaided.games));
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
            BookCommand::ResultsWritten(Ok(())) => {
                if self.has_ended {
                    self.empty(cx);
                }
            }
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
            BookCommand::Forget => {
                if self.game.take().is_some() {
                    self.empty(cx);
                }
            }
            BookCommand::Cleared(game) => {
                for results in self.every_results() {
                    results.stage_cleared(&game.seen());
                }
                self.save_results(cx);
            }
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
    /// The way to play and its speed, such as "Stages · Normal", or a stage
    /// played by itself.
    pub(crate) game: String,
    /// The best score.
    pub(crate) best: u32,
}

#[queries]
impl Book {
    /// The best score of each way to play that has one.
    fn statistics(&self) -> Vec<Row> {
        let row = |choice: Choice, best| Row { game: words::said(&words::choice(choice)), best };
        let lists = self.results.lists.iter().filter_map(|list| {
            let List { way, speed, .. } = *list;
            let choice = match way {
                Way::Stages => Choice::Stages { from: 1, speed },
                Way::Endless => Choice::Endless { speed },
            };
            Some(row(choice, list.best.first()?.points))
        });
        let alone = self.results.sky.iter().filter(|figure| figure.best > 0);
        let alone = alone.map(|figure| Row {
            game: words::said(&words::stage(figure.stage)),
            best: figure.best,
        });
        lists.chain(alone).collect()
    }
}
