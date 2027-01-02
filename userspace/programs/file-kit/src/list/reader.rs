// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The thread that reads a folder and stays to watch it.
//!
//! It knows the rows as the window has them, and tells only what differs.
//! It reads the names first and tells them as they come: a small folder in
//! one piece and with the facts of its first files, and of a large one
//! first as many of those at the top as the window puts in their places at
//! once, so that it opens with a full screen. Then it asks for the facts of
//! the rows on the screen, and for those of all others if the order needs
//! them. From then on it sleeps until the folder changes ([`watching`]) or
//! the window wants something ([`line`]).
//!
//! It keeps the folder open only while it works: an open folder would keep
//! its drive from being ejected.
//!
//! A row that is missing or too many: [`Reader::read_names`] for a folder
//! as it is opened, [`Reader::look`] for one that changed.
//!
//! [`line`]: super::line
//! [`watching`]: super::watching

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_job::why::why;
use file_work::names::is_unread;
use file_work::said::Why;
use libc::mode_t;
use sysapi::dir::Dir;

use super::counting::Counter;
use super::item::{Item, What};
use super::line::{Errand, Line, Over};
use super::looking::{self, At, Eye, HIDDEN, identity, may};
use super::news::{About, Change, Told};
use super::watching::{Changes, Watching};
use super::{AT_ONCE, Phase, Source, by_docd, by_findd};
use crate::drives::Room;
use crate::names::Name;
use crate::order::{Rank, sort_top};

/// How long a folder is read before the names that were found are shown. The
/// first frame waits longer than this for them (`HOLD`).
const FIRST: Duration = Duration::from_millis(12);
/// How long of that the facts of its first files may take, if all names are
/// read by then.
const FACTS: Duration = Duration::from_millis(5);
/// How long the window has to draw the first rows of a large folder, before
/// it is told of thousands more.
const DRAWN: Duration = Duration::from_millis(12);
/// The longest time between two pieces of a large folder.
const LONGEST: Duration = Duration::from_millis(400);
/// How long the thread asks for facts before it tells them and looks at
/// what else is wanted.
const PIECE: Duration = Duration::from_millis(50);
/// How many files are looked at between two looks at the clock.
pub(super) const CLOCK_EVERY: usize = 32;
/// How long changes are gathered before the next look at them. The first is
/// looked at right away.
const GATHER: Duration = Duration::from_millis(200);
/// How long the room on the drive may be out of date while files change.
const ROOM_AFTER: Duration = Duration::from_secs(2);
/// How often a folder that tells of no changes is asked for its time: one
/// on another computer.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// When a folder that came back is looked at once more: a drive is attached
/// a moment after its folder is made.
const CAME_BACK: [Duration; 5] = [
    Duration::from_millis(300),
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
    Duration::from_secs(30),
];

/// Reads `source` for `line` until `errand` is over. `first` says that the
/// window has no rows yet.
pub(super) fn run(line: &Line, errand: &Arc<Errand>, source: Source, first: bool) {
    let Err(Over) = match source {
        Source::Folder(path) => Reader::new(line, errand, path, first).run(),
        Source::Administrator(path, docd) => by_docd::folder(line, errand, &path, &docd, first),
        Source::Trash(docd) => by_docd::trash(line, errand, &docd, first),
        Source::Recent(docd) => by_docd::recent(line, errand, &docd, first),
        Source::Shared(list) => by_docd::shared(line, errand, &list, first),
        Source::Search(finder) => by_findd::run(line, errand, &finder, first),
    };
}

/// Why the thread does not go on with the folder.
enum Stop {
    /// Nobody wants it any more.
    Over,
    /// The folder is so.
    At(Phase),
}

impl From<Over> for Stop {
    fn from(Over: Over) -> Stop {
        Stop::Over
    }
}

/// A row as the window has it.
struct Row {
    item: Arc<Item>,
    /// Whether its facts were never asked for, or may be old.
    ask: bool,
    /// The reading of the folder in which it was met last.
    round: u32,
}

/// The folder as it was opened.
struct Place {
    /// What tells it from another at its path.
    identity: (u64, u64),
    /// When a name in it changed last.
    modified: (i64, i64),
    watching: Option<Watching>,
    /// Whether changes may come that the watch does not tell of.
    quiet: bool,
}

struct Reader<'a> {
    line: &'a Line,
    errand: &'a Arc<Errand>,
    path: String,
    eye: Eye,
    counter: Counter,
    rows: HashMap<Name, Row>,
    round: u32,
    hidden: HashSet<String>,
    /// The rows on the screen, and those of them that are still to be
    /// asked, the last first.
    seen: Arc<[Name]>,
    near: Vec<Name>,
    /// Whether the order needs the facts of all rows; those that are still
    /// to be asked, and how many there were.
    all: bool,
    rest: Vec<Name>,
    /// Whether when each was made is one of the facts the order needs.
    made: bool,
    of: usize,
    /// What the window was told last.
    phase: Option<Phase>,
    about: Option<About>,
    /// When the room is looked at next, if something changed since.
    about_at: Option<Instant>,
    /// Whether the window has rows of a thread before this one.
    others: bool,
}

impl<'a> Reader<'a> {
    fn new(line: &'a Line, errand: &'a Arc<Errand>, path: String, first: bool) -> Reader<'a> {
        Reader {
            line,
            errand,
            eye: Eye::new(line.language.clone()),
            counter: Counter::new(errand, &path),
            path,
            rows: HashMap::new(),
            round: 0,
            hidden: HashSet::new(),
            seen: Arc::default(),
            near: Vec::new(),
            all: false,
            rest: Vec::new(),
            made: false,
            of: 0,
            phase: None,
            about: None,
            about_at: None,
            others: !first,
        }
    }

    fn run(mut self) -> Result<Infallible, Over> {
        if self.others {
            self.turn_to(Phase::Reading)?;
        }
        let mut came_back = false;
        loop {
            self.errand.busy()?;
            match self.open() {
                Ok(place) => {
                    self.follow(place, came_back)?;
                    came_back = false;
                }
                Err(Stop::Over) => return Err(Over),
                Err(Stop::At(phase)) => {
                    came_back |= phase == Phase::Gone;
                    self.turn_to(phase)?;
                    self.wait()?;
                }
            }
        }
    }

    /// Tells the window how the folder is, if that is new.
    fn turn_to(&mut self, phase: Phase) -> Result<(), Over> {
        if self.phase.as_ref() == Some(&phase) {
            return Ok(());
        }
        self.phase = Some(phase.clone());
        self.errand.tell(Told::Phase(phase))
    }

    /// Opens the folder, watches it, and reads it.
    fn open(&mut self) -> Result<Place, Stop> {
        let mounts = self.eye.look_around(&self.path);
        let (far, may_ask) =
            (mounts.is_far(&self.path), self.errand.may_ask(mounts.top(&self.path)));
        if !may_ask {
            return Err(Stop::At(Phase::Trouble(Why::ServerGone)));
        }
        // The watch begins before the names are read, so that nothing can
        // change unseen in between.
        let watching = Watching::of(&self.path).ok();
        let at = self.open_folder()?;
        let status = at.dir.stat().map_err(|error| self.failed(&error))?;
        let quiet = far || watching.is_none();
        let place = Place {
            identity: identity(&status),
            modified: (status.st_mtime, status.st_mtime_nsec),
            watching,
            quiet,
        };
        self.counter.allow(!far);
        self.read_names(&at, far)?;
        self.tell_about(&at)?;
        self.turn_to(Phase::Ready)?;
        Ok(place)
    }

    /// The folder, open. A link at the end of its path is followed.
    fn open_folder(&mut self) -> Result<At, Stop> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(libc::O_DIRECTORY);
        match options.open(&self.path) {
            Ok(file) => Ok(At { dir: Dir::from(OwnedFd::from(file)), path: self.path.clone() }),
            Err(error) => Err(self.failed(&error)),
        }
    }

    /// How the folder is that could not be read for `error`.
    fn failed(&mut self, error: &io::Error) -> Stop {
        Stop::At(match error.raw_os_error() {
            Some(libc::ENOTDIR) => Phase::NotAFolder,
            Some(libc::EACCES | libc::EPERM) => {
                let owner = std::fs::metadata(&self.path).map(|status| status.uid());
                let name = owner.map(|uid| self.eye.owner(uid).to_string());
                Phase::Closed { owner: name.unwrap_or_default() }
            }
            _ => match why(error) {
                Why::Missing | Why::DriveGone => Phase::Gone,
                why => Phase::Trouble(why),
            },
        })
    }

    /// Waits until a folder that could not be read may be another one: the
    /// window asks for it again, or something changed on the way to it.
    fn wait(&mut self) -> Result<(), Over> {
        if self.line.wanted().again {
            // Whoever asked sees that it is tried.
            return self.turn_to(Phase::Reading);
        }
        let watching = Watching::for_return(&self.path).ok();
        // It may be there since it was looked for and not yet watched.
        if self.phase == Some(Phase::Gone) && std::fs::metadata(&self.path).is_ok() {
            return self.errand.pause(GATHER);
        }
        self.errand.rest()?;
        let watched = watching.as_ref().map(AsFd::as_fd);
        let every = watching.is_none().then_some(LOOK_AGAIN);
        self.errand.sleep(watched, every.map(|every| Instant::now() + every))?;
        self.errand.busy()?;
        // More of the way may come a moment later.
        self.errand.pause(GATHER)
    }

    /// Keeps the rows as the folder has them, until it is another one or
    /// gone.
    fn follow(&mut self, mut place: Place, came_back: bool) -> Result<(), Over> {
        let mut looks: VecDeque<Instant> = VecDeque::new();
        if came_back {
            looks.extend(CAME_BACK.map(|after| Instant::now() + after));
        }
        let mut changes = Changes::default();
        let mut look_from = Instant::now();
        let mut look_again = place.quiet.then(|| Instant::now() + LOOK_AGAIN);
        loop {
            let asked = self.take_wants(&mut changes)?;
            if let Some(watching) = &place.watching
                && Instant::now() >= look_from
            {
                watching.gather(&mut changes);
            }
            while looks.pop_front_if(|look| *look <= Instant::now()).is_some() {
                changes.itself = true;
            }
            if look_again.is_some_and(|look| look <= Instant::now()) {
                look_again = Some(Instant::now() + LOOK_AGAIN);
                changes.itself = true;
            }
            if changes.is_empty() && !self.has_to_ask() && !self.is_room_due() {
                let look = (Instant::now() < look_from).then_some(look_from);
                let until = [look, look_again, looks.front().copied(), self.about_at];
                let watching = place.watching.as_ref().filter(|_| look.is_none());
                self.errand.rest()?;
                let watched = watching.map(AsFd::as_fd);
                self.errand.sleep(watched, until.into_iter().flatten().min())?;
                continue;
            }
            let (began, changed) = (Instant::now(), !changes.is_empty());
            if !self.work(&mut place, std::mem::take(&mut changes), &asked)? {
                return Ok(());
            }
            if changed {
                // A folder that changes all the time takes half of the
                // thread's time at most.
                look_from = Instant::now() + began.elapsed().max(GATHER);
            }
        }
    }

    /// Takes in what the window wants, and gives the rows it asked about.
    fn take_wants(&mut self, changes: &mut Changes) -> Result<HashSet<Name>, Over> {
        let wanted = self.line.wanted();
        if !Arc::ptr_eq(&wanted.seen, &self.seen) {
            self.seen = wanted.seen;
            self.ask_near();
            self.counter.see(&self.seen);
        }
        if (wanted.all, wanted.made) != (self.all, self.made) {
            if wanted.made {
                self.ask_made();
            }
            (self.all, self.made) = (wanted.all, wanted.made);
            self.ask_rest()?;
        }
        if self.counter.turn(wanted.sizes) {
            self.count_folders();
        }
        changes.any |= wanted.again;
        changes.names.extend(wanted.look_at.iter().cloned());
        Ok(wanted.look_at.into_iter().collect())
    }

    /// Does a piece of what there is to do. False if the folder is another
    /// one now.
    fn work(
        &mut self,
        place: &mut Place,
        changes: Changes,
        asked: &HashSet<Name>,
    ) -> Result<bool, Over> {
        self.errand.busy()?;
        let over = |stop| match stop {
            Stop::Over => Err(Over),
            Stop::At(_) => Ok(false),
        };
        let at = match self.open_folder() {
            Ok(at) => at,
            Err(stop) => return over(stop),
        };
        let Ok(status) = at.dir.stat() else { return Ok(false) };
        if changes.ended || identity(&status) != place.identity {
            return Ok(false);
        }
        let modified = (status.st_mtime, status.st_mtime_nsec);
        let unseen = place.quiet && modified != place.modified;
        place.modified = modified;
        if changes.any || unseen || changes.names.contains(HIDDEN) {
            if let Err(stop) = self.read_names(&at, place.quiet) {
                return over(stop);
            }
            self.turn_to(Phase::Ready)?;
        }
        self.look(&at, changes.names, asked)?;
        self.ask(&at)?;
        if changes.itself || changes.any || self.is_room_due() {
            self.tell_about(&at)?;
        }
        Ok(true)
    }

    fn is_room_due(&self) -> bool {
        self.about_at.is_some_and(|at| at <= Instant::now())
    }

    /// Tells what the person may do in the folder and what room there is.
    fn tell_about(&mut self, at: &At) -> Result<(), Over> {
        self.about_at = None;
        let room = match self.path.as_str() {
            // It can be on no disk itself, and have the main disk's parts in it.
            path @ "/" => Room::at(Path::new(path)),
            _ => at.dir.statvfs().ok().map(|stats| Room::of(&stats)),
        };
        let about = About {
            may: may(&self.path, What::Folder),
            room: room.filter(|room| room.total > 0),
            is_far: self.eye.is_on_far(&self.path),
        };
        if self.about.replace(about) == Some(about) {
            return Ok(());
        }
        self.errand.tell(Told::About(about))
    }

    /// Reads the names, and tells of the rows that are new, others than they
    /// were, or gone. The facts of all others may be old from now on.
    fn read_names(&mut self, at: &At, far: bool) -> Result<(), Stop> {
        let (began, turn) = (Instant::now(), self.line.turn());
        self.round = self.round.wrapping_add(1);
        self.hidden = looking::hidden_names(&at.dir);
        let mut names = at.dir.names_iter().map_err(|error| self.failed(&error))?;
        let (mut met, mut first) = (Vec::new(), None);
        let (mut next, mut step) = (FIRST, FIRST);
        for count in 1.. {
            let read = names.read_typed().map_err(|error| self.failed(&error))?;
            let Some((name, mode)) = read else { break };
            // A name that is no text cannot be told to docd, nor opened.
            let Some(name) = name.to_str() else { continue };
            if self.meet(at, name, mode) {
                met.push(Name::from(name));
            }
            if count % CLOCK_EVERY == 0 && began.elapsed() >= next {
                if first.is_some() {
                    self.tell_rows(turn, std::mem::take(&mut met))?;
                } else {
                    first = Some(self.tell_first(at, far, began, turn, &mut met)?);
                }
                step = (step * 2).min(LONGEST);
                next = began.elapsed() + step;
            }
        }
        let (told, mut first) = match first {
            Some(first) => first,
            None => self.tell_first(at, far, began, turn, &mut met)?,
        };
        // What the person scrolls to next has its facts too.
        let until = if met.len() > AT_ONCE { told + DRAWN } else { began + FIRST };
        first.truncate(self.ask_first(at, &first, until));
        met.extend(first);
        self.tell_rows(turn, met)?;
        self.leave_out(turn)?;
        self.ask_near();
        self.ask_rest()?;
        self.counter.clear();
        self.count_folders();
        Ok(())
    }

    /// Notes that the folder has the name `name`, and says whether the
    /// window is to hear of it.
    fn meet(&mut self, at: &At, name: &str, mode: Option<mode_t>) -> bool {
        let hidden = self.hidden.contains(name) || name.starts_with('.');
        let mode = mode.or_else(|| at.dir.stat_at(name).ok()?.map(|status| status.st_mode));
        let what = mode.map_or(What::File, looking::what);
        if let Some(row) = self.rows.get_mut(name) {
            (row.round, row.ask) = (self.round, true);
            if row.item.what == what && row.item.hidden == hidden {
                return false;
            }
        }
        let name = Name::from(name);
        let mut item = self.item(&name, what, hidden);
        let mut ask = true;
        // Whether a link opens in the window decides where it stands.
        if what == What::Link
            && let Ok(Some((What::Link, facts))) = self.eye.facts(at, &name)
        {
            (item, ask) = (item.with_facts(facts), false);
        }
        self.rows.insert(name, Row { item: Arc::new(item), ask, round: self.round });
        true
    }

    /// The row of the file `name`, of which only this is known.
    fn item(&self, name: &Name, what: What, hidden: bool) -> Item {
        self.eye.item(Arc::clone(name), Arc::clone(name), what, hidden)
    }

    /// Tells the window of those of the rows `met` that stand at the top, as
    /// many as it puts in their places at once, with the facts of the first
    /// of them unless the folder is `far`. What is still to be told is left
    /// in `met`. Returns when it told them, and those whose facts are still
    /// to be asked.
    fn tell_first(
        &mut self,
        at: &At,
        far: bool,
        began: Instant,
        turn: u64,
        met: &mut Vec<Name>,
    ) -> Result<(Instant, Vec<Name>), Over> {
        self.sort_first(met);
        let rest = met.split_off(met.len().min(AT_ONCE));
        let first = std::mem::replace(met, rest);
        let asked = if far { first.len() } else { self.ask_first(at, &first, began + FACTS) };
        let later = first[asked..].to_vec();
        self.tell_rows(turn, first)?;
        Ok((Instant::now(), later))
    }

    /// Brings those of the rows `names` that stand at the top of the window's
    /// list to the front, in their order, if they are too many to ask for the
    /// facts of all at once. Of a large folder no more are sorted than are
    /// told first.
    fn sort_first(&self, names: &mut Vec<Name>) {
        if names.len() <= CLOCK_EVERY {
            return;
        }
        let ranking = self.line.ranking();
        let rank = |name: Name| Some(ranking.rank(&self.rows.get(&name)?.item));
        let mut ranks: Vec<Rank> = names.drain(..).filter_map(rank).collect();
        sort_top(&mut ranks, AT_ONCE);
        names.extend(ranks.into_iter().map(Rank::into_key));
    }

    /// Asks for the facts of a few of the rows `names`, and of as many more
    /// as can be until `until`. Returns how many it asked for.
    fn ask_first(&mut self, at: &At, names: &[Name], until: Instant) -> usize {
        let mut asked = 0;
        for names in names.chunks(CLOCK_EVERY) {
            for name in names {
                self.ask_one(at, name, false);
            }
            asked += names.len();
            if Instant::now() >= until {
                break;
            }
        }
        asked
    }

    /// Tells the window of the rows `names` as they are now.
    fn tell_rows(&self, turn: u64, names: Vec<Name>) -> Result<(), Over> {
        let here = |name| Some(Change::Here(Arc::clone(&self.rows.get(&name)?.item)));
        self.tell_changes(turn, names.into_iter().filter_map(here).collect())
    }

    fn tell_changes(&self, turn: u64, changes: Vec<Change>) -> Result<(), Over> {
        self.errand.check()?;
        if changes.is_empty() {
            return Ok(());
        }
        self.errand.tell(Told::Rows { turn, changes })
    }

    /// Takes out the rows that this reading of the folder did not meet.
    fn leave_out(&mut self, turn: u64) -> Result<(), Over> {
        let round = self.round;
        let gone = self.rows.extract_if(|_, row| row.round != round);
        let gone = gone.map(|(name, _)| Change::Gone(name)).collect();
        self.tell_changes(turn, gone)?;
        if std::mem::take(&mut self.others) {
            self.errand.tell(Told::Only(self.rows.keys().cloned().collect()))?;
        }
        Ok(())
    }

    /// Looks at the files `names`, which changed. The window hears of those
    /// in `asked` even if they are as they were.
    fn look(&mut self, at: &At, names: HashSet<Name>, asked: &HashSet<Name>) -> Result<(), Over> {
        if names.is_empty() {
            return Ok(());
        }
        self.eye.look_around(&self.path);
        self.about_at.get_or_insert_with(|| Instant::now() + ROOM_AFTER);
        let (mut turn, mut until) = (self.line.turn(), Instant::now() + PIECE);
        let mut changes = Vec::new();
        for (count, name) in names.into_iter().enumerate() {
            if count % CLOCK_EVERY == 0 && Instant::now() >= until {
                self.tell_changes(turn, std::mem::take(&mut changes))?;
                (turn, until) = (self.line.turn(), Instant::now() + PIECE);
            }
            let changed = self.look_at(at, &name);
            let same = || {
                let row = self.rows.get(&name).filter(|_| asked.contains(&name))?;
                Some(Change::Here(Arc::clone(&row.item)))
            };
            changes.extend(changed.or_else(same));
        }
        self.tell_changes(turn, changes)
    }

    fn look_at(&mut self, at: &At, name: &Name) -> Option<Change> {
        if let Some(row) = self.rows.get_mut(name) {
            row.ask = true;
            let change = self.ask_one(at, name, false);
            if change.is_some() {
                self.count_anew(name);
            }
            return change;
        }
        let hidden = self.hidden.contains(&**name);
        let item = if self.eye.is_far(name) {
            Arc::new(self.item(name, What::Folder, hidden))
        } else {
            let (what, facts) = self.eye.facts(at, name).ok()??;
            Arc::new(self.item(name, what, hidden).with_facts(facts))
        };
        let row = Row { item: Arc::clone(&item), ask: false, round: self.round };
        self.rows.insert(Arc::clone(name), row);
        self.count_anew(name);
        Some(Change::Here(item))
    }

    /// Whether there are rows whose facts are wanted.
    fn has_to_ask(&self) -> bool {
        !self.near.is_empty() || !self.rest.is_empty()
    }

    /// Lists the rows on the screen, to be asked for what is not known of
    /// them.
    fn ask_near(&mut self) {
        self.near = self.seen.iter().rev().cloned().collect();
    }

    /// Has the rows asked once more that do not say when they were made.
    fn ask_made(&mut self) {
        for row in self.rows.values_mut() {
            row.ask |= row.item.facts.as_ref().is_none_or(|facts| facts.made.is_none());
        }
    }

    /// Lists the rows whose facts the order waits for.
    fn ask_rest(&mut self) -> Result<(), Over> {
        let wanted = self.rows.iter().filter(|(_, row)| self.all && row.ask);
        self.rest = wanted.map(|(name, _)| Arc::clone(name)).collect();
        let before = std::mem::replace(&mut self.of, self.rest.len());
        if before > 0 && self.of == 0 {
            // The order waits no longer.
            self.errand.tell(Told::Facts(0, 0))?;
        }
        Ok(())
    }

    /// Asks for the facts that are wanted, those on the screen first, for no
    /// longer than [`PIECE`].
    fn ask(&mut self, at: &At) -> Result<(), Over> {
        if !self.has_to_ask() {
            return Ok(());
        }
        let (turn, until) = (self.line.turn(), Instant::now() + PIECE);
        let mut changes = Vec::new();
        while Instant::now() < until
            && let Some(name) = self.near.pop()
        {
            changes.extend(self.ask_one(at, &name, true));
        }
        while !self.rest.is_empty() && Instant::now() < until {
            for name in self.rest.split_off(self.rest.len().saturating_sub(CLOCK_EVERY)) {
                changes.extend(self.ask_one(at, &name, false));
            }
        }
        self.tell_changes(turn, changes)?;
        if self.of > 0 {
            self.errand.tell(Told::Facts(self.of - self.rest.len(), self.of))?;
            if self.rest.is_empty() {
                self.of = 0;
            }
        }
        Ok(())
    }

    /// Asks for the facts of the row `name` if they are not there or may be
    /// old, and, for one that is or was on the screen, for when it was made
    /// and what the person may do with it.
    fn ask_one(&mut self, at: &At, name: &Name, near: bool) -> Option<Change> {
        let row = self.rows.get(name)?;
        let access = row.item.access();
        if !row.ask && (!near || access.is_some()) || self.eye.is_far(name) {
            return None;
        }
        let found = self.eye.facts(at, name);
        let row = self.rows.get_mut(name)?;
        row.ask = false;
        let (what, mut facts) = match found {
            Ok(Some(found)) => found,
            // It is there, and all that can be said of it is that.
            Ok(None) if is_unread(name) => return None,
            Ok(None) => {
                self.rows.remove(name);
                self.counter.leave_out(name);
                return Some(Change::Gone(Arc::clone(name)));
            }
            // The row stays without them.
            Err(_) => return None,
        };
        let was_near = near || access.is_some();
        if was_near || self.made {
            facts.made = looking::made(at, name);
        }
        if was_near {
            facts.access = Some(looking::access(at, name, what, &facts));
        }
        if row.item.what == what && row.item.facts.as_deref() == Some(&facts) {
            return None;
        }
        let item = if row.item.what == what {
            row.item.with_facts(facts)
        } else {
            let hidden = row.item.hidden;
            self.eye.item(Arc::clone(name), Arc::clone(name), what, hidden).with_facts(facts)
        };
        row.item = Arc::new(item);
        Some(Change::Here(Arc::clone(&row.item)))
    }

    /// Has every folder counted that was not yet.
    fn count_folders(&mut self) {
        let folders = self.rows.values().filter(|row| row.item.what == What::Folder);
        let names = folders.map(|row| Arc::clone(&row.item.key)).collect();
        self.counter.count(names);
    }

    /// Has the folder `name` counted once more, if it is one.
    fn count_anew(&mut self, name: &Name) {
        if self.rows.get(name).is_some_and(|row| row.item.what == What::Folder) {
            self.counter.count(vec![Arc::clone(name)]);
        }
    }
}
