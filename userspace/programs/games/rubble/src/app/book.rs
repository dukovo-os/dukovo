// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pages know of the games that ended and of the one under way: the
//! app's model [`Book`], which reads and writes the files of [`kept`].
//!
//! The window records a game here when it ends and hands on the one it plays
//! whenever the loop gives it, and every page reads the results from here.
//! The files are read in a task and written by DukUI, off the UI thread.
//!
//! The book plays only while the games are [here](Folder). Another window of
//! the game, as one of a second session, asks for them by a file in the
//! folder, whose names the book follows. Then the window has the loop give
//! its game back and says so ([`BookCommand::LetGo`]), and DukUI lets go of
//! the turn once all is written.
//!
//! [`kept`]: crate::kept

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dukui::prelude::*;
use dukui::stored::{Folder, SetAside, Turn};
use dukui::{ActsOn, FileError, StoredFile};

use super::words;
use crate::kept::{self, Opened, Recorded, Results, UnderWay};
use crate::levels;
use crate::rules::{Choice, Game, Speed, Status};

/// How long the game's window has to give the game back to another one.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// Something that the person is told once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    /// A damaged file.
    Aside(SetAside),
    /// The games can't be kept, and why.
    NotKept(FileError),
    /// The best scores of the earlier version are here.
    Earlier,
}

/// A game and the person's own wall it is played with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    pub(crate) game: Arc<Game>,
    /// The name of the wall's file; none for a level of the journey.
    pub(crate) wall: Option<String>,
}

/// The app's results and its game under way.
#[derive(Debug)]
pub(crate) struct Book {
    /// Where the folder is that all of it is kept in; none for a preview.
    path: Option<PathBuf>,
    /// That folder once it is open, which says whether the games are here.
    folder: Folder,
    /// Whether the files were read.
    is_read: bool,
    /// Whether the files were there as at a first start: no game was ever
    /// played, and there was nothing to tell.
    is_new: bool,
    pub(crate) results: Results,
    /// The game that the window can go on with.
    under_way: Option<Kept>,
    /// Whether it is from before the app started.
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
            under_way: None,
            was_closed: false,
            set_aside: Vec::new(),
            recorded: Recorded::default(),
            notices: Vec::new(),
            told: false,
            asked: false,
            has_ended: false,
        }
    }

    /// The same book with `kept` under way since before the app started.
    #[cfg(test)]
    pub(crate) fn since_before(self, kept: Kept) -> Book {
        Book { under_way: Some(kept), was_closed: true, ..self }
    }

    /// The same book of a game that is in another window.
    #[cfg(test)]
    pub(crate) fn elsewhere(self) -> Book {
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

    /// The game that the window can go on with.
    pub(crate) fn under_way(&self) -> Option<&Kept> {
        self.under_way.as_ref()
    }

    /// Whether the games are in another window, and whether that was asked
    /// for them.
    pub(crate) fn is_elsewhere(&self) -> Option<bool> {
        self.folder.elsewhere().map(|_| self.folder.is_asked_for())
    }

    /// Whether the files were read, and are this window's.
    pub(crate) fn is_here(&self) -> bool {
        self.is_read && self.is_elsewhere().is_none()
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

    /// The best score of the journey at `speed`, 0 for none.
    pub(crate) fn best(&self, speed: Speed) -> u32 {
        self.results.journey_at(speed).next().map_or(0, |best| best.points)
    }

    /// Takes `kept` as the game under way.
    fn keep(&mut self, kept: Kept, cx: &mut ModelCx<Book>) {
        (self.was_closed, self.has_ended) = (false, false);
        let under_way = UnderWay::of(&kept.game, kept.wall.as_deref());
        self.write(under_way, BookCommand::Written, cx);
        self.under_way = Some(kept);
    }

    /// Takes `kept`, whose game is over. It stays in its file until the
    /// results are in theirs: where the computer stops between the two, or
    /// the disk is full, the game is there at the next start.
    fn end(&mut self, kept: &Kept, cx: &mut ModelCx<Book>) {
        let (seen, choice, today) = (kept.game.seen(), kept.game.choice(), cx.today());
        let record =
            |results: &mut Results| results.record(&seen, choice, kept.wall.as_deref(), today);
        self.recorded = record(&mut self.results);
        for aside in &mut self.set_aside {
            record(aside);
        }
        (self.under_way, self.has_ended) = (None, true);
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

    /// Reads the files if the games can be had here, for which another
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
        if self.results.tells_of_earlier {
            self.notices.push(Notice::Earlier);
        }
        let UnderWay { game, wall } = opened.under_way;
        self.under_way = game.map(|game| Kept { game: Arc::new(game), wall });
        let moved = |kept: &Kept| kept.game.seen().played_ms > 0;
        self.was_closed = self.under_way.as_ref().is_some_and(moved);
        self.is_new = !from_there
            && self.notices.is_empty()
            && self.results.last.is_empty()
            && self.under_way.is_none();
    }

    fn not_kept(&mut self, why: FileError) {
        if !self.told {
            self.told = true;
            self.notices.push(Notice::NotKept(why));
        }
    }

    /// The person has read the notice that stood first.
    fn dismiss(&mut self, cx: &mut ModelCx<Book>) {
        if self.notices.is_empty() {
            return;
        }
        if self.notices.remove(0) == Notice::Earlier {
            self.results.tells_of_earlier = false;
            self.save_results(cx);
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
        self.under_way = None;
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
    /// The walls can't be kept.
    #[command(internal)]
    NotKept(FileError),
    /// Keeps the game under way as it stands now.
    #[command(internal)]
    Keep(Kept),
    /// Forgets the game under way, whose place another takes.
    #[command(internal)]
    Forget,
    /// Takes note of a level that is cleared, in this game.
    #[command(internal)]
    Cleared(Arc<Game>),
    /// Takes a game that ended.
    #[command(internal)]
    Ended(Kept),
    /// Takes note of who made the wall `id`: an AI client, or none.
    #[command(internal)]
    MadeBy {
        /// The name of its file.
        id: String,
        /// The client.
        maker: Option<String>,
    },
    /// Empties the statistics: the best lists, the counts and the levels
    /// reached.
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
        if matches!(command, BookCommand::StartOver) && self.is_elsewhere().is_some() {
            return CommandState::unavailable(t!("elsewhere"));
        }
        CommandState::available()
    }

    fn acts_on(&self, command: &BookCommand, on: &mut ActsOn) {
        if matches!(command, BookCommand::StartOver) {
            on.text(t!("book-holds-levels"), format::number(self.results.levels.len()));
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
            BookCommand::Written(Err(why))
            | BookCommand::ResultsWritten(Err(why))
            | BookCommand::NotKept(why) => self.not_kept(why),
            BookCommand::Look => self.look(cx),
            BookCommand::Asked(asked) => self.asked = asked,
            BookCommand::LetGo => self.let_go(cx),
            BookCommand::BringItHere => {
                if !self.folder.is_here() && !self.folder.is_asked_for() {
                    self.open(true, cx);
                }
            }
            BookCommand::Dismiss => self.dismiss(cx),
            BookCommand::Keep(kept) => self.keep(kept, cx),
            BookCommand::Forget => {
                if self.under_way.take().is_some() {
                    self.empty(cx);
                }
            }
            BookCommand::Cleared(game) => {
                if game.status() == Status::Cleared {
                    for results in self.every_results() {
                        results.level_cleared(&game.seen());
                    }
                    self.save_results(cx);
                }
            }
            BookCommand::Ended(kept) => self.end(&kept, cx),
            BookCommand::MadeBy { id, maker } => {
                for results in self.every_results() {
                    results.made_by(&id, maker.clone());
                }
                self.save_results(cx);
            }
            BookCommand::StartOver => {
                // The old version's scores are not this one's to forget.
                let earlier = self.results.earlier.clone();
                let new = Results { earlier, ..Results::default() };
                self.set_aside.push(std::mem::replace(&mut self.results, new));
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
    /// What was played, such as "The journey · Normal" or "Level 8 ·
    /// Keystone".
    pub(crate) game: String,
    /// The best score.
    pub(crate) best: u32,
}

#[queries]
impl Book {
    /// The best score of the journey at each speed and of each level that
    /// has one.
    fn statistics(&self) -> Vec<Row> {
        let row = |choice: Choice, best| Row { game: words::said(&words::choice(&choice)), best };
        let speeds = Speed::ALL.into_iter().map(|speed| (speed, self.best(speed)));
        let speeds = speeds.filter(|(_, best)| *best > 0);
        let journey = speeds.map(|(speed, best)| row(Choice::Journey { level: 1, speed }, best));
        let level = |number: u8| {
            let points = self.results.level(number)?.points;
            Some(row(Choice::Level { number, speed: Speed::Normal }, points))
        };
        journey.chain((1..=levels::COUNT).filter_map(level).filter(|row| row.best > 0)).collect()
    }
}
