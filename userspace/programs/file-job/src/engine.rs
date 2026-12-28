// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work itself: what every act has in common. An act goes through its
//! items one after the other; what fails is put aside and the rest goes on,
//! but for trouble that would meet every file, a full drive or one that was
//! taken out, which holds the job until somebody says how it goes on or the
//! very drive is back.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use file_work::lines::{ROWS_BYTES, grouped};
use file_work::names::{Names, is_unread};
use file_work::places::{self, Keeper};
use file_work::plan::{Act, Item, Moment, Plan, Seen, Step, Word};
use file_work::said::{Checked, Ended, How, Left, Limits, NotKept, Report, Why};
use file_work::{is_in, join, split};

use crate::files::{Dress, Drive, Facts, Files, Held, Kind, ListsFrom, reach};
use crate::pace::Pace;
use crate::talk::Talk;
use crate::why::{error, why};

mod clashes;
mod clear;
mod copy;
mod handed;
mod ledger;
mod look;
mod make;
mod moves;
mod pack;
mod remove;
mod rights;
#[cfg(test)]
mod tests;
mod trash;
mod undo;
mod unpack;

use clashes::{Met, PutAway};
use copy::{Batch, Coming, Crew, To, Twin};
use handed::{Down, Gets};
use ledger::Ledger;
use moves::{Away, Carried};
use trash::Bin;

/// The deepest a job follows folders in folders.
const DEPTH_MAX: usize = 128;

/// What one ZIP file is packed with at the most, so that it is read again;
/// less in a test, which makes that many files.
const ZIP_MEMBERS_MOST: u64 = if cfg!(test) { 1_000 } else { file_work::archive::ZIP_MEMBERS_MOST };
const ZIP_NAMES_MOST: u64 = if cfg!(test) { 64 << 10 } else { file_work::archive::ZIP_NAMES_MOST };
/// How many folders are kept open for the items that follow.
const PLACES: usize = 8;
/// How many of the things left out are named; the rest is counted.
const LEFT_MAX: usize = 10_000;
/// How many bytes they are named with at the most: docd gives them to a
/// window at once.
const LEFT_BYTES: usize = if cfg!(test) { 64 << 10 } else { 8 << 20 };
/// How often a job tries a computer again that does not answer, and how many
/// times: for ten minutes.
const TRY_AGAIN: Duration = Duration::from_secs(10);
const TRIES: u32 = 60;
/// How often a job looks whether a drive that was taken out is back.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// How often a job says its steps, so that whoever has it go on after a crash
/// knows them. What waits is finished before.
const SAY_EVERY: Duration =
    if cfg!(test) { Duration::from_millis(60) } else { Duration::from_secs(5) };

/// Why a job does not go on with what it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    /// It was told to stop.
    Stopped,
    /// A drive went and is back: every folder has to be opened anew.
    Again,
}

type Done<T> = Result<T, Halt>;

/// What is done about an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// The same again: what was in the way may be gone.
    Retry,
    /// The file is left out.
    LeftOut,
}

/// A folder that is held open, and what is known of it.
struct Place<F: Files> {
    folder: F::Folder,
    path: String,
    id: (u64, u64),
    /// Whose what a job as root makes in it is.
    owner: (u32, u32),
    /// Its permissions: who may change what is in it, and whose group that
    /// has.
    mode: u32,
    /// When something in it was changed last, as it was opened.
    changed: Moment,
    /// Whether this job made it, so that all in it is the job's own.
    fresh: bool,
    /// What it hands down to what comes in it, once that was looked at.
    down: OnceLock<Down>,
    /// The rights that all that is copied into it gets, where it is a copy
    /// itself.
    gets: Option<Gets>,
}

type At<F> = Arc<Place<F>>;

impl<F: Files> Place<F> {
    /// The open `folder` at `path`, of which these are the `facts`.
    fn new(folder: F::Folder, path: String, facts: &Facts) -> Place<F> {
        let (id, owner, changed) = (facts.id(), facts.owner, facts.seen.changed);
        let (down, gets) = (OnceLock::new(), None);
        Place { folder, path, id, owner, mode: facts.mode, changed, fresh: false, down, gets }
    }

    fn path_of(&self, name: &str) -> String {
        join(&self.path, name)
    }
}

/// What came of the items that are not finished yet. A drive that goes in
/// the middle of them makes it void, since they are done over.
#[derive(Default)]
struct Tally {
    left: Vec<Left>,
    /// How many more were left out than are named.
    left_more: u64,
    stayed: u64,
    /// How many copies were read back and compared, and how many not.
    checked: (u64, u64),
}

impl Tally {
    fn add(&mut self, more: Tally) {
        let room = LEFT_MAX.saturating_sub(self.left.len());
        self.left_more += more.left_more + more.left.len().saturating_sub(room) as u64;
        self.left.extend(more.left.into_iter().take(room));
        self.stayed += more.stayed;
        self.checked.0 += more.checked.0;
        self.checked.1 += more.checked.1;
    }
}

/// The steps that were not said yet: a drive that goes may take back what
/// was not written out, and then they are not true.
#[derive(Default)]
struct Steps {
    steps: Vec<Step>,
    bytes: usize,
}

impl Steps {
    fn push(&mut self, step: Step) {
        self.bytes += step.size();
        self.steps.push(step);
    }

    /// Takes the steps after the first `len` out.
    fn split_off(&mut self, len: usize) -> Vec<Step> {
        let steps = self.steps.split_off(len);
        self.bytes -= steps.iter().map(Step::size).sum::<usize>();
        steps
    }

    /// Takes the steps of a move of the folder `path` to `copy` out.
    fn take_those_of(&mut self, path: &str, copy: &str) -> Vec<Step> {
        let is_of = |step: &mut Step| match step {
            Step::Made { path: to, .. }
            | Step::New { path: to, .. }
            | Step::Back { path: to, .. } => is_in(to, copy),
            Step::Moved { from, to, .. } | Step::Found { from, to, .. } => {
                is_in(from, path) && is_in(to, copy)
            }
            Step::Gone { path: from, .. } | Step::Rights { path: from, .. } => is_in(from, path),
            Step::Trashed { .. } | Step::Pointed { .. } => false,
        };
        let steps: Vec<Step> = self.steps.extract_if(.., is_of).collect();
        self.bytes -= steps.iter().map(Step::size).sum::<usize>();
        steps
    }
}

/// What [`Job::look_over`] counted of the members that an archive would
/// have.
#[derive(Default)]
struct Members {
    count: u64,
    /// The bytes of their names together.
    names: u64,
    /// How much of the path of what is counted now is not of its name in the
    /// archive.
    top: usize,
}

impl Members {
    fn fit_in_zip(&self) -> bool {
        self.count <= ZIP_MEMBERS_MOST && self.names <= ZIP_NAMES_MOST
    }
}

/// A job.
pub struct Job<'a, F: Files, T: Talk> {
    files: &'a F,
    talk: &'a mut T,
    plan: &'a Plan,
    /// The permissions that new files never get.
    umask: u32,
    /// Whether each copy is read back and compared, from here on.
    check: bool,
    pace: Pace,
    members: Members,
    /// The last folders that items were in or went to.
    places: Vec<At<F>>,
    /// The drives by their numbers, each with a folder on it.
    drives: HashMap<u64, (String, Drive)>,
    /// The Trash for the files of each filesystem.
    bins: HashMap<u64, Option<Arc<Bin<F>>>>,
    batch: Batch<F>,
    crew: Crew,
    /// The plan's items, and which of them is next.
    items: &'a [Item],
    next: usize,
    /// The folders that are being copied, outermost first.
    coming: Vec<Coming<F>>,
    /// The folders being written into, outermost first.
    chain: Vec<(u64, u64)>,
    hashes: RandomState,
    /// The paths this job gave a file, each with where that is from, as
    /// numbers: what is there is its own.
    given: HashMap<u64, u64>,
    /// Those of them that no step says yet, since the drive went right then.
    unnoted: HashSet<u64>,
    /// The folders that hold something else too than what this job copied
    /// from one folder.
    joined: HashSet<u64>,
    /// What was put back where it was, and in which folder, since the drives
    /// were written out last.
    put_back: Vec<(String, PutAway)>,
    /// The new folders that an undo found something in, which another item
    /// may have put there: they are looked at once more in the end.
    full: Option<Vec<Step>>,
    /// The steps of an undo that it did not undo, the last one first, and
    /// how many of them are so for good.
    rest: Vec<Step>,
    rest_settled: usize,
    /// The paths this job took something away from, likewise.
    gone: HashSet<u64>,
    /// Drives that can go and were changed since they were written out, by
    /// their numbers.
    unsaved: HashMap<u64, At<F>>,
    /// Files there that were not whole since then, by folder and name.
    parts: Vec<(String, String)>,
    /// Whether two folders are one, of the last two that were tried.
    one_folder: Option<([(u64, u64); 2], bool)>,
    /// Files with several names that were copied, and where to.
    twins: HashMap<(u64, u64), Twin>,
    /// What a move between drives copied, by the old path as a number.
    carried: HashMap<u64, Carried>,
    /// Whether what is copied goes from its old place after.
    carrying: bool,
    /// The items whose old files can go once all is written out.
    waiting: Vec<Away>,
    waiting_bytes: u64,
    /// A folder on each drive that the copies of moves went to since they
    /// were written out, by the drives' numbers.
    goals: HashMap<u64, At<F>>,
    /// Those with names that were taken: they go when that is answered.
    later: Vec<Away>,
    /// Folders that a move emptied, but for names that were taken.
    hollow: Vec<String>,
    /// The names that were taken, and how many there were in all.
    clashes: Vec<Met>,
    clashed: u64,
    /// Whether those are being done as the person said.
    resolving: bool,
    /// The files that the person had stay where they are.
    stay_out: HashSet<u64>,
    open: Tally,
    settled: Tally,
    /// How many files and bytes were done with what is settled.
    settled_pace: (u64, u64),
    steps: Steps,
    /// How many items have to be done again before steps are said, since a
    /// drive went: what is done again can make other steps of those that its
    /// first try noted.
    redone_at: usize,
    /// When steps were said last.
    said_at: Duration,
    /// How often they were said.
    sayings: u64,
    /// The folders whose steps say that this job made them, and were said.
    said: HashSet<u64>,
    not_kept: Vec<NotKept>,
    ledger: Ledger<F>,
    /// Whether a drive went, and what stands there may be this job's.
    again: bool,
    /// Whether it was told to stop while it took old files away.
    stopping: bool,
    /// What holds it still, and whether it tries again by itself.
    held: Option<(Why, bool)>,
    tries: u32,
    /// Whether it takes something to the Trash that was copied there.
    throwing: bool,
    /// Whether what moves comes out of the Trash.
    putting_back: bool,
    /// Whether an archive that an undo comes to is all there is of a file.
    is_only_copy: bool,
    /// The sums of what this job packed, by the paths of the items.
    sums: HashMap<u64, u64>,
    /// What the person took out of the Trash, by its path there.
    thrown: HashSet<String>,
    /// Where an undo took something back to: it may have a new number.
    renewed: HashSet<String>,
    /// Files whose times this job changed itself.
    touched: HashSet<(u64, u64)>,
    /// The files as an administrator was shown them that have a time after
    /// the yes: a clock was ahead of this one when they were written.
    ahead: HashSet<Seen>,
}

impl<'a, F: Files, T: Talk> Job<'a, F, T> {
    /// The job that `plan` asks for.
    pub fn new(files: &'a F, talk: &'a mut T, plan: &'a Plan) -> Job<'a, F, T> {
        Job {
            files,
            talk,
            plan,
            umask: files.umask(),
            check: plan.check,
            pace: Pace::default(),
            members: Members::default(),
            places: Vec::new(),
            drives: HashMap::new(),
            bins: HashMap::new(),
            batch: Batch::default(),
            crew: Crew::default(),
            items: &[],
            next: 0,
            coming: Vec::new(),
            chain: Vec::new(),
            hashes: RandomState::new(),
            given: HashMap::new(),
            unnoted: HashSet::new(),
            joined: HashSet::new(),
            put_back: Vec::new(),
            full: Some(Vec::new()),
            rest: Vec::new(),
            rest_settled: 0,
            gone: HashSet::new(),
            unsaved: HashMap::new(),
            parts: Vec::new(),
            one_folder: None,
            twins: HashMap::new(),
            carried: HashMap::new(),
            carrying: false,
            waiting: Vec::new(),
            waiting_bytes: 0,
            goals: HashMap::new(),
            later: Vec::new(),
            hollow: Vec::new(),
            clashes: Vec::new(),
            clashed: 0,
            resolving: false,
            stay_out: HashSet::new(),
            open: Tally::default(),
            settled: Tally::default(),
            settled_pace: (0, 0),
            steps: Steps::default(),
            redone_at: 0,
            said_at: Duration::ZERO,
            sayings: 0,
            said: HashSet::new(),
            not_kept: Vec::new(),
            ledger: Ledger::default(),
            again: false,
            stopping: false,
            held: None,
            tries: 0,
            throwing: false,
            putting_back: plan.act == Act::PutBack,
            is_only_copy: false,
            sums: HashMap::new(),
            thrown: HashSet::new(),
            renewed: HashSet::new(),
            touched: HashSet::new(),
            ahead: HashSet::new(),
        }
    }

    /// Does the plan with `items`, or undoes `steps`, and says how it ended.
    pub fn run(mut self, items: &'a [Item], steps: Vec<Step>) {
        let done = self.work(items, steps);
        self.end(done);
    }

    fn work(&mut self, items: &'a [Item], steps: Vec<Step>) -> Done<()> {
        if self.plan.going_on || self.plan.clearing {
            self.clear(items, &steps)?;
        }
        match self.plan.act {
            _ if self.plan.clearing => Ok(()),
            Act::Undo => self.undo(steps),
            Act::Look => self.look(items),
            Act::Empty => self.empty(items),
            _ => {
                self.items = items;
                self.act(items)
            }
        }
    }

    fn act(&mut self, items: &[Item]) -> Done<()> {
        let act = &self.plan.act;
        // Nothing is counted before a delete, which would take as long again.
        if matches!(act, Act::Copy | Act::Move) {
            self.look_over(items)?;
        } else if let Act::Pack(pack) = act {
            self.look_over(items)?;
            self.pace.of += if pack.throw { items.len() as u64 } else { 0 };
        } else if matches!(act, Act::Unpack(_)) {
            self.look_at_archives(items);
        } else {
            self.pace.of = items.len() as u64;
        }
        self.open_ledger(items);
        let turn;
        let mut items = items;
        let mut spares = Vec::new();
        if *act == Act::Rename {
            let spare = |path: &str| {
                let (folder, name) = split(path).unwrap_or_default();
                let spare = file_work::names::aside(name, self.files.random());
                spares.push((path.to_owned(), join(folder, &spare)));
                spare
            };
            turn = moves::in_turn(items, spare);
            items = &turn;
        }
        let mut done = 0;
        let ended = loop {
            match self.round(items, &mut done) {
                Err(Halt::Again) => self.start_over(),
                ended => break ended,
            }
        };
        for (path, spare) in spares {
            // If a drive goes right then, or the person stops the job, the
            // file is there with the other name.
            let _ = self.leave_spare(&spare, &path);
        }
        ended
    }

    /// Goes through `items`, of which the first `done` are finished.
    fn round(&mut self, items: &[Item], done: &mut usize) -> Done<()> {
        if let Act::Pack(how) = &self.plan.act {
            self.pack(items, how)?;
        }
        for (at, item) in items.iter().enumerate().skip(*done) {
            self.listen()?;
            self.next = at + 1;
            self.item(item)?;
            let is_due = self.is_due();
            if is_due || self.ledger.is_full() {
                self.settle()?;
            }
            if is_due {
                self.save()?;
            }
            if self.is_settled() {
                *done = at + 1;
                self.keep();
            }
            if is_due {
                self.said_at = self.talk.elapsed();
            }
        }
        self.settle()?;
        self.resolve()?;
        self.enter_due()?;
        self.save()?;
        *done = items.len();
        self.keep();
        Ok(())
    }

    fn item(&mut self, item: &Item) -> Done<()> {
        match &self.plan.act {
            Act::Copy => self.copy_item(item),
            Act::Move | Act::Rename => self.move_item(item),
            Act::PutBack => self.put_back(item),
            Act::Link => self.link_item(item),
            Act::Point(to) => self.point_item(item, to),
            Act::Trash => self.trash_item(item),
            Act::Delete | Act::Empty => self.delete_item(item),
            Act::MakeFolder => self.make_folder_item(item),
            Act::MakeFile => self.make_file_item(item),
            act @ (Act::Rights(_) | Act::Share(_)) => match act.rights(&item.path) {
                Some(change) => self.rights_item(item, change),
                // docd takes no work that says no rights for an item.
                None => Ok(()),
            },
            Act::Unpack(how) => self.unpack_item(item, how),
            // They have no items, or do all of them as one.
            Act::Undo | Act::Look | Act::Pack(_) => Ok(()),
        }
    }

    /// Whether a step that was said already says that this job made the
    /// folder at `path`, or one that it is in. What comes into it then has a
    /// step of its own.
    fn is_said(&self, path: &str) -> bool {
        let mut at = (!self.said.is_empty()).then_some(path);
        while let Some(path) = at {
            if self.said.contains(&self.hash(path)) {
                return true;
            }
            at = split(path).map(|(above, _)| above);
        }
        false
    }

    /// Whether the items so far are finished for good, but for names that
    /// were taken: nothing waits, and no drive could take anything back.
    fn is_settled(&self) -> bool {
        self.batch.is_empty()
            && self.waiting.is_empty()
            && self.later.is_empty()
            && self.hollow.is_empty()
            && self.unsaved.is_empty()
            && self.ledger.is_empty()
    }

    /// Takes that everything so far is finished, and says the steps of it
    /// once they fill a line or it is time to.
    fn keep(&mut self) {
        let open = std::mem::take(&mut self.open);
        self.settled.add(open);
        self.settled_pace = (self.pace.done, self.pace.bytes);
        for met in &mut self.clashes {
            met.kept = true;
        }
        let says = self.is_due() || self.steps.bytes >= ROWS_BYTES || self.plan.ledger.is_some();
        if says && self.next >= self.redone_at {
            self.say_steps();
        }
    }

    /// Whether it is time to say the steps.
    fn is_due(&self) -> bool {
        self.talk.elapsed().saturating_sub(self.said_at) >= SAY_EVERY
    }

    /// Finishes and says what was done so far of a folder that is copied, if
    /// it is time to: one folder can take as long as many items. A ledger has
    /// its entries by the item.
    fn say_in_time(&mut self) -> Done<()> {
        let says = self.plan.act == Act::Copy && self.plan.ledger.is_none();
        // The item it is at is not done again until its end.
        if says && self.next > self.redone_at && self.is_due() {
            self.flush()?;
            self.save()?;
            self.say_steps();
            self.said_at = self.talk.elapsed();
        }
        Ok(())
    }

    fn say_steps(&mut self) {
        self.sayings += 1;
        let now = self.files.now();
        for step in &mut self.steps.steps {
            // What is changed in the folder later is not of this job.
            if let Step::Made { path, seen } | Step::Back { path, seen, .. } = step
                && seen.folder
            {
                seen.changed = now;
                self.said.insert(self.hashes.hash_one(&**path));
            }
        }
        for steps in grouped(std::mem::take(&mut self.steps).steps, Step::size) {
            self.talk.say(Report::Steps(steps));
        }
    }

    /// Has the drives that can go written out, so that nothing the job did
    /// there comes undone when one does.
    fn save(&mut self) -> Done<()> {
        for (_, at) in std::mem::take(&mut self.unsaved) {
            self.tried(&at.path, None, |files| files.write_out(&at.folder))?;
        }
        self.parts.clear();
        self.put_back.clear();
        Ok(())
    }

    /// Begins the items that are not finished anew, after a drive went and
    /// came back. It may have lost what was not written out; what is there
    /// is found and not done twice.
    fn start_over(&mut self) {
        self.places.clear();
        self.drives.clear();
        self.bins.clear();
        self.chain.clear();
        self.one_folder = None;
        self.twins.clear();
        self.carried.clear();
        self.waiting.clear();
        self.waiting_bytes = 0;
        self.goals.clear();
        self.later.clear();
        self.hollow.clear();
        self.unsaved.clear();
        self.ledger.start_over();
        self.drop_batch();
        self.carrying = false;
        self.throwing = false;
        // Those of an undo, and of names that were taken, are done again at
        // the end.
        let is_last = self.resolving || self.undoing();
        self.redone_at = if is_last { usize::MAX } else { self.redone_at.max(self.next) };
        self.resolving = false;
        self.clashes.retain(|met| met.kept || met.choice.is_some());
        self.open = Tally::default();
        (self.pace.done, self.pace.bytes) = self.settled_pace;
        self.again = true;
        for (folder, name) in std::mem::take(&mut self.parts) {
            if let Ok(at) = self.place(&folder) {
                let _ = self.files.remove(&at.folder, &name);
            }
        }
        // The drive may have put it in the Trash again.
        for (folder, put_away) in std::mem::take(&mut self.put_back) {
            if let Ok(into) = self.place(&folder) {
                self.fetch_back(&into, put_away);
            }
        }
        self.check_steps();
    }

    /// Drops the steps that a drive took back, and has the others name the
    /// files by the numbers they have now.
    fn check_steps(&mut self) {
        let mut steps = Steps::default();
        let mut went = HashSet::new();
        let known = std::mem::take(&mut self.steps).steps;
        for mut step in known.into_iter().rev() {
            let is_copy = matches!(step, Step::Made { .. });
            let stands = match &mut step {
                Step::Made { path, seen }
                | Step::New { path, seen }
                | Step::Back { path, seen, .. }
                | Step::Trashed { at: path, seen, .. }
                | Step::Moved { to: path, seen, .. }
                | Step::Pointed { path, seen, .. } => {
                    let now = self.facts_at(path);
                    let stands = now.as_ref().is_some_and(|now| copy::is_like(seen, &now.seen));
                    let path = self.hash(path);
                    match now {
                        Some(now) if stands => *seen = now.seen,
                        // Perhaps the drive took no more than its time back,
                        // which shows when its turn comes again.
                        Some(_) if is_copy => _ = self.unnoted.insert(path),
                        _ => _ = self.given.remove(&path),
                    }
                    stands
                }
                Step::Gone { path, .. } | Step::Found { from: path, .. } => {
                    self.seen_at(path).is_none()
                }
                // It says what the file had that a later step took away, or
                // one that is still there.
                Step::Rights { path, seen, .. } => match self.seen_at(path) {
                    Some(now) => {
                        let stands = copy::is_like(seen, &now);
                        *seen = if stands { now } else { *seen };
                        stands
                    }
                    None => {
                        let mut above = std::iter::successors(Some(&**path), |path| {
                            split(path).map(|(above, _)| above)
                        });
                        above.any(|path| went.contains(path))
                    }
                },
            };
            if !stands {
                continue;
            }
            if let Step::Gone { path, .. }
            | Step::Moved { from: path, .. }
            | Step::Found { from: path, .. } = &step
            {
                went.insert(path.clone());
            }
            steps.push(step);
        }
        steps.steps.reverse();
        self.steps = steps;
    }

    fn end(mut self, done: Done<()>) {
        let how = if done.is_err() { How::Stopped } else { How::Done };
        self.drop_parts();
        self.enter_last();
        self.leave_there();
        for (_, at) in std::mem::take(&mut self.unsaved) {
            // It was stopped: what a drive that is gone lost is nobody's
            // concern any more.
            if let Err(e) = self.files.write_out(&at.folder)
                && !matches!(why(&e), Why::DriveGone | Why::ServerGone)
            {
                self.leave(&at.path, None, why(&e));
            }
        }
        self.keep();
        self.say_steps();
        for steps in grouped(std::mem::take(&mut self.rest), Step::size) {
            self.talk.say(Report::Rest(steps));
        }
        let Tally { left, left_more, stayed, checked } = std::mem::take(&mut self.settled);
        let left_of = left.len() as u64 + left_more;
        let mut bytes = 0;
        let named = left.into_iter().take_while(|left| {
            bytes += left.size();
            bytes <= LEFT_BYTES
        });
        for left in grouped(named.collect(), Left::size) {
            self.talk.say(Report::Left(left));
        }
        self.not_kept.sort_unstable();
        let progress = self.pace.progress();
        self.talk.say(Report::Ended(Ended {
            how,
            done: progress.done,
            of: progress.of,
            bytes: progress.bytes,
            stayed,
            left: left_of,
            not_kept: self.not_kept,
            checked: match checked {
                (0, _) => Checked::No,
                (_, 0) => Checked::All,
                (some, _) => Checked::Some(some),
            },
        }));
    }

    // What the person says meanwhile, and what they are told.

    /// Hears what was said since, and says how far the job is when it is
    /// time to: called between any two pieces of work.
    fn listen(&mut self) -> Done<()> {
        while let Some(word) = self.talk.heard() {
            self.word(&word)?;
        }
        if let Some(progress) = self.pace.due(self.talk.elapsed()) {
            self.talk.say(Report::Progress(progress));
        }
        Ok(())
    }

    fn word(&mut self, word: &Word) -> Done<()> {
        match word {
            Word::Stop => return Err(Halt::Stopped),
            Word::Pause => {
                self.wait_for_go()?;
            }
            Word::Check(check) => self.check = *check,
            // Words that came too late or were not asked for.
            Word::Go
            | Word::Begin
            | Word::Items(_)
            | Word::Steps(_)
            | Word::Answer(_)
            | Word::Look(_)
            | Word::Password(_) => {}
        }
        Ok(())
    }

    fn wait_for_go(&mut self) -> Done<()> {
        loop {
            match self.talk.hear(None) {
                Some(Word::Go) => {
                    self.pace.rested();
                    self.talk.say(Report::Going);
                    return Ok(());
                }
                Some(Word::Stop) => return Err(Halt::Stopped),
                Some(Word::Check(check)) => self.check = check,
                _ => {}
            }
        }
    }

    /// Holds still for `why` until somebody says that it goes on, until the
    /// drive is back, or until it is time to try a computer again.
    fn hold(&mut self, why: &Why, path: &str) -> Done<()> {
        let by_itself = *why == Why::ServerGone && self.tries < TRIES;
        let looks = *why == Why::DriveGone;
        let held = Some((why.clone(), by_itself));
        if self.held != held || !(by_itself || looks) {
            let (why, path) = (why.clone(), path.to_owned());
            self.talk.say(Report::Held { why, path, by_itself });
        }
        self.held = held;
        let at_most = if looks { Some(LOOK_AGAIN) } else { by_itself.then_some(TRY_AGAIN) };
        let mut was_away = false;
        loop {
            was_away |= looks && self.lost_a_drive();
            match self.talk.hear(at_most) {
                Some(Word::Go) => {
                    self.tries = 0;
                    break;
                }
                Some(Word::Stop) => return Err(Halt::Stopped),
                Some(Word::Check(check)) => self.check = check,
                None if by_itself => {
                    self.tries += 1;
                    break;
                }
                None if was_away && self.are_back() => break,
                _ => {}
            }
        }
        self.pace.rested();
        Ok(())
    }

    /// Takes that something was done: whatever held the job is gone.
    fn went_on(&mut self) {
        self.tries = 0;
        if self.held.take().is_some() {
            self.talk.say(Report::Going);
        }
    }

    /// Counts a file or folder as done.
    fn count(&mut self) {
        self.pace.done += 1;
        self.went_on();
    }

    // Trouble.

    /// What is done about `error`, which came of the file at `path` on its
    /// way to `to`.
    fn failed(&mut self, path: &str, to: Option<&str>, error: &io::Error) -> Done<Next> {
        let mut why = why(error);
        if matches!(why, Why::Unreadable | Why::Missing | Why::ReadOnly) && self.lost_a_drive() {
            why = Why::DriveGone;
        }
        match why {
            Why::Full => {
                self.hold(&why, path)?;
                return Ok(Next::Retry);
            }
            Why::ServerGone => {
                self.hold(&why, path)?;
                return Err(Halt::Again);
            }
            Why::DriveGone => {
                self.hold(&why, path)?;
                while self.lost_a_drive() {
                    self.hold(&why, path)?;
                }
                return Err(Halt::Again);
            }
            _ => {}
        }
        self.leave(path, to, why);
        Ok(Next::LeftOut)
    }

    /// Whether a drive that can go is not where it was.
    fn lost_a_drive(&self) -> bool {
        let mut fleeting = self.drives.values().filter(|(_, drive)| drive.is_fleeting());
        fleeting.any(|(path, drive)| !drive.is_there(&self.files.drive(path)))
    }

    /// Whether every drive that can go is where it was, and none is another
    /// one with the same name: the files would go to that one.
    fn are_back(&self) -> bool {
        let mut fleeting = self.drives.values().filter(|(_, drive)| drive.is_fleeting());
        fleeting.all(|(path, drive)| drive.is_same(&self.files.drive(path)))
    }

    /// Leaves out the file at `path`.
    fn leave(&mut self, path: &str, to: Option<&str>, why: Why) {
        if self.open.left.len() < LEFT_MAX {
            let entry = self.ledger.entry(self.hash(path)).cloned();
            let (path, to) = (path.to_owned(), to.map(str::to_owned));
            self.open.left.push(Left { path, to, why, entry });
        } else {
            self.open.left_more += 1;
        }
    }

    /// What `call` gives, tried again as long as it is worth it; none when
    /// the file at `path` is left out for it.
    fn tried<V>(
        &mut self,
        path: &str,
        to: Option<&str>,
        call: impl Fn(&F) -> io::Result<V>,
    ) -> Done<Option<V>> {
        loop {
            match call(self.files) {
                Ok(value) => return Ok(Some(value)),
                Err(e) => match self.failed(path, to, &e)? {
                    Next::Retry => {}
                    Next::LeftOut => return Ok(None),
                },
            }
        }
    }

    /// The facts of `name`, which the list of the folder `at` has; none when
    /// it is gone since, or is left out.
    fn listed(&mut self, at: &At<F>, name: &str) -> Done<Option<Facts>> {
        let path = at.path_of(name);
        let facts = self.tried(&path, None, |files| files.facts(&at.folder, name))?;
        if matches!(facts, Some(None)) && is_unread(name) {
            self.leave(&path, None, Why::Unnamed);
        }
        Ok(facts.flatten())
    }

    /// Takes what a drive could not keep.
    fn not_kept(&mut self, what: Vec<NotKept>) {
        for what in what {
            if !self.not_kept.contains(&what) {
                self.not_kept.push(what);
            }
        }
    }

    // The steps.

    /// Notes a step.
    fn note(&mut self, step: Step) {
        self.steps.push(step);
    }

    // Finding the way.

    /// Whether what has the path `goal` is what this job made there of the
    /// file at `path`, before a drive went.
    fn is_own(&self, goal: &str, path: &str) -> bool {
        self.again && self.given.get(&self.hash(goal)) == Some(&self.hash(path))
    }

    fn hash(&self, path: &str) -> u64 {
        self.hashes.hash_one(path)
    }

    /// Whether this job runs as root for a person.
    fn as_root(&self) -> bool {
        self.plan.as_of.is_some()
    }

    /// Whose the folder at `path` is, if nobody puts something in it by
    /// hand.
    fn closed(&self, path: &str) -> Option<Keeper> {
        places::closed(path, &self.plan.person.home)
    }

    /// Whether the file with these `facts` is as it was when the person
    /// said yes. Anyone could put another in its place while the prompt is
    /// open; only the kernel sets the time that tells. One that is ahead of
    /// this computer's clock even now was not set by it since: a camera's
    /// clock can be ahead, or this one was put back. The clock of a computer
    /// that has the folder is another one, and tells nothing of that.
    fn is_trusted(&self, facts: &Facts) -> bool {
        let is_here = || self.drives.get(&facts.seen.dev).is_some_and(|(_, on)| !on.remote);
        !self.is_late(facts)
            || self.ahead.contains(&facts.seen)
            || is_here() && facts.seen.changed > self.files.now()
    }

    /// Whether the time of change that `facts` have is after the yes, and is
    /// not of this job's making.
    fn is_late(&self, facts: &Facts) -> bool {
        self.plan.as_of.is_some_and(|yes| facts.seen.changed > yes)
            && !self.touched.contains(&facts.id())
    }

    /// Takes that this job is about to change what is in the folder `at`.
    fn will_change(&mut self, at: &At<F>) {
        if self.drive(at).is_fleeting() && !self.unsaved.contains_key(&at.id.0) {
            self.unsaved.insert(at.id.0, Arc::clone(at));
        }
        // The new time that gives the folder is no reason to leave it out
        // later. It is not looked at again: the file that is about to go was
        // looked at just now, and nothing is to come between.
        if self.plan.as_of.is_some_and(|yes| at.changed <= yes) {
            self.touched.insert(at.id);
        }
    }

    /// Whether it undoes what another job did. That asks nothing: a name
    /// that is in use again is left alone.
    fn undoing(&self) -> bool {
        self.plan.act == Act::Undo
    }

    /// The folder at `path`, opened one part at a time from the top.
    fn place(&mut self, path: &str) -> io::Result<At<F>> {
        if let Some(at) = self.places.iter().position(|place| place.path == path) {
            let place = self.places.remove(at);
            self.places.push(Arc::clone(&place));
            return Ok(place);
        }
        let folder = reach(self.files, path)?;
        let facts = self.files.facts_of(Held::Folder(&folder))?;
        let place = Arc::new(Place::new(folder, path.to_owned(), &facts));
        if self.places.len() == PLACES {
            self.places.remove(0);
        }
        self.places.push(Arc::clone(&place));
        Ok(place)
    }

    /// Whether `into` is the folder of which these are the `facts`, or in it,
    /// whatever it was called on the way.
    fn is_into(&mut self, facts: &Facts, into: &At<F>) -> bool {
        let up = |path: &String| split(path).map(|(folder, _)| folder.to_owned());
        let mut above = std::iter::successors(Some(into.path.clone()), up);
        facts.kind == Kind::Folder
            && above.any(|path| self.place(&path).is_ok_and(|at| at.id == facts.id()))
    }

    /// The folder `name` in `at`; none when it is left out. With `id`, only
    /// if it still is the one with these numbers.
    fn enter(
        &mut self,
        at: &At<F>,
        name: &str,
        id: Option<(u64, u64)>,
    ) -> Done<Option<(Place<F>, Facts)>> {
        let path = at.path_of(name);
        let entered = self.tried(&path, None, |files| {
            let folder = files.enter(&at.folder, name)?;
            let facts = files.facts_of(Held::Folder(&folder))?;
            if id.is_some_and(|id| id != facts.id()) {
                return Err(error(libc::ENOTDIR));
            }
            Ok((folder, facts))
        })?;
        Ok(entered.map(|(folder, facts)| (Place::new(folder, path, &facts), facts)))
    }

    /// The drive that `at` is on.
    fn drive(&mut self, at: &Place<F>) -> Drive {
        self.known_drive(at).clone()
    }

    fn known_drive(&mut self, at: &Place<F>) -> &Drive {
        let known = self.drives.entry(at.id.0);
        &known.or_insert_with(|| (at.path.clone(), self.files.drive(&at.path))).1
    }

    /// The folder an item is in, its name there and what it is; none when it
    /// is left out: it is gone, or not what the person was shown.
    fn source(&mut self, item: &Item) -> Done<Option<(At<F>, String, Facts)>> {
        let to = item.to.as_deref();
        let Some((folder, name)) = split(&item.path) else {
            self.leave(&item.path, to, Why::Name);
            return Ok(None);
        };
        let Some(at) = self.opened(folder, &item.path, to)? else { return Ok(None) };
        self.drive(&at);
        let facts = self.tried(&item.path, to, |files| files.facts(&at.folder, name))?;
        let facts = match facts {
            Some(Some(facts)) => facts,
            Some(None) if self.was_done(item) => {
                self.count();
                return Ok(None);
            }
            Some(None) => {
                let why = if is_unread(name) { Why::Unnamed } else { Why::Missing };
                self.leave(&item.path, to, why);
                return Ok(None);
            }
            None => return Ok(None),
        };
        // The very file that was shown is trusted whatever its time says. Of
        // one that was not shown the time is all there is.
        let is_late = self.is_late(&facts);
        if is_late && item.seen == Some(facts.seen) {
            self.ahead.insert(facts.seen);
        }
        let is_other = match &item.seen {
            Some(seen) => !self.is_taken(seen, &facts),
            None => is_late,
        };
        if is_other || !self.is_trusted(&facts) {
            self.leave(&item.path, to, Why::Changed);
            return Ok(None);
        }
        Ok(Some((at, name.to_owned(), facts)))
    }

    /// Whether an item that is gone was taken away by this job, before a
    /// drive went, or by an earlier run of it.
    fn was_done(&mut self, item: &Item) -> bool {
        let before =
            self.plan.going_on && item.to.as_deref().is_some_and(|to| self.facts_at(to).is_some());
        before || self.gone.contains(&self.hash(&item.path))
    }

    /// Whether an item is taken that was `shown` and is as `facts` say. One
    /// that can be had back goes though a program still writes to it, as to a
    /// log or a download; for good goes only what the person saw.
    fn is_taken(&self, shown: &Seen, facts: &Facts) -> bool {
        let comes_back = self.plan.act != Act::Delete && !self.as_root();
        self.is_the_one(shown, facts) || comes_back && shown.same_file(&facts.seen)
    }

    /// Whether a file is the one that the person was shown, with the same in
    /// it. A folder is the one whatever came into it since: that is no more
    /// than its time says. A drive that was taken out and came back has a new
    /// number, and FAT gives its files new ones too. An administrator's yes
    /// is for the very file as it was, though, but for the rights that this
    /// job gave it.
    fn is_the_one(&self, shown: &Seen, facts: &Facts) -> bool {
        let now = &facts.seen;
        if self.as_root() {
            let is_touched = self.touched.contains(&facts.id());
            return shown == now || is_touched && shown.same_content(now);
        }
        let like = (shown.size, shown.modified) == (now.size, now.modified);
        shown.same_file(now) && (shown.folder || like)
            || *shown == self.as_numbered(shown, now)
            || self.again && like
    }

    /// A file as it is `now`, with the number that it had when it was `seen`
    /// if it is on a drive of another computer. That gives a file another
    /// number once it has forgotten the first, so all the rest has to tell
    /// there whether it is the same.
    fn as_numbered(&self, seen: &Seen, now: &Seen) -> Seen {
        let ino = if self.is_remote(now.dev) { seen.ino } else { now.ino };
        Seen { ino, ..*now }
    }

    /// Whether the drive with this number, on which something was looked at,
    /// is another computer's.
    fn is_remote(&self, dev: u64) -> bool {
        self.drives.get(&dev).is_some_and(|(_, drive)| drive.remote)
    }

    /// What `name` in `at` is, right before it goes for good.
    fn last_look(&mut self, at: &At<F>, name: &str) -> io::Result<Option<Facts>> {
        let facts = self.files.facts(&at.folder, name)?;
        if !self.known_drive(at).remote || facts.is_none_or(|facts| facts.kind != Kind::File) {
            return Ok(facts);
        }
        // What is said of a name there may be from a list that was made a
        // while ago. For an open file the other computer is asked.
        let file = match self.files.open(&at.folder, name) {
            Ok(file) => file,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => return Ok(None),
            Err(e) => return Err(e),
        };
        let named = self.files.facts(&at.folder, name)?;
        let opened = self.files.facts_of(Held::File(&file))?;
        // Another one may have got the name since that was opened.
        if opened.links == 0 {
            return self.files.facts(&at.folder, name);
        }
        Ok(named.map(|named| if named.id() == opened.id() { opened } else { named }))
    }

    /// The folder at `path`, for the file at `of`; none when that is left
    /// out.
    fn opened(&mut self, path: &str, of: &str, to: Option<&str>) -> Done<Option<At<F>>> {
        loop {
            match self.place(path) {
                Ok(at) => return Ok(Some(at)),
                Err(e) => match self.failed(of, to, &e)? {
                    Next::Retry => {}
                    Next::LeftOut => return Ok(None),
                },
            }
        }
    }

    /// The folder an item goes to and its name there; none when it is left
    /// out.
    fn target(&mut self, item: &Item) -> Done<Option<(At<F>, To)>> {
        let of = if item.path.is_empty() { item.to.as_deref() } else { Some(item.path.as_str()) };
        let of = of.unwrap_or_default();
        let Some((folder, name)) = item.to.as_deref().and_then(split) else {
            self.leave(of, None, Why::Name);
            return Ok(None);
        };
        let Some(at) = self.opened(folder, of, item.to.as_deref())? else { return Ok(None) };
        let is_new = self.again && !self.as_root();
        if item.into.is_some_and(|into| into != at.id) && !is_new {
            self.leave(of, item.to.as_deref(), Why::Changed);
            return Ok(None);
        }
        let drive = self.drive(&at);
        let name = drive.names.instead(name).unwrap_or_else(|| name.to_owned());
        Ok(Some((at, To { free: item.free, ..To::new(name) })))
    }

    // Before the start.

    /// Counts what there is to do, and says what cannot be done.
    fn look_over(&mut self, items: &[Item]) -> Done<()> {
        let mut limits = Limits::default();
        let mut needs = 0;
        let mut into = None;
        for item in items {
            self.listen()?;
            if item.alone {
                // Nothing that is in it is counted, as nothing of it comes.
                self.pace.of += 1;
                continue;
            }
            let Some((folder, name)) = split(&item.path) else { continue };
            // What goes wrong here goes wrong again when the item is done,
            // and is said then.
            let Ok(at) = self.place(folder) else { continue };
            let Ok(Some(facts)) = self.files.facts(&at.folder, name) else { continue };
            let from = self.drive(&at);
            self.members.top = folder.len() + 1;
            let mut rules = Rules::default();
            // What goes into an archive meets none of the drive's rules.
            let to = item.to.as_deref().filter(|_| !matches!(self.plan.act, Act::Pack(_)));
            if let Some((folder, _)) = to.and_then(split) {
                let Ok(to) = self.place(folder) else { continue };
                if self.plan.act == Act::Move && at.id.0 == to.id.0 {
                    // It only gets another name.
                    self.pace.of += 1;
                    continue;
                }
                let drive = self.drive(&to);
                rules = Rules { names: drive.names, file_max: drive.file_max };
                let shares = drive.clones && drive.source == from.source;
                let before = self.pace.bytes_of;
                self.look_at(&at, name, &facts, &rules, &mut limits, 0)?;
                if !shares {
                    needs += self.pace.bytes_of - before;
                    into = Some(to);
                }
                continue;
            }
            self.look_at(&at, name, &facts, &rules, &mut limits, 0)?;
        }
        if let Some(room) = into.and_then(|to| self.files.room(&to.folder)) {
            limits.room = (needs > room).then_some((needs, room));
        }
        if limits.is_empty() {
            return Ok(());
        }
        self.talk.say(Report::Before(limits));
        self.wait_for_go()
    }

    fn look_at(
        &mut self,
        at: &At<F>,
        name: &str,
        facts: &Facts,
        rules: &Rules,
        limits: &mut Limits,
        depth: usize,
    ) -> Done<()> {
        self.pace.of += 1;
        self.members.count += 1;
        let name_in_archive = at.path_of(name).len().saturating_sub(self.members.top);
        // A folder's name ends with a slash.
        self.members.names += name_in_archive as u64 + u64::from(facts.kind == Kind::Folder);
        match facts.kind {
            Kind::File => {
                if rules.file_max.is_some_and(|max| facts.seen.size > max) {
                    limits.add_too_large(at.path_of(name), facts.seen.size);
                } else {
                    self.pace.bytes_of += facts.seen.size;
                }
            }
            Kind::Folder if depth < DEPTH_MAX => {
                self.listen()?;
                let Ok(folder) = self.files.enter(&at.folder, name) else { return Ok(()) };
                let Ok(names) = self.files.names(&folder) else { return Ok(()) };
                let inner = Arc::new(Place::new(folder, at.path_of(name), facts));
                for name in names {
                    if let Some(instead) = rules.names.instead(&name) {
                        limits.add_renamed(inner.path_of(&name), instead);
                    }
                    let Ok(Some(facts)) = self.files.facts(&inner.folder, &name) else { continue };
                    self.look_at(&inner, &name, &facts, rules, limits, depth + 1)?;
                }
            }
            Kind::Folder | Kind::Link | Kind::Special => {}
        }
        Ok(())
    }
}

/// What the drive that files go to asks of them.
#[derive(Default)]
struct Rules {
    names: Names,
    file_max: Option<u64>,
}

/// How something new is to be: with the times it has already.
fn as_new(mode: u32, owner: Option<(u32, u32)>, facts: &Facts) -> Dress {
    let (accessed, modified) = (facts.accessed, facts.seen.modified);
    Dress { mode, owner, lists: ListsFrom::Folder, accessed, modified }
}
