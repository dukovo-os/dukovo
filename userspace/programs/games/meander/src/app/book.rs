// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages know of the games that ended and of the one under way: the
//! app's model [`Book`], which reads and writes the files of [`kept`].
//!
//! The window records a game here when it ends and hands on the one it plays
//! whenever the loop gives it, and every page reads the results from here.
//! The files are read in a task and written by DukUI, off the UI thread.
//!
//! The book plays only while the games are [here](Folder). A terminal asks for
//! them by a file in the folder, whose names the book follows. Then the
//! window has the loop give its game back and says so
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
use crate::kept::{self, List, Opened, Place, Recorded, Results, UnderWay};
use crate::rules::{Choice, Game, Status};

/// How long the game's window has to give the game back to another place.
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
    /// The game for one that a window can go on with.
    alone: Option<Arc<Game>>,
    /// The game for two, which goes when the app does.
    two: Option<Arc<Game>>,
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
    /// The other place that asked for the game, until it has it.
    asked: Option<Place>,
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
            alone: None,
            two: None,
            was_closed: false,
            set_aside: Vec::new(),
            recorded: Recorded::default(),
            notices: Vec::new(),
            told: false,
            asked: None,
            has_ended: false,
        }
    }

    /// The same book with `game` under way since before the app started.
    #[cfg(test)]
    pub(crate) fn since_before(mut self, game: Arc<Game>) -> Book {
        (self.alone, self.was_closed) = (Some(game), true);
        self
    }

    /// The same book of a game that is at `place`.
    #[cfg(test)]
    pub(crate) fn at(self, place: Place) -> Book {
        Book { folder: Folder::held_by(place.word()), ..self }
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
        self.two.as_ref().or(self.alone.as_ref())
    }

    /// Every game that waits: that for two, and that for one behind it.
    pub(crate) fn games(&self) -> impl Iterator<Item = &Arc<Game>> {
        self.two.iter().chain(&self.alone)
    }

    /// Where the game is, when it isn't here, and whether it was asked for.
    pub(crate) fn elsewhere(&self) -> Option<(Place, bool)> {
        Place::Window.elsewhere(&self.folder)
    }

    /// Whether the window is to give its game back, for another place that
    /// asked for it.
    pub(crate) fn is_asked(&self) -> bool {
        self.asked.is_some()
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
        self.was_closed = false;
        if game.choice() == Choice::Two {
            self.two = Some(game);
            return;
        }
        self.two = None;
        if let Some(kept) = UnderWay::of(&game) {
            self.has_ended = false;
            self.write(kept, BookCommand::Written, cx);
        }
        self.alone = Some(game);
    }

    /// Forgets the game under way, whose place another takes.
    fn forget(&mut self, choice: Choice, cx: &mut ModelCx<Book>) {
        self.two = None;
        if choice != Choice::Two && self.alone.take().is_some() {
            self.empty(cx);
        }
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
        self.two = None;
        if game.choice() != Choice::Two {
            (self.alone, self.has_ended) = (None, true);
            self.save_results(cx);
        }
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

    /// Reads the files if the games can be had here, for which the other
    /// place is asked where `wanted`.
    fn open(&self, wanted: bool, cx: &mut ModelCx<Book>) {
        if let Some(path) = self.path.clone() {
            let work = move || kept::open(&path, Place::Window, wanted);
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
            // The terminal may have written the preferences meanwhile.
            cx.read_stored_again();
        }
        self.results = opened.results;
        self.alone = opened.under_way.map(Arc::new);
        let moved = |game: &Arc<Game>| game.seen().played_ms > 0;
        self.was_closed = self.alone.as_ref().is_some_and(moved);
        self.is_new = !from_there
            && self.notices.is_empty()
            && self.results.last.is_empty()
            && self.alone.is_none();
    }

    fn not_kept(&mut self, why: FileError) {
        if !self.told {
            self.told = true;
            self.notices.push(Notice::NotKept(why));
        }
    }

    /// Looks whether the other place asked for the game, or has let go of
    /// it.
    fn look(&self, cx: &mut ModelCx<Book>) {
        if self.folder.is_asked_for() {
            self.open(true, cx);
        } else if let Some(path) = self.path.clone().filter(|_| self.folder.has_turn()) {
            let work = move || Turn::asked(&path).map(|who| Place::Window.beside(&who));
            cx.spawn_blocking(work, BookCommand::Asked).latest("asked");
        }
    }

    /// Lets go of the games for the place that asked, once what the window
    /// has just given back is written.
    fn let_go(&mut self, cx: &mut ModelCx<Book>) {
        let Some(place) = self.asked.take() else { return };
        if self.has_ended {
            self.empty(cx);
        }
        if let Some(turn) = self.folder.hand_over(place.word()) {
            cx.let_go(turn);
        }
        (self.alone, self.two) = (None, None);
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
    /// Looks whether the other place asked for the game or let it go.
    #[command(internal)]
    Look,
    /// The place that asks for the game, if one does.
    #[command(internal)]
    Asked(Option<Place>),
    /// Lets go of the game, which the window has given back.
    #[command(internal)]
    LetGo,
    /// Asks the terminal the game is in for it.
    #[command(not_scriptable)]
    BringItHere,
    /// The person has read the notice.
    #[command(internal)]
    Dismiss,
    /// Keeps the game under way as it stands now.
    #[command(internal)]
    Keep(Arc<Game>),
    /// Forgets the game under way, whose place a game of this choice takes.
    #[command(internal)]
    Forget(Choice),
    /// Takes note of a maze that is cleared, in this game.
    #[command(internal)]
    Cleared(Arc<Game>),
    /// Takes a game that ended.
    #[command(internal)]
    Ended(Arc<Game>),
    /// Empties the statistics: the best lists, the counts, the days and the
    /// mazes reached.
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
        match (command, self.elsewhere()) {
            // The files are the other place's, and what they hold was not read.
            (BookCommand::StartOver, Some((Place::Terminal, _))) => {
                CommandState::unavailable(t!("elsewhere-terminal"))
            }
            (BookCommand::StartOver, Some((Place::Window, _))) => {
                CommandState::unavailable(t!("elsewhere-window"))
            }
            _ => CommandState::available(),
        }
    }

    fn acts_on(&self, command: &BookCommand, on: &mut ActsOn) {
        if matches!(command, BookCommand::StartOver) {
            on.text(t!("book-holds-mazes"), format::number(self.results.cleared.len()));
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
            self.asked.is_some().then(|| after(ANSWERS_WITHIN, |_| BookCommand::LetGo)),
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
            BookCommand::Asked(place) => self.asked = place,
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
            BookCommand::Forget(choice) => self.forget(choice, cx),
            BookCommand::Cleared(game) => {
                let seen = game.seen();
                if let (Status::Cleared, Some(maze)) = (seen.status, seen.maze) {
                    for results in self.every_results() {
                        results.maze_cleared(maze.number, seen.helped);
                    }
                    self.save_results(cx);
                }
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
    /// The way to play and its choices, such as "Classic · Normal · Walls".
    pub(crate) game: String,
    /// The best score.
    pub(crate) best: u32,
}

#[queries]
impl Book {
    /// The best score of each way to play that has one.
    fn statistics(&self) -> Vec<Row> {
        let row =
            |choice: Choice, best| Row { game: words::said(&words::whole_choice(choice)), best };
        let lists = self.results.classic.iter().filter_map(|list| {
            let List { size, edges, speed, .. } = *list;
            Some(row(Choice::Classic { size, edges, speed }, list.best.first()?.points))
        });
        let mazes = self.results.maze_best.iter();
        let mazes = mazes.map(|&(speed, best)| row(Choice::Maze { number: 1, speed }, best));
        lists.chain(mazes).collect()
    }
}
