// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of a search: what findd(8) says of a file, and what the disk
//! does.
//!
//! The rows are of many folders, so each is known by its whole path. The
//! disk is asked for those on the screen, and for all if the order needs
//! it. One that is on another computer is asked for only on the screen.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use finding::ask::{Find, LINES_MOST, Row as File};
use finding::class::Class;
use finding::lines::{Line as Shown, Wanted as Words};
use finding::order::Why;
use finding::question::Question;
use finding::text::PlainText;
use finding::walk::Inside as _;
use sysapi::dir::Dir;

use crate::list::counting::Counter;
use crate::list::item::{Found, FoundIn, Item, What};
use crate::list::line::{Errand, Line, Over, Wanted};
use crate::list::looking::{self, At, Eye};
use crate::list::news::{Change, Told};
use crate::names::Name;
use crate::search::{Search, Within};

/// How long the disk is asked before the first rows show without its
/// answers. A test's machine may be slow, and has no person to wait.
const FIRST: Duration = Duration::from_millis(if cfg!(test) { 10_000 } else { 20 });
/// How long it is asked before the window hears of it and other things are
/// seen to.
const PIECE: Duration = Duration::from_millis(50);
/// How many rows are more than a screen has.
const SCREENFUL: usize = 40;

/// A row as the window has it.
struct Row {
    item: Arc<Item>,
    /// The asking in which it was found last.
    round: u64,
    /// Whether the disk was never asked for it, or may say something else
    /// by now.
    ask: bool,
    /// Whether its line was looked for.
    has_line: bool,
}

/// The rows, and what is still to be asked of them.
pub(super) struct Rows<'a> {
    line: &'a Line,
    errand: &'a Arc<Errand>,
    eye: Eye,
    counter: Counter,
    /// The folders whose size was asked for.
    counted: HashSet<Name>,
    rows: HashMap<Name, Row>,
    round: u64,
    /// The folders that are looked in, where it matters that something is
    /// in one of them itself.
    here: Vec<String>,
    /// What was asked for last.
    question: Question,
    seen: Arc<[Name]>,
    near: Vec<Name>,
    /// Whether the order needs the disk's answers for all rows; those that
    /// are still to be asked for, and how many there were.
    all: bool,
    rest: Vec<Name>,
    of: usize,
    /// Whether when each was made is one of them.
    made: bool,
    /// The folder that was asked last. It is open only while there are rows
    /// to ask for: an open folder keeps its drive from being ejected.
    at: Option<At>,
    /// Whether the window has rows of a thread before this one.
    others: bool,
}

impl<'a> Rows<'a> {
    pub(super) fn new(line: &'a Line, errand: &'a Arc<Errand>, others: bool) -> Rows<'a> {
        // The keys of the rows are whole paths.
        let mut counter = Counter::new(errand, "/");
        counter.allow(true);
        Rows {
            line,
            errand,
            eye: Eye::new(line.language.clone()),
            counter,
            counted: HashSet::new(),
            rows: HashMap::new(),
            round: 0,
            here: Vec::new(),
            question: Question::default(),
            seen: Arc::default(),
            near: Vec::new(),
            all: false,
            rest: Vec::new(),
            of: 0,
            made: false,
            at: None,
            others,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    /// Notes what the window wants to know of the rows.
    pub(super) fn want(&mut self, wanted: &Wanted) {
        for name in &wanted.look_at {
            self.counted.remove(name);
            if let Some(row) = self.rows.get_mut(name) {
                row.ask = true;
                self.near.push(Arc::clone(name));
            }
        }
        let is_new = !Arc::ptr_eq(&self.seen, &wanted.seen);
        if is_new {
            self.seen = Arc::clone(&wanted.seen);
            self.counter.see(&self.seen);
            self.ask_near();
        }
        if self.counter.turn(wanted.sizes) || is_new {
            self.count_seen();
        }
        let needs = wanted.all && !self.all || wanted.made && !self.made;
        if wanted.made && !self.made {
            for row in self.rows.values_mut() {
                row.ask |= row.item.facts.as_ref().is_none_or(|facts| facts.made.is_none());
            }
        }
        let ends = self.all && !wanted.all;
        (self.all, self.made) = (wanted.all, wanted.made);
        if needs || ends {
            self.ask_rest();
        }
    }

    /// Lists the rows on the screen, to be asked for.
    fn ask_near(&mut self) {
        self.near = self.seen.iter().rev().cloned().collect();
    }

    /// Lists the rows that the order waits for.
    fn ask_rest(&mut self) {
        let wanted = self.rows.iter().filter(|(_, row)| self.all && row.ask);
        self.rest = wanted.map(|(name, _)| Arc::clone(name)).collect();
        self.of = self.rest.len();
    }

    /// Has the folders on the screen counted that were not yet.
    fn count_seen(&mut self) {
        let is_folder = |name: &&Name| {
            let row = self.rows.get(*name);
            row.is_some_and(|row| row.item.what == What::Folder) && !self.eye.is_on_far(name)
        };
        let folders: Vec<Name> = self.seen.iter().filter(is_folder).cloned().collect();
        let new = folders.into_iter().filter(|name| self.counted.insert(Arc::clone(name)));
        self.counter.count(new.collect());
    }

    /// `find` is asked for `search`, `again` if it was before.
    pub(super) fn begin(&mut self, search: &Search, find: &Find, again: bool) {
        self.round += 1;
        self.eye.look_around("/");
        self.question = find.question.clone();
        // Large files stand by their size, wherever they are.
        let one_folder = search.within == Within::Folder && !self.question.is_for_large();
        self.here = if one_folder { find.folders.clone() } else { Vec::new() };
        for row in self.rows.values_mut() {
            row.has_line &= again;
            // What stays is as it was a moment ago; the disk is asked once
            // more when the person has it done.
            row.ask |= again;
        }
    }

    /// Where `file` was found.
    fn found(&self, file: &File) -> Found {
        let at = match file.why {
            Why::Near => FoundIn::Near,
            Why::Inside => FoundIn::Inside,
            _ if self.here.is_empty() => FoundIn::Names,
            _ if file.is_here(&self.here) => FoundIn::Here,
            _ => FoundIn::Below,
        };
        Found { at, rank: file.rank(&self.question, &self.here), line: None }
    }

    /// Notes that `file` was found, and gives its name if the window is to
    /// hear of it.
    fn meet(&mut self, file: &File) -> Option<Name> {
        let mut found = self.found(file);
        if let Some(row) = self.rows.get_mut(file.path.as_str()) {
            row.round = self.round;
            // The line of the last question stays until that of this one is
            // there.
            let before = row.item.found.as_deref();
            found.line = before.and_then(|before| before.line.clone());
            if before == Some(&found) {
                return None;
            }
            row.item = Arc::new(Item { found: Some(Arc::new(found)), ..Item::clone(&row.item) });
            return Some(Arc::clone(&row.item.key));
        }
        let (_, name) = file_work::split(&file.path)?;
        let what = if file.class == Class::Folder { What::Folder } else { What::File };
        let key = Name::from(file.path.as_str());
        let item = self.eye.item(Arc::clone(&key), name.into(), what, false);
        // What is hidden is among them only if it was asked for.
        let item = Item { hidden: false, found: Some(Arc::new(found)), ..item };
        let row = Row { item: Arc::new(item), round: self.round, ask: true, has_line: false };
        self.rows.insert(Arc::clone(&key), row);
        Some(key)
    }

    /// Shows the files that were found by a question that was asked in the
    /// turn `turn`. The `first` of them show with what the disk says of
    /// them, if it is quick. The rows that were not found again leave if
    /// `leaves`.
    pub(super) fn show(
        &mut self,
        turn: u64,
        files: &[File],
        first: bool,
        leaves: bool,
    ) -> Result<(), Over> {
        let mut names: Vec<Name> = files.iter().filter_map(|file| self.meet(file)).collect();
        if first {
            self.ask_first(&mut names);
        }
        let here = |name: &Name| Some(Change::Here(Arc::clone(&self.rows.get(name)?.item)));
        let mut changes: Vec<Change> = names.iter().filter_map(here).collect();
        if leaves {
            let round = self.round;
            let gone = self.rows.extract_if(|_, row| row.round != round);
            changes.extend(gone.map(|(name, _)| Change::Gone(name)));
        }
        if !names.is_empty() {
            self.ask_near();
            self.count_seen();
            self.ask_rest();
        }
        self.tell(turn, changes)?;
        if std::mem::take(&mut self.others) {
            self.errand.tell(Told::Only(self.rows.keys().cloned().collect()))?;
        }
        Ok(())
    }

    /// Asks the disk for those of `names` that stand first, and takes those
    /// out that are not there.
    fn ask_first(&mut self, names: &mut Vec<Name>) {
        let place = |name: &Name| {
            let found = self.rows.get(name).and_then(|row| row.item.found.as_deref());
            found.map(|found| (found.at, found.rank))
        };
        names.sort_by_cached_key(place);
        let until = Instant::now() + FIRST;
        for name in names.iter().take(SCREENFUL) {
            if !self.eye.is_on_far(name) {
                self.ask_one(name, false);
            }
            if Instant::now() >= until {
                break;
            }
        }
        names.retain(|name| self.rows.contains_key(name));
    }

    fn tell(&self, turn: u64, changes: Vec<Change>) -> Result<(), Over> {
        self.errand.check()?;
        if changes.is_empty() { Ok(()) } else { self.errand.tell(Told::Rows { turn, changes }) }
    }

    /// Asks the disk for the rows that are wanted, those on the screen
    /// first, for no longer than [`PIECE`]. Says whether there are more.
    pub(super) fn look(&mut self) -> Result<bool, Over> {
        if self.near.is_empty() && self.rest.is_empty() {
            self.at = None;
            return Ok(false);
        }
        self.errand.busy()?;
        let (turn, until) = (self.line.turn(), Instant::now() + PIECE);
        let mut changes = Vec::new();
        while Instant::now() < until {
            let near = self.near.pop();
            let is_near = near.is_some();
            let Some(name) = near.or_else(|| self.rest.pop()) else { break };
            if is_near || !self.eye.is_on_far(&name) {
                changes.extend(self.ask_one(&name, is_near));
            }
        }
        self.tell(turn, changes)?;
        if self.of > 0 {
            self.errand.tell(Told::Facts(self.of - self.rest.len(), self.of))?;
            if self.rest.is_empty() {
                self.of = 0;
            }
        }
        Ok(true)
    }

    /// Asks the disk for the row `name` if it was not asked or may say
    /// something else by now, and for one that is `near`, on the screen, for
    /// when it was made and what the person may do with it.
    fn ask_one(&mut self, name: &Name, near: bool) -> Option<Change> {
        let row = self.rows.get(name)?;
        let was_near = near || row.item.access().is_some();
        if !row.ask && (!near || row.item.access().is_some()) {
            return None;
        }
        let (folder, short) = file_work::split(name)?;
        let found = self.open(folder).and_then(|()| match &self.at {
            Some(at) => self.eye.facts(at, short),
            None => Ok(None),
        });
        let row = self.rows.get_mut(name)?;
        row.ask = false;
        let (what, mut facts) = match found {
            Ok(Some(found)) => found,
            Ok(None) => {
                self.rows.remove(name);
                self.counter.leave_out(name);
                return Some(Change::Gone(Arc::clone(name)));
            }
            // The row stays without them.
            Err(_) => return None,
        };
        let at = self.at.as_ref()?;
        if was_near || self.made {
            facts.made = looking::made(at, short);
        }
        if was_near {
            facts.access = Some(looking::access(at, short, what, &facts));
        }
        if row.item.what == what && row.item.facts.as_deref() == Some(&facts) {
            return None;
        }
        row.item = Arc::new(Item { what, ..Item::clone(&row.item) }.with_facts(facts));
        Some(Change::Here(Arc::clone(&row.item)))
    }

    /// Opens the folder `path`, unless it is open. There is none if it is
    /// gone.
    fn open(&mut self, path: &str) -> io::Result<()> {
        if self.at.as_ref().is_some_and(|at| at.path == path) {
            return Ok(());
        }
        self.at = None;
        match Dir::open(path) {
            Ok(dir) => self.at = Some(At { dir, path: path.to_owned() }),
            Err(why) if why.kind() == io::ErrorKind::NotFound => {}
            Err(why) => return Err(why),
        }
        Ok(())
    }

    /// The rows on the screen that were found by what is inside them, and
    /// have no line yet.
    pub(super) fn without_lines(&self) -> Vec<Name> {
        let wants = |name: &&Name| {
            self.rows.get(*name).is_some_and(|row| {
                let at = row.item.found.as_ref().map(|found| found.at);
                !row.has_line && at == Some(FoundIn::Inside)
            })
        };
        self.seen.iter().filter(wants).take(LINES_MOST).cloned().collect()
    }

    /// Takes in the lines of rows.
    pub(super) fn fill_in(
        &mut self,
        lines: impl IntoIterator<Item = (Name, Option<Shown>)>,
    ) -> Result<(), Over> {
        let turn = self.line.turn();
        let mut changes = Vec::new();
        for (name, line) in lines {
            let Some(row) = self.rows.get_mut(&name) else { continue };
            row.has_line = true;
            let Some(found) = row.item.found.as_deref().filter(|found| found.line != line) else {
                continue;
            };
            let found = Found { line, ..found.clone() };
            row.item = Arc::new(Item { found: Some(Arc::new(found)), ..Item::clone(&row.item) });
            changes.push(Change::Here(Arc::clone(&row.item)));
        }
        self.tell(turn, changes)
    }

    /// Reads the lines of `names` that have the words of `question`, as
    /// many as can be read in a moment.
    pub(super) fn read_lines(&mut self, question: &Question, names: Vec<Name>) -> Result<(), Over> {
        let (words, until) = (Words::new(question), Instant::now() + PIECE);
        let mut lines = Vec::new();
        for name in names {
            let text = PlainText.text(name.as_ref().as_ref(), &name);
            let line = text.and_then(|text| words.line(&text));
            lines.push((name, line));
            if Instant::now() >= until {
                break;
            }
        }
        self.fill_in(lines)
    }
}
