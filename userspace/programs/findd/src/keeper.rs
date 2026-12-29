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
//! The last two take turns, and their time: after each folder and each file
//! the thread rests nine times as long as that took. With nothing left to do
//! it waits for the kernel, and wakes nobody.
//!
//! What was changed is written down together, every few seconds, and then
//! told to those who ask ([`Shared::changed`]). When the database fails,
//! what was not written down is dropped with all that was noted beside it,
//! and the index is opened again as at the start; a damaged one is thrown
//! away.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use finding::ask::{Does, Status, Waits};
use finding::class::Class;
use finding::text::{TEXT_MOST, open};
use sysapi::memory;
use sysapi::poll::{PollFd, poll_until};
use sysapi::process::{Policy, set_policy};

use crate::bell::Told;
use crate::inside::{Read, words};
use crate::power::Power;
use crate::report::report;
use crate::rules::{Enters, Rules};
use crate::shared::Shared;
use crate::store::{Error, Id, Result, Store, Thing, is_busy, is_damage, is_full, throw_away};
use crate::take::{Change, Taking, is_behind_link};
use crate::watches::{Watches, Watching};

/// How large the database is at the most, in bytes. After that no more
/// files are read.
const LARGEST: u64 = 400_000_000;

/// How many bytes of words are written down together at the most.
const WORDS_TOGETHER: usize = 4 << 20;

/// How long changes that nobody waits for are kept to be written down
/// together.
const TOGETHER: Duration = Duration::from_secs(5);

/// How long the thread works at the least for the memory that took to be given
/// back as it rests. That takes about a millisecond, and as long again for the
/// next work, so it is nothing for each file that changes.
const MUCH_WORK: Duration = Duration::from_millis(100);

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
    /// How long after the last question the names stay in memory.
    pub names_stay: Duration,
    /// How long after a look at the folders that are not watched the next
    /// one begins.
    pub unwatched: Duration,
    /// The least time from one look at all folders to the next, where changes
    /// were not told since there were too many.
    pub lost: Duration,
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
            names_stay: Duration::from_mins(1),
            unwatched: Duration::from_mins(15),
            lost: Duration::from_mins(1),
            rests: 9,
            again: Duration::from_mins(5),
        }
    }
}

/// Whom to tell that something was done, or with no that it cannot be.
pub type Done = Box<dyn FnOnce(bool) + Send>;

/// What the keeper is told.
pub enum Word {
    /// These are the rules now.
    Rules(Rules),
    /// To take this folder into the index again, or with none all.
    Again(Option<String>, Done),
    /// Reading the index found it damaged: the database of this number.
    Damaged(u64),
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
    /// When one was found damaged last.
    damaged_at: Option<Instant>,
    /// Over how many bytes of database no file is read: [`LARGEST`], but in
    /// a test.
    largest: u64,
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
    /// [`Keeper::largest`].
    largest: u64,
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
    /// Whether all are, once those before them are done.
    then_all: bool,
    /// Whether it is a file's turn to be read, and not a folder's.
    reads_next: bool,
    /// A file that could not be read now, and when it is tried again.
    late: Option<(Id, Instant)>,
    /// Whether changes were not told, and when all folders may be looked at
    /// for that.
    lost: bool,
    looks_at: Instant,
    /// The folders that there was no watch for, and when they are looked at
    /// next. There is no time for that while they are.
    unwatched: BTreeSet<Id>,
    unwatched_at: Option<Instant>,
    /// Until when the thread rests from what is not urgent.
    rests_until: Instant,
    /// How long it worked since the last rest that was not short.
    worked: Duration,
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
        Keeper {
            shared,
            told,
            power,
            times,
            index: None,
            databases: 0,
            opens_at: None,
            damaged_at: None,
            largest: LARGEST,
        }
    }

    /// Keeps it until the service ends.
    pub fn run(mut self) {
        // findd is started by a question, which waits until the index is open.
        let mut next = self.hear().then(|| self.go_on());
        self.shared.looked_for();
        // From here on the kernel gives this thread what nobody else wants.
        if let Err(why) = set_policy(Policy::Idle) {
            report(&format!("the index is kept at the usual priority: {why}"));
        }
        while let Some(due) = next {
            self.wait(due);
            next = self.hear().then(|| self.go_on());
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
                    // With no index wanted its file goes, open or not.
                    _ => self.opens_at = None,
                }
            }
            (Word::Again(Some(folder), done), Some(index)) => {
                let is_taken = index.take_again(&self.shared.rules(), &folder);
                done(matches!(is_taken, Ok(true)));
                is_taken?;
            }
            (Word::Again(Some(_), done), None) => done(false),
            // Also while it is closed since it failed: what it knows is still
            // on the drive.
            (Word::Again(None, done), _) => done(self.throw_away()),
            // Others may have found the same, and it is another one by now.
            (Word::Damaged(number), Some(_)) if number == self.databases => self.is_damaged(),
            (Word::Damaged(_) | Word::End, _) => {}
        }
        Ok(())
    }

    /// Does the next thing there is to do, and says when to do another.
    fn go_on(&mut self) -> Next {
        let is_on = self.shared.rules().on;
        if !is_on {
            self.shared.set_status(&Status::default());
        }
        if !is_on || self.index.is_none() {
            if let Some(at) = self.opens_at.filter(|at| *at > Instant::now()) {
                return Next::At(at);
            }
            if !is_on {
                // Also one that this findd did not open: the wish may be older.
                let is_gone = self.throw_away();
                return if is_gone { Next::WhenTold } else { Next::Now };
            }
            let opened = self.open();
            self.check(opened);
            return Next::Now;
        }
        let Keeper { shared, power, times, index: Some(index), .. } = self else {
            return Next::Now;
        };
        let began = Instant::now();
        let next = index.go_on(shared, power, times);
        index.worked += began.elapsed();
        match next {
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
        let mut index = Index::new(store, self.largest)?;
        index.follow(&self.shared.rules())?;
        self.index = Some(index);
        self.databases += 1;
        self.shared.set_database(self.databases);
        Ok(())
    }

    /// Takes the index away, and says whether it is gone. A new one is made at
    /// once, if there is to be one.
    fn throw_away(&mut self) -> bool {
        self.index = None;
        self.shared.set_database(0);
        self.opens_at = None;
        let gone = throw_away(&self.shared.file);
        if let Err(why) = &gone {
            report(&format!("{}: {why}", self.shared.file.display()));
            self.opens_at = Some(Instant::now() + self.times.again);
        }
        gone.is_ok()
    }

    fn is_damaged(&mut self) {
        report("the index is damaged and is built again");
        if !self.throw_away() {
            return;
        }
        // A drive that fails would have it built over and over.
        let now = Instant::now();
        if self.damaged_at.is_some_and(|at| now - at < self.times.again) {
            self.opens_at = Some(now + self.times.again);
            let does = Does::Waits(Waits::Drive);
            self.shared.set_status(&Status { does, ..self.shared.status() });
        }
        self.damaged_at = Some(now);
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
    fn new(store: Store, largest: u64) -> Result<Index> {
        Ok(Index {
            largest,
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
            reads_next: false,
            late: None,
            lost: false,
            looks_at: Instant::now(),
            unwatched: BTreeSet::new(),
            unwatched_at: None,
            rests_until: Instant::now(),
            worked: Duration::ZERO,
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

    /// Has all in `folder` be taken anew. Returns whether it is a folder of
    /// the index.
    fn take_again(&mut self, rules: &Rules, folder: &str) -> Result<bool> {
        if !rules.on || rules.enters(folder) == Enters::Not {
            return Ok(false);
        }
        let folder = self.store.at(folder)?.filter(|folder| folder.seen.class == Class::Folder);
        let Some(folder) = folder else { return Ok(false) };
        self.begin()?;
        self.taking.empty(&self.store, folder.id)?;
        self.folders.push_front(Look::New(folder.id));
        Ok(true)
    }

    /// Does the next thing there is to do.
    fn go_on(&mut self, shared: &Shared, power: &mut Power, times: &Times) -> Result<Next> {
        let rules = shared.rules();
        self.listen();
        let now = Instant::now();
        if self.lost && self.folders.is_empty() && self.looks_at <= now {
            // Any folder may have changed, and any file.
            self.lost = false;
            self.looks_at = now + times.lost;
            let tops = self.store.folders_in(0)?;
            self.folders.extend(tops.into_iter().map(Look::Known));
            self.then_all = true;
        }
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
            self.look(&rules, look)?;
            if self.folders.is_empty() {
                self.all_were_looked_at()?;
                self.write_down(shared)?;
            } else if self.is_open_for(Duration::from_secs(1)) {
                self.write_down(shared)?;
            }
            return Ok(Next::Now);
        }
        self.plan_slow_looks(power, times)?;
        let next = if self.rests_until > now {
            Next::At(self.rests_until)
        } else {
            self.take_a_turn(shared, &rules, power, times)?
        };
        // Written down before a long rest, and every few seconds.
        let is_short = matches!(next, Next::At(at) if at < now + TOGETHER);
        if !is_short || self.is_open_for(TOGETHER) || self.words > WORDS_TOGETHER {
            self.write_down(shared)?;
        }
        if !is_short {
            self.store.rest()?;
            if std::mem::take(&mut self.worked) > MUCH_WORK {
                memory::give_back_freed();
            }
        }
        self.say(shared);
        let looks_at = self.lost.then_some(self.looks_at);
        // What could not be written down is tried again.
        let writes_at = self.open_since.map(|_| now + TOGETHER);
        let wakes = [heard_due, self.unwatched_at, looks_at, writes_at].into_iter().flatten().min();
        Ok(match (next, wakes) {
            (Next::At(at), Some(wakes)) => Next::At(at.min(wakes)),
            (Next::WithPower | Next::WhenTold, Some(wakes)) => Next::At(wakes),
            (next, _) => next,
        })
    }

    /// Notes what the folders tell of.
    fn listen(&mut self) {
        let heard = self.watches.heard();
        self.lost |= heard.lost;
        if !heard.names.is_empty() {
            let now = Instant::now();
            self.heard_at = Some((self.heard_at.map_or(now, |(first, _)| first), now));
            for (folder, names) in heard.names {
                self.heard.entry(folder).or_default().extend(names);
            }
        }
    }

    /// Notes the folders whose files are to be looked at one by one, where it
    /// is time for that. A look that is not over yet goes on first, however
    /// often another is called for.
    fn plan_slow_looks(&mut self, power: &mut Power, times: &Times) -> Result<()> {
        let now = Instant::now();
        if self.unwatched_at.take_if(|at| *at <= now).is_some() && power.waits(false).is_none() {
            // Not on a battery: there are thousands of them each time.
            for &folder in self.unwatched.iter().rev() {
                self.slowly.push_front(Slowly { folder, below: false });
            }
        }
        if !self.slowly.is_empty() {
            return Ok(());
        }
        if self.unwatched_at.is_none() && !self.unwatched.is_empty() {
            self.unwatched_at = Some(now + times.unwatched);
        }
        if std::mem::take(&mut self.then_all) {
            let tops = self.store.folders_in(0)?.into_iter();
            self.slowly = tops.map(|folder| Slowly { folder, below: true }).collect();
        }
        Ok(())
    }

    /// Looks at the files of the next folder or reads the next file, each in
    /// its turn, and says when to go on.
    fn take_a_turn(
        &mut self,
        shared: &Shared,
        rules: &Rules,
        power: &mut Power,
        times: &Times,
    ) -> Result<Next> {
        let mut next = None;
        if self.reads_next || self.slowly.is_empty() {
            self.reads_next = false;
            next = self.read(shared, rules, power, times)?;
            if next.is_none() {
                return Ok(Next::At(self.rests_until));
            }
        }
        if !self.slowly.is_empty() && power.waits(true).is_some() {
            return Ok(Next::WithPower);
        }
        let Some(folder) = self.slowly.pop_front() else { return Ok(next.unwrap_or(Next::Now)) };
        let now = Instant::now();
        self.look_slowly(rules, folder)?;
        self.reads_next = true;
        self.rests_until = now + now.elapsed() * times.rests;
        Ok(Next::At(self.rests_until))
    }

    /// Notes the folders that were found, to be looked at.
    fn note_new(&mut self) {
        self.folders.extend(self.taking.folders.drain(..).map(Look::New));
    }

    fn look(&mut self, rules: &Rules, look: Look) -> Result<()> {
        let (Look::New(id) | Look::Known(id)) = look;
        let Some(folder) = self.store.thing(id)? else { return Ok(()) };
        let Some(path) = self.store.path(&folder)? else { return Ok(()) };
        if rules.enters(&path) != Enters::Not && !is_behind_link(rules, &path) {
            // Watched before it is looked at: what changes meanwhile is
            // told.
            self.watch(id, &path);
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

    fn watch(&mut self, id: Id, path: &str) {
        match self.watches.add(id, Path::new(path)) {
            Watching::Yes => {
                self.unwatched.remove(&id);
            }
            Watching::NoRoom => {
                self.unwatched.insert(id);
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
        Ok(())
    }

    /// Looks at each file in a folder.
    fn look_slowly(&mut self, rules: &Rules, Slowly { folder, below }: Slowly) -> Result<()> {
        self.begin()?;
        if self.unwatched.contains(&folder)
            && let Some(thing) = self.store.thing(folder)?
            && let Some(path) = self.store.path(&thing)?
            && !is_behind_link(rules, &path)
        {
            // There may be room by now, as when many folders are gone.
            self.watch(folder, &path);
        }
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

    /// Reads the next file that waits for it. If it reads none, it says when
    /// to go on.
    fn read(
        &mut self,
        shared: &Shared,
        rules: &Rules,
        power: &mut Power,
        times: &Times,
    ) -> Result<Option<Next>> {
        self.waits = None;
        if self.store.counts().waiting == 0 || !rules.inside {
            return Ok(Some(Next::WhenTold));
        }
        let now = Instant::now();
        let after_question = shared.asked().map(|asked| asked + times.after_question);
        let reads_at = after_question.max(self.late.map(|(_, at)| at));
        if let Some(reads_at) = reads_at.filter(|at| *at > now) {
            return Ok(Some(Next::At(reads_at)));
        }
        self.waits = power.waits(rules.on_battery);
        if self.waits.is_some() {
            return Ok(Some(Next::WithPower));
        }
        if self.store.used()? > self.largest {
            // What a file that waits had in it before is not what it has.
            self.store.forget_stale_words()?;
            self.waits = Some(Waits::Large);
            return Ok(Some(Next::WhenTold));
        }
        let quiet = i64::try_from(times.unchanged.as_nanos()).unwrap_or(i64::MAX);
        let Some(thing) = self.store.next_to_read(clock(), quiet)? else {
            return Ok(Some(Next::At(now + times.unchanged)));
        };
        self.begin()?;
        // One that is late twice may be so each time, and would keep all
        // others waiting for ever.
        let was_late = self.late.take().is_some_and(|(id, _)| id == thing.id);
        if !self.read_one(shared, rules, &thing, was_late)? {
            let again = now + times.again;
            self.late = Some((thing.id, again));
            return Ok(Some(Next::At(again)));
        }
        self.rests_until = now + now.elapsed() * times.rests;
        Ok(None)
    }

    /// Reads `thing`. Returns whether it, or any other, can be read now;
    /// always, if this is the `last` time that it is tried.
    fn read_one(
        &mut self,
        shared: &Shared,
        rules: &Rules,
        thing: &Thing,
        last: bool,
    ) -> Result<bool> {
        let path = self.store.path(thing)?.unwrap_or_default();
        let read = match open(Path::new(&path)) {
            Ok(file) => shared.reads.read(&file, &thing.name, TEXT_MOST),
            Err(why) if is_passing(&why) => Read::Later,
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
            Read::Later if !last => return Ok(false),
            Read::Nothing | Read::Later => self.store.read(thing, None)?,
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
        if let Err(why) = self.store.commit() {
            // Somebody reads for longer than this waits. All stays noted, and
            // is written down with what comes next.
            return if is_busy(&why) { Ok(()) } else { Err(why) };
        }
        self.open_since = None;
        for change in &self.taking.changes {
            if let Change::Gone(id) = change {
                self.watches.remove(*id);
                self.unwatched.remove(id);
            }
        }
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
            // What was read last is found once it is written down.
            None if unread > 0 || self.open_since.is_some() => Does::Inside,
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

/// Whether `error` says that the machine has too little of something now, and
/// nothing of the file.
fn is_passing(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE | libc::ENOMEM))
}

#[cfg(test)]
mod tests;
