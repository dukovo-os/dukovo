// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keeping the index: the one thread that changes it.
//!
//! It does one thing at a time, and always the most urgent there is:
//!
//! 1. Names that a watched folder told of, once it was quiet for a moment.
//! 2. Folders that are new, and at the start all folders whose time says
//!    that they changed while nobody watched.
//! 3. A look at every file of every folder, once after each start: a file
//!    that was written to changes no folder's time.
//! 4. What is inside files, the one changed last first.
//!
//! The last two take their time: after each folder and each file the thread
//! rests nine times as long as that took. With nothing left to do it waits
//! for the kernel, and wakes nobody.
//!
//! What was changed is written down together, every few seconds, and then
//! told to those who ask ([`Shared::changed`]). When the database fails,
//! what was not written down is dropped with all that was noted beside it,
//! and the index is opened again as at the start; a damaged one is thrown
//! away.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use finding::ask::{Does, Status, Waits};
use finding::text::{TEXT_MOST, open};
use sysapi::poll::{PollFd, poll_until};
use sysapi::process::{Policy, set_policy};

use crate::bell::Told;
use crate::inside::{Read, words};
use crate::power::Power;
use crate::report::report;
use crate::rules::{Enters, Rules};
use crate::shared::Shared;
use crate::store::{Error, Id, Result, Store, Thing, is_damage, is_full, throw_away};
use crate::take::Taking;
use crate::watches::{Watches, Watching};

/// How large the database is at the most, in bytes. After that no more
/// files are read.
const LARGEST: u64 = 400_000_000;

/// How many bytes of words are written down together at the most.
const WORDS_TOGETHER: usize = 4 << 20;

/// How long changes that nobody waits for are kept to be written down
/// together.
const TOGETHER: Duration = Duration::from_secs(5);

/// The note that all names were taken once.
const WHOLE: &str = "whole";
/// The note of when the index before this one was found damaged.
const BROKEN: &str = "broken";

/// How long things wait.
#[derive(Clone, Copy, Debug)]
pub struct Times {
    /// How long a folder is quiet before its names are taken.
    pub quiet: Duration,
    /// How long they wait at the most, where it never is.
    pub quiet_most: Duration,
    /// How long after its last change a file is read.
    pub unchanged: Duration,
    /// How long after a question no file is read, so that all of the drive
    /// is there for the next one.
    pub after_question: Duration,
    /// How often folders are looked at that are not watched.
    pub unwatched: Duration,
    /// How many times as long as it worked the thread rests.
    pub rests: u32,
    /// How long until the index is tried again after it failed, or a file
    /// that could not be read now.
    pub again: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            quiet: Duration::from_millis(400),
            quiet_most: Duration::from_secs(2),
            unchanged: Duration::from_secs(5),
            after_question: Duration::from_secs(1),
            unwatched: Duration::from_mins(15),
            rests: 9,
            again: Duration::from_mins(5),
        }
    }
}

/// What the keeper is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
    /// These are the rules now.
    Rules(Rules),
    /// To take this folder into the index again, or with none all.
    Again(Option<String>),
    /// Reading the index found it damaged.
    Damaged,
    /// The service ends.
    End,
}

/// The one who keeps the index.
pub struct Keeper {
    shared: Arc<Shared>,
    told: Told<Word>,
    power: Power,
    times: Times,
    index: Option<Index>,
    /// How many databases there were.
    databases: u64,
    /// When one is opened again, after it failed.
    opens_at: Option<Instant>,
}

/// When there is something to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Now,
    At(Instant),
    /// When something is heard, or the power changes.
    WithPower,
    /// When something is heard.
    WhenTold,
}

/// The index, with what is noted beside it while it is open.
struct Index {
    store: Store,
    watches: Watches,
    taking: Taking,
    /// The names that folders told of, with the times of the first and the
    /// last.
    heard: BTreeMap<Id, BTreeSet<String>>,
    heard_at: Option<(Instant, Instant)>,
    /// The folders to look at now.
    folders: VecDeque<Look>,
    /// Those whose files are looked at one by one, in their time.
    slowly: VecDeque<Slowly>,
    /// Whether all are, once those to look at now are done.
    then_all: bool,
    /// The folders that there was no watch for, and when they are looked at.
    unwatched: BTreeSet<Id>,
    unwatched_at: Option<Instant>,
    /// Until when the thread rests from what is not urgent.
    rests_until: Instant,
    /// Since when changes are not written down.
    open_since: Option<Instant>,
    /// How many bytes of words are among them.
    words: usize,
    /// Whether all names were taken once.
    is_whole: bool,
    broken: Option<i64>,
    /// Why no file is read, by what happened with the last.
    waits: Option<Waits>,
}

/// A folder to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// At all that is in it.
    New(Id),
    /// Only if its time says that it changed, and then at those in it.
    Known(Id),
}

/// A folder whose files are looked at one by one.
#[derive(Clone, Copy, Debug)]
struct Slowly {
    folder: Id,
    /// Whether the folders in it are, too.
    below: bool,
}

/// The time now, in nanoseconds from 1970.
fn clock() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

impl Keeper {
    /// Keeps the index of `shared`, and hears of what is `told`.
    #[must_use]
    pub fn new(shared: Arc<Shared>, told: Told<Word>, power: Power, times: Times) -> Keeper {
        Keeper { shared, told, power, times, index: None, databases: 0, opens_at: None }
    }

    /// Keeps it until the service ends.
    pub fn run(mut self) {
        // The kernel gives this thread what nobody else wants.
        if let Err(why) = set_policy(Policy::Idle) {
            report(&format!("the index is kept at the usual priority: {why}"));
        }
        while self.hear() {
            let next = self.go_on();
            self.wait(next);
        }
        if let Some(mut index) = self.index.take() {
            let _ = index.write_down(&self.shared);
        }
    }

    /// Takes what was told. Returns whether to go on.
    fn hear(&mut self) -> bool {
        loop {
            match self.told.hear() {
                Ok(Some(Word::End)) | Err(_) => return false,
                Ok(Some(word)) => {
                    let done = self.do_as_told(word);
                    self.check(done);
                }
                Ok(None) => return true,
            }
        }
    }

    fn do_as_told(&mut self, word: Word) -> Result<()> {
        match (word, &mut self.index) {
            (Word::Rules(rules), index) => {
                let is_on = rules.on;
                self.shared.set_rules(rules);
                match index {
                    Some(index) if is_on => return index.follow(&self.shared.rules()),
                    Some(_) => self.throw_away(),
                    None => self.opens_at = None,
                }
            }
            (Word::Again(Some(folder)), Some(index)) => {
                if let Some(folder) = index.store.at(&folder)? {
                    index.begin()?;
                    index.taking.empty(&index.store, folder.id)?;
                    index.folders.push_front(Look::New(folder.id));
                }
            }
            (Word::Again(None), Some(_)) => self.throw_away(),
            (Word::Damaged, Some(_)) => self.is_damaged(),
            (Word::Again(_) | Word::Damaged, None) | (Word::End, _) => {}
        }
        Ok(())
    }

    /// Does the next thing there is to do, and says when to do another.
    fn go_on(&mut self) -> Next {
        if !self.shared.rules().on {
            self.shared.set_status(&Status::default());
            return Next::WhenTold;
        }
        if self.index.is_none() {
            if let Some(at) = self.opens_at.filter(|at| *at > Instant::now()) {
                return Next::At(at);
            }
            let opened = self.open();
            self.check(opened);
            return Next::Now;
        }
        let Keeper { shared, power, times, index: Some(index), .. } = self else {
            return Next::Now;
        };
        match index.go_on(shared, power, times) {
            Ok(next) => next,
            Err(why) => {
                self.failed(&why);
                Next::Now
            }
        }
    }

    fn check(&mut self, done: Result<()>) {
        if let Err(why) = done {
            self.failed(&why);
        }
    }

    /// Opens the index, or makes one.
    fn open(&mut self) -> Result<()> {
        let file = &self.shared.file;
        let Some(store) = Store::open(file)? else {
            self.throw_away();
            return Ok(());
        };
        let mut index = Index::new(store)?;
        index.follow(&self.shared.rules())?;
        self.index = Some(index);
        self.databases += 1;
        self.shared.set_database(self.databases);
        Ok(())
    }

    /// Takes the index away. A new one is made at once, if there is to be
    /// one.
    fn throw_away(&mut self) {
        self.index = None;
        self.shared.set_database(0);
        self.opens_at = None;
        if let Err(why) = throw_away(&self.shared.file) {
            report(&format!("{}: {why}", self.shared.file.display()));
            self.opens_at = Some(Instant::now() + self.times.again);
        }
    }

    fn is_damaged(&mut self) {
        report("the index is damaged and is built again");
        self.throw_away();
        let noted = Store::open(&self.shared.file).and_then(|store| {
            let second = clock() / 1_000_000_000;
            store.map_or(Ok(()), |store| store.set_about(BROKEN, Some(second)))
        });
        if let Err(why) = noted {
            report(&format!("the new index: {why}"));
        }
    }

    fn failed(&mut self, why: &Error) {
        if is_damage(why) {
            return self.is_damaged();
        }
        report(&format!("the index: {why}"));
        if let Some(index) = self.index.take() {
            index.store.undo();
        }
        self.shared.set_database(0);
        self.opens_at = Some(Instant::now() + self.times.again);
        let does = Does::Waits(if is_full(why) { Waits::Full } else { Waits::Drive });
        self.shared.set_status(&Status { does, ..self.shared.status() });
    }

    /// Waits until there is something to do, or something was heard.
    fn wait(&mut self, next: Next) {
        let until = match next {
            Next::Now => return,
            Next::At(at) => Some(at),
            Next::WithPower | Next::WhenTold => None,
        };
        let mut waited_on = vec![self.told.waited_on()];
        waited_on.extend(self.index.iter().flat_map(|index| index.watches.waited_on()));
        if next == Next::WithPower {
            waited_on.extend(self.power.waited_on());
        }
        let mut waited_on: Vec<PollFd<'_>> =
            waited_on.into_iter().map(|fd| PollFd::new(fd, libc::POLLIN)).collect();
        // One that fails is no reason to stop: what is due is done then.
        let _ = poll_until(&mut waited_on, until);
    }
}

impl Index {
    fn new(store: Store) -> Result<Index> {
        Ok(Index {
            is_whole: store.about(WHOLE)?.is_some(),
            broken: store.about(BROKEN)?,
            store,
            watches: Watches::default(),
            taking: Taking::default(),
            heard: BTreeMap::new(),
            heard_at: None,
            folders: VecDeque::new(),
            slowly: VecDeque::new(),
            then_all: false,
            unwatched: BTreeSet::new(),
            unwatched_at: None,
            rests_until: Instant::now(),
            open_since: None,
            words: 0,
            waits: None,
        })
    }

    fn begin(&mut self) -> Result<()> {
        if self.open_since.is_none() {
            self.store.begin()?;
            self.open_since = Some(Instant::now());
        }
        Ok(())
    }

    /// Goes by `rules`, new ones or those of the start: every folder is
    /// looked at by its time now, and every file later.
    fn follow(&mut self, rules: &Rules) -> Result<()> {
        self.begin()?;
        let tops = self.taking.tops(&self.store, rules)?;
        for left_out in &rules.without {
            if let Some(folder) = self.store.at(left_out)? {
                self.taking.empty(&self.store, folder.id)?;
            }
        }
        // Those that were just added are new, and among what is taken.
        self.folders.extend(tops.into_iter().map(Look::Known));
        self.then_all = true;
        let counts = self.store.counts();
        if !rules.inside && counts.read > 0 {
            self.store.forget_all_words()?;
            self.words += 1;
        }
        Ok(())
    }

    /// Does the next thing there is to do.
    fn go_on(&mut self, shared: &Shared, power: &mut Power, times: &Times) -> Result<Next> {
        let rules = shared.rules();
        self.listen()?;
        let now = Instant::now();
        let heard_due =
            self.heard_at.map(|(first, last)| (first + times.quiet_most).min(last + times.quiet));
        if heard_due.is_some_and(|due| due <= now) {
            self.heard_at = None;
            self.begin()?;
            for (folder, names) in std::mem::take(&mut self.heard) {
                self.taking.folder(&self.store, &rules, folder, Some(&names))?;
            }
            self.note_new();
            if self.folders.is_empty() {
                self.taking.settle(&self.store)?;
                self.write_down(shared)?;
            }
            return Ok(Next::Now);
        }
        if let Some(look) = self.folders.pop_front() {
            self.begin()?;
            self.look(&rules, look, times)?;
            if self.folders.is_empty() {
                self.all_were_looked_at()?;
                self.write_down(shared)?;
            } else if self.is_open_for(Duration::from_secs(1)) {
                self.write_down(shared)?;
            }
            return Ok(Next::Now);
        }
        if self.unwatched_at.is_some_and(|at| at <= now) {
            self.unwatched_at = Some(now + times.unwatched);
            // Not on a battery: there are thousands of them each time.
            if power.waits(false).is_none() {
                let unwatched = self.unwatched.iter();
                self.slowly.extend(unwatched.map(|&folder| Slowly { folder, below: false }));
            }
        }
        let next = if self.rests_until > now {
            Next::At(self.rests_until)
        } else if let Some(folder) = self.slowly.pop_front() {
            self.look_slowly(&rules, folder)?;
            self.rests_until = now + now.elapsed() * times.rests;
            Next::At(self.rests_until)
        } else {
            self.read(shared, &rules, power, times)?
        };
        // Written down before a long rest, and every few seconds.
        let is_short = matches!(next, Next::At(at) if at < now + TOGETHER);
        if !is_short || self.is_open_for(TOGETHER) || self.words > WORDS_TOGETHER {
            self.write_down(shared)?;
        }
        if !is_short {
            self.store.rest()?;
        }
        self.say(shared);
        let wakes = [heard_due, self.unwatched_at].into_iter().flatten().min();
        Ok(match (next, wakes) {
            (Next::At(at), Some(wakes)) => Next::At(at.min(wakes)),
            (Next::WithPower | Next::WhenTold, Some(wakes)) => Next::At(wakes),
            (next, _) => next,
        })
    }

    /// Notes what the folders tell of.
    fn listen(&mut self) -> Result<()> {
        let heard = self.watches.heard();
        if heard.lost {
            // Any folder may have changed, and any file.
            let tops = self.store.folders_in(0)?;
            self.folders.extend(tops.into_iter().map(Look::Known));
            self.then_all = true;
        }
        if !heard.names.is_empty() {
            let now = Instant::now();
            self.heard_at = Some((self.heard_at.map_or(now, |(first, _)| first), now));
            for (folder, names) in heard.names {
                self.heard.entry(folder).or_default().extend(names);
            }
        }
        Ok(())
    }

    /// Notes the folders that were found, to be looked at.
    fn note_new(&mut self) {
        self.folders.extend(self.taking.folders.drain(..).map(Look::New));
    }

    fn look(&mut self, rules: &Rules, look: Look, times: &Times) -> Result<()> {
        let (Look::New(id) | Look::Known(id)) = look;
        let Some(folder) = self.store.thing(id)? else { return Ok(()) };
        let Some(path) = self.store.path(&folder)? else { return Ok(()) };
        if rules.enters(&path) != Enters::Not {
            // Watched before it is looked at: what changes meanwhile is
            // told.
            self.watch(id, &path, times);
        }
        if let Look::Known(_) = look {
            let within = self.store.folders_in(id)?;
            self.folders.extend(within.into_iter().map(Look::Known));
        }
        if look == Look::New(id) || !is_as_it_was(&folder, &path) {
            self.taking.folder(&self.store, rules, id, None)?;
            self.note_new();
        }
        Ok(())
    }

    fn watch(&mut self, id: Id, path: &str, times: &Times) {
        match self.watches.add(id, Path::new(path)) {
            Watching::Yes => {
                self.unwatched.remove(&id);
            }
            Watching::NoRoom => {
                self.unwatched.insert(id);
                self.unwatched_at.get_or_insert_with(|| Instant::now() + times.unwatched);
            }
            Watching::Not => {}
        }
    }

    /// Notes that no folder is left to be looked at now.
    fn all_were_looked_at(&mut self) -> Result<()> {
        self.taking.settle(&self.store)?;
        if !self.is_whole {
            self.is_whole = true;
            self.store.set_about(WHOLE, Some(1))?;
        }
        if std::mem::take(&mut self.then_all) {
            let tops = self.store.folders_in(0)?.into_iter();
            self.slowly = tops.map(|folder| Slowly { folder, below: true }).collect();
        }
        Ok(())
    }

    /// Looks at each file in a folder.
    fn look_slowly(&mut self, rules: &Rules, Slowly { folder, below }: Slowly) -> Result<()> {
        self.begin()?;
        if below {
            let within = self.store.folders_in(folder)?.into_iter();
            self.slowly.extend(within.map(|folder| Slowly { folder, below }));
        }
        self.taking.folder(&self.store, rules, folder, None)?;
        self.note_new();
        if self.slowly.is_empty() && self.folders.is_empty() {
            self.taking.settle(&self.store)?;
        }
        Ok(())
    }

    /// Reads the next file that waits for it, and says when to go on.
    fn read(
        &mut self,
        shared: &Shared,
        rules: &Rules,
        power: &mut Power,
        times: &Times,
    ) -> Result<Next> {
        self.waits = None;
        if self.store.counts().waiting == 0 || !rules.inside {
            return Ok(Next::WhenTold);
        }
        let now = Instant::now();
        let reads_at = shared.asked().map(|asked| asked + times.after_question);
        if let Some(reads_at) = reads_at.filter(|at| *at > now) {
            return Ok(Next::At(reads_at));
        }
        self.waits = power.waits(rules.on_battery);
        if self.waits.is_some() {
            return Ok(Next::WithPower);
        }
        if self.store.used()? > LARGEST {
            self.waits = Some(Waits::Large);
            return Ok(Next::WhenTold);
        }
        let quiet = i64::try_from(times.unchanged.as_nanos()).unwrap_or(i64::MAX);
        let Some(thing) = self.store.next_to_read(clock(), quiet)? else {
            return Ok(Next::At(now + times.unchanged));
        };
        self.begin()?;
        let is_read = self.read_one(shared, rules, &thing)?;
        self.rests_until =
            if is_read { now + now.elapsed() * times.rests } else { now + times.again };
        Ok(Next::At(self.rests_until))
    }

    /// Reads `thing`. Returns whether it, or any other, can be read now.
    fn read_one(&mut self, shared: &Shared, rules: &Rules, thing: &Thing) -> Result<bool> {
        let path = self.store.path(thing)?.unwrap_or_default();
        let read = match open(Path::new(&path)) {
            Ok(file) => shared.reads.read(&file, &thing.name, TEXT_MOST),
            Err(_) => Read::Nothing,
        };
        // What changed while it was read is taken as it is now, and read
        // again.
        let names = BTreeSet::from([thing.name.clone()]);
        self.taking.folder(&self.store, rules, thing.folder, Some(&names))?;
        self.note_new();
        if self.store.thing(thing.id)?.as_ref() != Some(thing) {
            return Ok(true);
        }
        match read {
            Read::Text(text) => {
                let words = words(&text);
                self.store.read(thing, Some(&words))?;
                self.words += words.len();
            }
            Read::Nothing => self.store.read(thing, None)?,
            Read::Later => return Ok(false),
        }
        Ok(true)
    }

    fn is_open_for(&self, time: Duration) -> bool {
        self.open_since.is_some_and(|since| since.elapsed() >= time)
    }

    /// Writes down all that was changed, and tells of it.
    fn write_down(&mut self, shared: &Shared) -> Result<()> {
        if self.open_since.is_none() {
            return Ok(());
        }
        let is_done = self.folders.is_empty() && self.store.counts().waiting == 0;
        if self.broken.is_some() && is_done {
            self.broken = None;
            self.store.set_about(BROKEN, None)?;
        }
        self.store.commit()?;
        self.open_since = None;
        let has_new_words = std::mem::take(&mut self.words) > 0;
        shared.changed(std::mem::take(&mut self.taking.changes), has_new_words);
        self.say(shared);
        Ok(())
    }

    /// Says how the index is.
    fn say(&self, shared: &Shared) {
        let (counts, rules) = (self.store.counts(), shared.rules());
        let unread = if rules.inside { counts.waiting } else { 0 };
        let does = match self.waits {
            _ if !self.is_whole => Does::Names,
            Some(waits) => Does::Waits(waits),
            None if unread > 0 => Does::Inside,
            None => Does::Keeps,
        };
        shared.set_status(&Status {
            does,
            names: counts.names,
            read: counts.read,
            unread,
            bytes: self.store.bytes().unwrap_or_default(),
            folders: rules.tops(),
            left_out: rules.without.clone(),
            unwatched: self.unwatched.len() as u64,
            broken: self.broken,
        });
    }
}

/// Whether the folder at `path` has the time that it had when all in it was
/// looked at.
fn is_as_it_was(folder: &Thing, path: &str) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|about| crate::take::changed(&about) == folder.listed)
}

#[cfg(test)]
mod tests;
