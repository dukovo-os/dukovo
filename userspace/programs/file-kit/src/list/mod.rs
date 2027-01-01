// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a folder, as a tab holds them.
//!
//! A [`Folder`] is state of the component that shows it. A thread of its
//! own reads the folder and stays to watch it ([`reader`]), so that a drive
//! that is slow, or a computer that does not answer, holds up no window.
//! What the thread finds comes as [`News`] through a subscription:
//!
//! ```ignore
//! fn subscriptions(&self) -> Subscriptions<TabCommand> {
//!     Subscriptions::none().add(self.folder.news(TabCommand::News))
//! }
//!
//! fn run(&mut self, command: TabCommand, cx: &mut Cx<Tab>) {
//!     match command {
//!         TabCommand::News(news) => {
//!             let heard = self.folder.hear(news, cx);
//!             heard.gone.iter().for_each(|key| self.chosen.remove(key));
//!         }
//!         TabCommand::Seen(visible) => self.folder.on_screen(&visible),
//!         ..
//!     }
//! }
//!
//! fn rows(&self) -> Keys<Name> {
//!     self.folder.keys()
//! }
//! ```
//!
//! Names come first, with what each is, and are shown at once. The facts of
//! the rows on the screen follow; those of all others only if the order
//! needs them. A change on the disk moves, adds or takes away its own row
//! and no other, so the list keeps its scroll place, and the window keeps
//! what is chosen but for what is gone.
//!
//! Rows that are not as the disk has them come from [`reader`]; rows in a
//! wrong place from [`order`](crate::order).

mod by_docd;
mod by_findd;
mod changes;
mod counting;
mod fitting;
#[cfg(test)]
mod folder_tests;
mod item;
mod line;
mod looking;
mod named;
mod news;
mod only;
mod page;
mod reader;
#[cfg(test)]
mod reader_tests;
mod rows;
mod watching;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dukui::{Commands, Component, Cx, DateTime, Keys, Sorted, Subscription, Visible};
use file_work::said::Why;

use crate::Language;
use crate::drives::Room;
use crate::names::Name;
use crate::order::{Group, Order, Rank, Ranking};
use crate::search::{Finder, Progress, Search};
use crate::work::{Docd, Failure};

pub use by_docd::local_time;
pub use by_findd::Firsts;
pub use counting::inside;
use fitting::Pattern;
pub use item::{Access, Facts, Found, FoundIn, InTrash, Inside, Item, Leads, May, There, What};
use line::Line;
pub use named::{at, beside, in_full};
pub use news::News;
use news::{About, Told};
use only::Shows;
pub use only::{Only, ends};
pub use page::{Page, hidden_in, is_hidden, page};
use rows::Rows;

/// The most changed rows that are put in their places at once. More are
/// sorted on the pool of threads, and are in their places a moment later.
const AT_ONCE: usize = 1_000;

/// How long the window that opens a folder waits for its files before it
/// shows it without them: about one refresh of the display. The thread that
/// reads it tells those of a small one after 5 ms and the first of a large
/// one after 12 ms, and has the rest of this time to sort them on a slow
/// processor.
const HOLD: Duration = Duration::from_millis(20);

/// Counts the folders this program opened, for a number that no two have.
static OPENED: AtomicU64 = AtomicU64::new(0);

/// How a folder is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Its names are being read. The rows that were read are there.
    Reading,
    /// The drive or the computer it is on has not answered for a second.
    /// [`Folder::stop`] gives up on it.
    Waiting,
    /// It is read, and followed from now on.
    Ready,
    /// The person did not want to wait longer. [`Folder::read_again`] asks
    /// once more.
    Stopped,
    /// The person may not look into it. An administrator could let them.
    Closed {
        /// What its owner is called.
        owner: String,
    },
    /// It was deleted or moved, or its drive was taken out. It comes back by
    /// itself if the folder does.
    Gone,
    /// It is a file.
    NotAFolder,
    /// It could not be read, for this reason.
    Trouble(Why),
    /// docd, which was to say what is in it, did not, for this reason
    /// ([`words::refused`](crate::work::words::refused)).
    Refused(Failure),
}

/// How many rows there are, and what they hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// How many folders, links to folders among them.
    pub folders: usize,
    /// How many files and other things.
    pub files: usize,
    /// How many bytes the files and folders hold that this is known of.
    pub bytes: u64,
    /// Whether that is all of them: the facts of each file are there, and
    /// each folder was counted.
    pub whole: bool,
}

/// What news did to the rows, for the window to follow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// The keys of rows that are no longer there, to be taken out of what is
    /// chosen.
    pub gone: Vec<Name>,
    /// Those that [`Folder::expect`] named, once all of them are there: to
    /// be chosen and scrolled to.
    pub arrived: Option<Vec<Name>>,
}

/// How a folder's list is to be.
#[derive(Clone, Debug)]
pub struct Setup {
    /// The order.
    pub order: Order,
    /// Whether hidden files are shown.
    pub hidden: bool,
    /// What is shown at all.
    pub only: Only,
    /// Whether what folders hold is counted.
    pub sizes: bool,
    /// The language of the order.
    pub language: Language,
    /// The time.
    pub now: DateTime,
}

/// Where the rows come from.
#[derive(Clone, Debug)]
pub(crate) enum Source {
    /// The folder with this path, read by this program.
    Folder(String),
    /// The same, read by docd for an administrator.
    Administrator(String, Docd),
    /// The Trash of each drive, as docd knows it.
    Trash(Docd),
    /// The files that were used lately.
    Recent(Docd),
    /// The folders that others share with the person, as this file of
    /// authd's lists them.
    Shared(Arc<Path>),
    /// What findd finds.
    Search(Finder),
}

/// The rows of a folder and their order. One tab has one, and makes a new
/// one when it goes to another folder.
#[derive(Debug)]
pub struct Folder {
    source: Source,
    /// A number of its own, by which its subscription and its orders are
    /// known.
    number: u64,
    line: Arc<Line>,
    phase: Phase,
    rows: Rows,
    ranking: Ranking,
    sorted: Sorted<Name, Rank, Group>,
    shows: Shows,
    count: Count,
    hidden_count: usize,
    /// How many of the shown rows have a size that is not known yet.
    uncounted: usize,
    facts: Option<(usize, usize)>,
    about: About,
    progress: Progress,
    /// The rows that are being deleted for good, each with its job.
    deleting: HashMap<Name, Option<u64>>,
    /// Rows the window took out before the thread said that they are gone,
    /// each with the turn it was in: whatever was seen before says nothing
    /// about them.
    left: HashMap<Name, u64>,
    expected: Vec<Name>,
}

impl Folder {
    /// The folder with the path `path`.
    #[must_use]
    pub fn new(path: impl Into<String>, setup: Setup) -> Folder {
        Folder::of(Source::Folder(path.into()), setup)
    }

    /// The folder with the path `path` as an administrator sees it, once
    /// one agreed: docd opens the trusted prompt.
    #[must_use]
    pub fn as_administrator(path: impl Into<String>, docd: Docd, setup: Setup) -> Folder {
        Folder::of(Source::Administrator(path.into(), docd), setup)
    }

    /// What is in the Trash of each drive.
    #[must_use]
    pub fn trash(docd: Docd, setup: Setup) -> Folder {
        Folder::of(Source::Trash(docd), setup)
    }

    /// The files that were opened or saved lately, whichever program it was.
    #[must_use]
    pub fn recent(docd: Docd, setup: Setup) -> Folder {
        Folder::of(Source::Recent(docd), setup)
    }

    /// The folders that others here share with the person, as the file at
    /// `list` has them ([`file_work::shared`]).
    #[must_use]
    pub fn shared(list: Arc<Path>, setup: Setup) -> Folder {
        Folder::of(Source::Shared(list), setup)
    }

    /// The files that fit `search`, wherever they are. Hidden ones among
    /// them are shown, since they were asked for.
    #[must_use]
    pub fn search(finder: Finder, search: Arc<Search>, setup: Setup) -> Folder {
        let folder = Folder::of(Source::Search(finder), Setup { hidden: true, ..setup });
        folder.line.look_for(search);
        folder
    }

    /// Looks for something else from now on. The rows stay until the first
    /// of those that fit are there.
    pub fn look_for(&mut self, search: Arc<Search>) {
        self.line.look_for(search);
    }

    /// Ends the search with what it found until now.
    pub fn end_search(&self) {
        self.line.end_search();
    }

    /// How far the search is.
    #[must_use]
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    fn of(source: Source, setup: Setup) -> Folder {
        let Setup { order, hidden, only, sizes, language, now } = setup;
        let ranking = Ranking::new(order, language, now);
        Folder {
            source,
            number: OPENED.fetch_add(1, Ordering::Relaxed),
            line: Arc::new(Line::new(ranking.clone(), sizes)),
            phase: Phase::Reading,
            rows: Rows::new(),
            ranking,
            sorted: Sorted::with_sections(Rank::group),
            shows: Shows { hidden, only },
            count: Count { whole: true, ..Count::default() },
            hidden_count: 0,
            uncounted: 0,
            facts: None,
            about: About { may: May { open: true, change: true }, room: None, is_far: false },
            progress: Progress::default(),
            deleting: HashMap::new(),
            left: HashMap::new(),
            expected: Vec::new(),
        }
    }

    /// The path of the folder; none for the Trash and a search.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        match &self.source {
            Source::Folder(path) | Source::Administrator(path, _) => Some(path),
            Source::Trash(_) | Source::Recent(_) | Source::Shared(_) | Source::Search(_) => None,
        }
    }

    /// What is found about the folder from now on, for the component's
    /// `subscriptions`. The thread that reads begins with it and ends when
    /// it is no longer asked for.
    pub fn news<C: Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let (line, source) = (Arc::clone(&self.line), self.source.clone());
        dukui::subscription::stream(("file-kit.folder", self.number), move || {
            line::start(&line, source.clone())
        })
        .map(make)
        .hold_frame(HOLD)
    }

    /// Takes in what was found.
    pub fn hear<T: Component>(&mut self, news: News, cx: &mut Cx<T>) -> Heard {
        let mut heard = Heard::default();
        let News(told) = news;
        match &*told {
            Told::Rows { turn, changes } => self.change(*turn, changes, &mut heard, cx),
            Told::Only(names) => self.leave_only(names, &mut heard, cx),
            Told::Inside(inside) => self.fill_in(inside, cx),
            Told::Phase(phase) => self.phase = phase.clone(),
            Told::About(about) => self.about = *about,
            Told::Facts(there, of) => self.facts = (there < of).then_some((*there, *of)),
            Told::Search(progress) => self.progress = progress.clone(),
        }
        heard
    }

    /// How the folder is.
    #[must_use]
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Whether its rows are there, or the first of them on their way. Else
    /// there is something to say in their place.
    #[must_use]
    pub fn has_rows(&self) -> bool {
        match self.phase {
            Phase::Reading | Phase::Ready => true,
            Phase::Waiting => !self.keys().is_empty(),
            _ => false,
        }
    }

    /// What the person may do in the folder itself: look into it, and make,
    /// rename and take away what is in it. Everything until it is known.
    #[must_use]
    pub fn may(&self) -> May {
        self.about.may
    }

    /// The room on the drive the folder is on, once that is known.
    #[must_use]
    pub fn room(&self) -> Option<Room> {
        self.about.room
    }

    /// Whether the folder is on another computer or on a phone, wherever
    /// that is attached.
    #[must_use]
    pub fn is_far(&self) -> bool {
        self.about.is_far
    }

    /// How far the facts are that the order waits for, from 0 to 1: a thin
    /// bar shows it. None when it waits for none.
    #[must_use]
    pub fn waits_for_facts(&self) -> Option<f32> {
        self.facts.map(|(there, of)| there as f32 / of as f32)
    }

    /// The keys of the rows to show, in order, for a list's items.
    #[must_use]
    pub fn keys(&self) -> Keys<Name> {
        self.sorted.keys()
    }

    /// Each group with how many of the rows are its, in order, for a list's
    /// sections.
    #[must_use]
    pub fn groups(&self) -> &[(Group, usize)] {
        self.sorted.sections()
    }

    /// The row with the key `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Arc<Item>> {
        self.rows.get(key)
    }

    /// How many rows are shown, and what they hold.
    #[must_use]
    pub fn count(&self) -> Count {
        Count { whole: self.uncounted == 0, ..self.count }
    }

    /// How many rows are hidden and not shown.
    #[must_use]
    pub fn hidden_count(&self) -> usize {
        self.hidden_count
    }

    /// How many of `keys` are rows, and what they hold.
    #[must_use]
    pub fn count_of<'a>(&self, keys: impl IntoIterator<Item = &'a Name>) -> Count {
        let mut count = Count { whole: true, ..Count::default() };
        for item in keys.into_iter().filter_map(|key| self.get(key)) {
            count.add(item);
            count.whole &= item.size().is_some() || item.what == What::Link;
        }
        count
    }

    /// Tells the thread which rows are on the screen, so that their facts
    /// come first: the window sends it on from the list's `on_visible`.
    pub fn on_screen(&self, visible: &Visible<Name>) {
        self.line.want(visible.keys().iter().chain(visible.ahead().iter()).cloned().collect());
    }

    /// The same for a place that shows all its rows at once, or the first of
    /// them, and has no list.
    pub fn show_rows(&self, keys: Vec<Name>) {
        self.line.want(keys);
    }

    /// The order.
    #[must_use]
    pub fn order(&self) -> Order {
        self.ranking.order
    }

    /// Sorts the list another way. The rows stand as they did until they
    /// are sorted.
    pub fn set_order<T: Component>(&mut self, order: Order, cx: &mut Cx<T>) {
        self.ranking.order = order;
        self.line.want_for(order);
        self.sort(cx);
    }

    /// Whether hidden files are shown.
    #[must_use]
    pub fn shows_hidden(&self) -> bool {
        self.shows.hidden
    }

    /// Shows hidden files, or does not. Those that are no longer shown are
    /// given back as gone.
    pub fn show_hidden<T: Component>(&mut self, show: bool, cx: &mut Cx<T>) -> Heard {
        self.show(Shows { hidden: show, only: self.shows.only.clone() }, cx)
    }

    /// Shows `only` these from now on. Those that are no longer shown are
    /// given back as gone.
    pub fn show_only<T: Component>(&mut self, only: Only, cx: &mut Cx<T>) -> Heard {
        self.show(Shows { hidden: self.shows.hidden, only }, cx)
    }

    fn show<T: Component>(&mut self, shows: Shows, cx: &mut Cx<T>) -> Heard {
        if shows == self.shows {
            return Heard::default();
        }
        let gone = self.rows.iter().filter(|item| self.shows.item(item) && !shows.item(item));
        let gone = gone.map(|item| Arc::clone(&item.key)).collect();
        self.shows = shows;
        self.count_again();
        self.sort(cx);
        Heard { gone, arrived: None }
    }

    /// Whether what folders hold is to be counted.
    pub fn count_folders(&self, count: bool) {
        self.line.want_sizes(count);
    }

    /// Goes on to the day `now` is in: "Today" is another day from then on.
    pub fn new_day<T: Component>(&mut self, now: DateTime, cx: &mut Cx<T>) {
        if self.ranking.turn_to(now) {
            self.sort(cx);
        }
    }

    /// Reads the folder again, also after [`stop`](Folder::stop).
    pub fn read_again(&mut self) {
        if !matches!(self.phase, Phase::Ready | Phase::Waiting) {
            self.phase = Phase::Reading;
        }
        self.line.read_again();
    }

    /// Gives up on a folder that does not answer. The thread that waits for
    /// it ends when the call it is in does.
    pub fn stop(&mut self) {
        self.phase = Phase::Stopped;
        self.line.stop();
    }

    /// The keys of the shown rows that `pattern` fits, in order: `*.jpg` and
    /// `page ?.odt` as a whole, and a word without a `*` or a `?` anywhere
    /// in the name.
    #[must_use]
    pub fn fitting(&self, pattern: &str) -> Vec<Name> {
        let pattern = Pattern::new(pattern, &self.ranking.language);
        self.shown(|item| pattern.fits(&item.name))
    }

    /// The keys of the shown rows of the same kind as `key`, in order.
    #[must_use]
    pub fn of_the_kind_of(&self, key: &str) -> Vec<Name> {
        let Some(kind) = self.get(key).map(|item| item.kind) else { return Vec::new() };
        self.shown(|item| item.kind == kind)
    }

    fn shown(&self, fits: impl Fn(&Item) -> bool) -> Vec<Name> {
        let keys = self.sorted.keys();
        keys.iter().filter(|key| self.get(key).is_some_and(|item| fits(item))).cloned().collect()
    }
}
