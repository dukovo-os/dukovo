// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The jobs there are, and whose turn it is. Jobs on different disks run
//! side by side; those that share one take turns, the first one first. Each
//! begins at once and is paused after a moment if another has its disk, so
//! that a small one never waits for a large one.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use file_work::archive::Password;
use file_work::ask::{AT_ONCE, Doing, End, Row, State};
use file_work::plan::{Act, Item, Moment, Plan, Step, Word};
use file_work::said::{Clash, Left, Limits, Progress, Why};
use file_work::{is_in, split};

use crate::desk::Conn;
use crate::history::Done;
use crate::records::{Record, Way};
use crate::versions::Follow;

/// How long a job runs beside another that has its disk.
const TRIAL: Duration = Duration::from_secs(1);

/// How many jobs run at once at most, each in a process of its own.
const ALIVE_MAX: usize = 32;

/// How many jobs that ended wait for the person to see how.
const ENDED_MAX: usize = 100;

/// All that a job is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The plan.
    pub plan: Plan,
    /// What it is about.
    pub items: Vec<Item>,
    /// The steps to undo.
    pub steps: Vec<Step>,
    /// The AI client that it is done for.
    pub client: Option<String>,
}

impl Order {
    /// Takes that the copy of the item at `path` got the name `to`, or that
    /// the item was packed there with the sum `sum`, for a job that goes on.
    pub fn named(&mut self, path: &str, to: &str, sum: Option<u64>) {
        let named = |item: &&mut Item| (item.free || sum.is_some()) && item.path == path;
        if let Some(item) = self.items.iter_mut().find(named) {
            if item.free {
                (item.to, item.free) = (Some(to.to_owned()), false);
            }
            item.sum = sum;
        }
    }
}

/// What a job is for.
#[derive(Debug, PartialEq, Eq)]
pub enum For {
    /// Something new.
    New,
    /// To undo this act. Its steps are the job's.
    Undo(Box<Done>),
    /// To do this act again, likewise.
    Redo(Box<Done>),
    /// To look into a folder as an administrator, and into those beneath.
    Look {
        /// For whom.
        conn: Conn,
        /// The folder.
        top: String,
        /// The requests that wait for an answer, the first one first, each
        /// with its folder. One that was closed has no number any more.
        waits: VecDeque<(Option<u32>, String)>,
    },
    /// To take away what a job that was cut off left half copied. Nobody
    /// has to see that.
    Clear,
    /// To take what is old out of the Trash, likewise.
    Age,
}

/// What a job that runs waits for before it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Halted {
    /// A yes to what it cannot do.
    Before(Box<Limits>),
    /// The answer where names were taken.
    Clashes,
    /// That what is in its way goes away.
    Held {
        /// What it is.
        why: Why,
        /// The file it is at.
        path: String,
        /// Whether it tries again by itself.
        by_itself: bool,
    },
    /// The password of an archive.
    Locked {
        /// The archive.
        path: String,
        /// Whether it got one that is not right.
        wrong: bool,
    },
}

/// Whose turn it is with a disk that several jobs want.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Nobody asked yet: it runs until then beside whoever has the disk.
    Trial(Duration),
    /// This job's.
    Has,
    /// Another's: this one is paused.
    Waits,
}

/// How far a job is on its way.
#[derive(Debug, PartialEq, Eq)]
pub enum Stage {
    /// It was not started yet.
    New,
    /// The trusted prompt is open for it.
    Asking,
    /// Its process runs.
    Alive,
    /// It ended.
    Ended(Box<End>),
    /// It was cut off.
    CutOff,
}

/// A job.
#[derive(Debug)]
pub struct Job {
    /// What it does, with its number.
    pub doing: Doing,
    /// What it is for.
    pub is_for: For,
    /// Whether an administrator has to allow it, or did.
    pub administrator: bool,
    /// Whether it reads its copies back.
    pub check: bool,
    /// Whether what it makes takes the next free name.
    pub free: bool,
    /// The path of its ledger, if it has one.
    pub ledger: Option<String>,
    /// Whether its paths go through no link ([`Plan::through_none`]).
    pub through_none: bool,
    /// Who asked for it, and under which number.
    pub asker: Option<(Conn, u32)>,
    /// The process that did.
    pub program: u32,
    /// The job whose rest it does, which goes off the list for it.
    pub instead_of: Option<u64>,
    /// When it began: on the wall, and by the clock that is never set.
    pub began: (Moment, Duration),
    /// All that it is to do, until that is on the disk.
    pub order: Option<Arc<Order>>,
    /// When its record was added to last, if it has one.
    pub noted: Option<Duration>,
    /// How far it was when that was written down last.
    pub far: Option<Progress>,
    /// From when on its record may be tried again, if it could not be
    /// written.
    pub tries: Duration,
    /// Whether it goes on from its record: it was cut off before.
    pub goes_on: bool,
    /// The items that got another name than was asked for or were packed, each
    /// with its name and its sum, until there is a record on the disk.
    pub named: Vec<(String, String, Option<u64>)>,
    /// The password for its archives, which is written down nowhere.
    pub password: Option<Password>,
    /// How far on its way it is.
    pub stage: Stage,
    /// The disks it is on, once it said so.
    pub disks: Option<BTreeSet<String>>,
    /// Its place among those that wait: the lowest goes first.
    pub rank: i64,
    /// Whose turn it is with its disks.
    pub turn: Turn,
    /// Whether the person paused it.
    pub paused: bool,
    /// Whether it was told to hold still last, and not to go on.
    pub holds: bool,
    /// Whether it was told to stop.
    pub stopping: bool,
    /// What it waits for.
    pub halted: Option<Halted>,
    /// Whether it is in the list that programs see.
    pub shown: bool,
    /// How far it is.
    pub progress: Option<Progress>,
    /// The names that were taken, while they are asked about.
    pub clashes: Vec<Clash>,
    /// What it left out.
    pub left: Vec<Left>,
    /// What it did.
    pub steps: Vec<Step>,
    /// The paths of its items, if it is done for an AI client: that is told
    /// where each is afterwards.
    pub items: BTreeSet<String>,
    /// What an undo did not undo.
    pub rest: Vec<Step>,
}

impl Job {
    /// A job that was not started yet.
    #[must_use]
    pub fn new(doing: Doing, is_for: For, order: Order, now: (Moment, Duration)) -> Job {
        let free = order.items.iter().all(|item| item.free);
        let items = match order.client {
            Some(_) => order.items.iter().map(|item| item.path.clone()).collect(),
            None => BTreeSet::new(),
        };
        Job {
            rank: i64::try_from(doing.id).unwrap_or(i64::MAX),
            administrator: match &is_for {
                For::Undo(done) | For::Redo(done) => done.administrator,
                For::Look { .. } => true,
                For::New | For::Clear | For::Age => false,
            },
            doing,
            is_for,
            check: order.plan.check,
            free,
            ledger: order.plan.ledger.clone(),
            through_none: order.plan.through_none,
            asker: None,
            program: 0,
            instead_of: None,
            began: now,
            order: Some(Arc::new(order)),
            noted: None,
            far: None,
            tries: Duration::ZERO,
            goes_on: false,
            named: Vec::new(),
            password: None,
            stage: Stage::New,
            disks: None,
            turn: Turn::Trial(now.1 + TRIAL),
            paused: false,
            holds: false,
            stopping: false,
            halted: None,
            shown: false,
            progress: None,
            clashes: Vec::new(),
            left: Vec::new(),
            steps: Vec::new(),
            items,
            rest: Vec::new(),
        }
    }

    /// Whether a person may see it in the list.
    #[must_use]
    pub fn is_seen(&self) -> bool {
        matches!(self.is_for, For::New) || self.is_back()
    }

    /// Whether it takes something back, or does it again.
    #[must_use]
    pub fn is_back(&self) -> bool {
        matches!(self.is_for, For::Undo(_) | For::Redo(_))
    }

    /// Whether it is on its way, or will be.
    #[must_use]
    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::New | Stage::Asking | Stage::Alive)
    }

    /// Whether it is to be in the list, though it is not yet: it did not
    /// end soon.
    #[must_use]
    pub fn is_late(&self) -> bool {
        self.is_open() && !self.shown && self.is_seen()
    }

    /// Whether it would run now if its disks were free. Whoever looks into
    /// a folder takes no turns.
    fn wants(&self) -> bool {
        self.stage == Stage::Alive
            && !matches!(self.is_for, For::Look { .. })
            && !self.paused
            && !self.stopping
            && self.halted.is_none()
    }

    /// Whether this job and `other` are on one disk.
    #[must_use]
    pub fn shares_with(&self, other: &Job) -> bool {
        match (&self.disks, &other.disks) {
            (Some(one), Some(other)) => !one.is_disjoint(other),
            _ => false,
        }
    }

    /// Its row in the list.
    #[must_use]
    pub fn row(&self) -> Row {
        Row {
            doing: self.doing.clone(),
            back: self.is_back(),
            administrator: self.administrator,
            check: self.check,
            began: self.began.0,
            state: self.state(),
            progress: self.progress.clone(),
            left: match &self.stage {
                Stage::Ended(end) => end.ended.left,
                _ => 0,
            },
        }
    }

    /// Whether it deletes files for good.
    fn deletes(&self) -> bool {
        let is_act = matches!(self.doing.act, Act::Delete | Act::Empty);
        is_act && matches!(self.is_for, For::New | For::Age)
    }

    /// What the versions of files are told as it begins with `order`: what it
    /// deletes for good, if it does.
    #[must_use]
    pub fn goes(&self, order: &Order) -> Option<Follow> {
        self.deletes().then(|| {
            let paths = || order.items.iter().map(|item| item.path.clone()).collect();
            let paths = (self.doing.act == Act::Delete).then(paths);
            Follow::Goes { job: self.doing.id, paths }
        })
    }

    /// What they are told as it ends.
    #[must_use]
    pub fn went(&self) -> Option<Follow> {
        self.deletes().then_some(Follow::Went { job: self.doing.id })
    }

    fn state(&self) -> State {
        match (&self.stage, &self.halted) {
            (Stage::Asking, _) => State::Asking,
            (Stage::CutOff, _) => State::CutOff,
            (Stage::Ended(end), _) => State::Ended(end.clone()),
            _ if self.stopping => State::Stopping,
            (_, Some(Halted::Before(limits))) => State::Before(limits.clone()),
            (_, Some(Halted::Clashes)) => State::Clashes(self.clashes.len() as u64),
            (_, Some(Halted::Held { why, path, by_itself })) => {
                State::Held { why: why.clone(), path: path.clone(), by_itself: *by_itself }
            }
            (_, Some(Halted::Locked { path, wrong })) => {
                State::Locked { path: path.clone(), wrong: *wrong }
            }
            _ if self.paused => State::Paused,
            _ if self.stage == Stage::New || self.turn == Turn::Waits => State::Waiting,
            _ => State::Running,
        }
    }

    /// What is written down of it.
    #[must_use]
    pub fn record(&self) -> Record {
        Record {
            doing: self.doing.clone(),
            way: match self.is_for {
                For::Undo(_) => Way::Undo,
                For::Redo(_) => Way::Redo,
                _ => Way::New,
            },
            administrator: self.administrator,
            check: self.check,
            began: self.began.0,
            progress: self.progress.clone().unwrap_or_default(),
        }
    }
}

/// What work is about, in short.
#[must_use]
pub fn doing(id: u64, order: &Order) -> Doing {
    let items = &order.items;
    let path =
        |item: &Item| if item.path.is_empty() { item.to.clone() } else { Some(item.path.clone()) };
    let folder = |path: Option<String>| split(&path?).map(|(folder, _)| folder.to_owned());
    let common = |of: &dyn Fn(&Item) -> Option<String>| {
        let first = folder(of(items.first()?))?;
        items.iter().all(|item| folder(of(item)).as_ref() == Some(&first)).then_some(first)
    };
    let named = match order.plan.act {
        Act::Rename => items.len() == 1,
        Act::Pack(_) => !items.is_empty(),
        _ => false,
    };
    Doing {
        id,
        act: order.plan.act.clone(),
        count: items.len() as u64,
        first: items.first().and_then(path).unwrap_or_default(),
        from: common(&path),
        to: if named { items[0].to.clone() } else { common(&|item| item.to.clone()) },
        client: order.client.clone(),
    }
}

/// The jobs, by their numbers.
#[derive(Debug, Default)]
pub struct Jobs {
    all: BTreeMap<u64, Job>,
}

impl Jobs {
    /// The job `number`.
    #[must_use]
    pub fn get(&self, number: u64) -> Option<&Job> {
        self.all.get(&number)
    }

    /// The job `number`.
    pub fn get_mut(&mut self, number: u64) -> Option<&mut Job> {
        self.all.get_mut(&number)
    }

    /// Every job, the oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Job> {
        self.all.values()
    }

    /// Every job, the oldest first.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Job> {
        self.all.values_mut()
    }

    /// Adds `job`.
    pub fn add(&mut self, job: Job) {
        self.all.insert(job.doing.id, job);
    }

    /// Takes the job `number` off.
    pub fn remove(&mut self, number: u64) -> Option<Job> {
        self.all.remove(&number)
    }

    /// The jobs that can be started now, the first one first. An undo goes
    /// after the one before it, since it builds on what that left; with
    /// `backs_wait` none goes. An administrator is asked one thing at a
    /// time.
    #[must_use]
    pub fn to_start(&self, backs_wait: bool) -> Vec<u64> {
        let runs = |job: &&Job| matches!(job.stage, Stage::Alive | Stage::Asking);
        let mut room = ALIVE_MAX.saturating_sub(self.iter().filter(runs).count());
        let mut back = backs_wait || self.iter().filter(runs).any(Job::is_back);
        let mut asking = self.iter().any(|job| job.stage == Stage::Asking);
        let is_new = |job: &&Job| job.stage == Stage::New && !job.paused;
        let mut new: Vec<&Job> = self.iter().filter(is_new).collect();
        new.sort_by_key(|job| job.rank);
        let mut start = Vec::new();
        for job in new {
            if room == 0 {
                break;
            }
            if job.is_back() && back || job.administrator && asking {
                // Those after an undo that waits wait as well.
                back |= job.is_back();
                continue;
            }
            back |= job.is_back();
            asking |= job.administrator;
            room -= 1;
            start.push(job.doing.id);
        }
        start
    }

    /// Gives each disk to one of those that want it, and has the others
    /// wait.
    pub fn take_turns(&mut self, now: Duration) {
        let mut taken: BTreeSet<String> = BTreeSet::new();
        let mut waits = Vec::new();
        for job in self.all.values_mut() {
            if !job.wants() {
                // Whoever holds still gives its place away.
                job.turn = Turn::Trial(now + TRIAL);
            } else if job.turn == Turn::Has {
                taken.extend(job.disks.iter().flatten().cloned());
            } else {
                waits.push(job);
            }
        }
        waits.sort_by_key(|job| job.rank);
        for job in waits {
            let Some(disks) = &job.disks else { continue };
            job.turn = match job.turn {
                _ if disks.is_disjoint(&taken) => {
                    taken.extend(disks.iter().cloned());
                    Turn::Has
                }
                Turn::Trial(until) if now >= until => Turn::Waits,
                turn => turn,
            };
        }
    }

    /// The jobs that have to be told to hold still, or to go on, since they
    /// were told something else last.
    pub fn told(&mut self) -> Vec<(u64, Word)> {
        let mut told = Vec::new();
        for job in self.all.values_mut() {
            if job.stage != Stage::Alive || job.stopping || job.halted.is_some() {
                continue;
            }
            let holds = job.paused || job.turn == Turn::Waits;
            if job.holds != holds {
                job.holds = holds;
                told.push((job.doing.id, if holds { Word::Pause } else { Word::Go }));
            }
        }
        told
    }

    /// Has the job `number` go ahead of all others.
    pub fn go_first(&mut self, number: u64, now: Duration) {
        let first = self.iter().map(|job| job.rank).min().unwrap_or(0);
        let Some(job) = self.all.get_mut(&number) else { return };
        job.rank = first - 1;
        let disks = job.disks.clone().unwrap_or_default();
        for other in self.all.values_mut().filter(|other| other.doing.id != number) {
            let shares = other.disks.as_ref().is_some_and(|theirs| !theirs.is_disjoint(&disks));
            if other.turn == Turn::Has && shares {
                // Its time is over, and the first in line is another.
                other.turn = Turn::Trial(now);
            }
        }
    }

    /// When a trial ends next.
    #[must_use]
    pub fn next_turn(&self) -> Option<Duration> {
        let trials = self.iter().filter(|job| job.wants() && job.disks.is_some());
        let until = |job: &Job| if let Turn::Trial(until) = job.turn { Some(until) } else { None };
        trials.filter_map(until).min()
    }

    /// When a job is to be shown next that ran for longer than a moment.
    #[must_use]
    pub fn next_shown(&self) -> Option<Duration> {
        self.iter().filter(|job| job.is_late()).map(|job| job.began.1 + AT_ONCE).min()
    }

    /// The jobs that ended and that nobody looked at, but for the last ones.
    #[must_use]
    pub fn forgotten(&self) -> Vec<u64> {
        let ended = self.iter().filter(|job| matches!(job.stage, Stage::Ended(_)));
        let ended: Vec<u64> = ended.map(|job| job.doing.id).collect();
        ended[..ended.len().saturating_sub(ENDED_MAX)].to_vec()
    }

    /// The look into `folder` that `conn` was allowed already.
    pub fn look_at(&mut self, conn: Conn, folder: &str) -> Option<&mut Job> {
        self.all.values_mut().find(|job| {
            job.is_open()
                && !job.stopping
                && matches!(&job.is_for, For::Look { conn: whose, top, .. }
                    if *whose == conn && is_in(folder, top))
        })
    }
}
