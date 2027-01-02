// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd does with what it hears. The [`Service`] waits for nothing and
//! touches no file: it is told one thing at a time and says what is to be
//! done about it, which [`outside`](crate::outside) does.
//!
//! Each piece of work is a job in a process of its own, file-job(8), from
//! one new folder to the copy of a whole disk. So nothing that hangs on a
//! drive or on a computer that does not answer keeps the service from
//! answering, and the work goes on when the window that asked for it is
//! closed.

mod apps;
mod asked;
mod inside;
mod moves;
mod reports;
mod sign_ins;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use file_work::allow::{self, Refused, Running};
use file_work::ask::{AT_ONCE, Answer, Asked, Doing, Hello, Refusal};
use file_work::plan::{Act, Item, Moment, Person, Plan, Seen, Step, Word};
use file_work::said::Report;

use self::apps::Apps;
use crate::desk::{Conn, Desk, Open};
use crate::documents::Common;
use crate::history::{Done, History};
use crate::jobs::{For, Job, Jobs, Order, Stage, doing};
use crate::records::{Loaded, Note, Record, Way};
use crate::sharing::Touched;
use crate::tasks::{Came, Task};
use crate::versions::Follow;
use crate::who::Who;

/// How long a job runs before what it does is written down, so that it can
/// go on after a crash.
const RECORD_AFTER: Duration = Duration::from_secs(5);
/// How often it is written down how far it is.
const NOTE_EVERY: Duration = Duration::from_secs(10);
/// How long after a record could not be written that is tried again: a full
/// disk has room again when somebody makes some.
const TRIES_EVERY: Duration = Duration::from_mins(1);
/// How long an undo waits until what the last one put back was looked at: a
/// drive that does not answer holds nobody up.
const RENEW_WITHIN: Duration = Duration::from_secs(2);
/// How long the jobs have to end once the person signed out.
const END_WITHIN: Duration = Duration::from_secs(8);
/// How often a sign-out is told anew what runs.
const TELL_EVERY: Duration = Duration::from_secs(1);
/// How many jobs there are at most, those that wait among them.
const JOBS_MAX: usize = 1_000;

/// This moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// By the clock that is never set.
    pub tick: Duration,
    /// By the one on the wall.
    pub wall: Moment,
}

/// What the service hears.
#[derive(Debug)]
pub enum Heard {
    /// Somebody connected.
    Connected {
        /// The number the connection has from now on.
        conn: Conn,
        /// Who it is.
        who: Who,
    },
    /// Its first line.
    Greeted {
        /// The connection.
        conn: Conn,
        /// What it says.
        hello: Hello,
    },
    /// A line after that.
    Said {
        /// The connection.
        conn: Conn,
        /// What it asks.
        asked: Asked,
    },
    /// A line that is none.
    Nonsense {
        /// The connection.
        conn: Conn,
        /// The request it is about, if it says that much.
        id: u32,
    },
    /// The connection is over.
    Left {
        /// The connection.
        conn: Conn,
    },
    /// A line of a job.
    Report {
        /// The job.
        job: u64,
        /// What it says.
        report: Report,
    },
    /// The process of a job ended.
    Over {
        /// The job.
        job: u64,
    },
    /// What came of [`Does::Allow`].
    Allowed {
        /// The job, which runs now if it was allowed.
        job: u64,
        /// Why not.
        allowed: Result<(), Refused>,
    },
    /// What came of [`Does::Real`].
    Real {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
        /// The path without a link on the way.
        folder: String,
    },
    /// What came of a [`Does::Task`] that the service goes on with.
    Came {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
        /// What.
        came: Came,
    },
    /// [`Does::List`], [`Does::Task`], [`Does::Documents`] or
    /// [`Does::Inside`] was answered, or [`Does::Watch`] is over.
    Listed {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
    },
    /// What came of [`Does::Renew`]: each path with the file as it was known
    /// and as it is.
    Renewed(Vec<(String, Seen, Seen)>),
    /// What came of [`Does::Load`].
    Loaded {
        /// The job.
        job: u64,
        /// What it was to do; none when that cannot be read.
        loaded: Option<Box<Loaded>>,
    },
    /// What came of [`Does::Record`].
    Recorded {
        /// The job.
        job: u64,
        /// Whether its record is on the disk.
        written: bool,
    },
    /// What has been in the Trash for too long.
    Old(Vec<Item>),
    /// The files that were used last are others.
    Used,
    /// The person's last session ended.
    End,
    /// Time passed.
    Ticked,
}

/// What the service wants done.
#[derive(Debug, PartialEq, Eq)]
pub enum Does {
    /// Greets the program at the other end.
    Greet {
        /// The connection.
        conn: Conn,
    },
    /// Answers a request.
    Answer {
        /// The connection.
        conn: Conn,
        /// The request.
        id: u32,
        /// The answer.
        answer: Answer,
    },
    /// Ends a connection, once it was told all that waits.
    Close {
        /// The connection.
        conn: Conn,
    },
    /// Finds out the path of `folder` without a link on the way.
    Real {
        /// The connection that asked.
        conn: Conn,
        /// Its request.
        id: u32,
        /// The folder.
        folder: String,
    },
    /// Answers a request with what is in the Trash.
    List {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
    },
    /// Does something about files in the hands of apps, and answers the
    /// request it is for.
    Task {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
        /// What.
        task: Task,
    },
    /// Serves what a new app has in its hands, on the connection that came
    /// with the request.
    Documents {
        /// The connection that asked.
        conn: Conn,
        /// Its request.
        id: u32,
        /// The first process of the app.
        process: u64,
        /// How many docds served it before.
        before: u32,
    },
    /// Removes the copies at these paths.
    DropCopies(Vec<String>),
    /// Finds out what is inside a file, and answers with it.
    Inside {
        /// The connection that asked.
        conn: Conn,
        /// Its request.
        id: u32,
        /// What is asked.
        ask: file_work::inside::Ask,
    },
    /// Tells an app each time that a file which it follows may be another.
    Watch {
        /// The connection that asked.
        conn: Conn,
        /// Its request.
        id: u32,
        /// Where the app finds the file.
        file: String,
        /// Where it really is.
        place: String,
    },
    /// Takes that nobody waits for [`Does::Inside`] or [`Does::Watch`] any
    /// more.
    Unwanted {
        /// The connection.
        conn: Conn,
        /// Its request.
        id: u32,
    },
    /// Starts a job as the person.
    Start {
        /// The job.
        job: u64,
        /// What it does.
        order: Arc<Order>,
    },
    /// Has a job started as root, if an administrator allows it.
    Allow {
        /// The job.
        job: u64,
        /// The process that asked for it.
        program: u32,
        /// What it does.
        order: Arc<Order>,
    },
    /// Closes the prompt for a job.
    Cancel {
        /// The job.
        job: u64,
    },
    /// Says something to a job.
    Tell {
        /// The job.
        job: u64,
        /// What.
        word: Word,
    },
    /// Writes down what a job does.
    Record {
        /// The job.
        job: u64,
        /// What a person sees of it.
        record: Box<Record>,
        /// All of it.
        order: Arc<Order>,
    },
    /// Adds to what is written down of a job.
    Note {
        /// The job.
        job: u64,
        /// What.
        note: Note,
    },
    /// Has nothing written down of a job any more.
    Forget {
        /// The job.
        job: u64,
    },
    /// Reads what a job was to do, for it to go on.
    Load {
        /// The job.
        job: u64,
    },
    /// Looks at the files at these paths, and gives those that are the same
    /// file as they are now.
    Renew(Vec<(String, Seen)>),
    /// Has the versions of files follow what a job does with these.
    Follow(Follow),
    /// Says what a sign-out would cut off.
    Running(Option<Running>),
    /// Says which folders the person shares, after a job that can have
    /// changed that.
    Shared(Touched),
    /// Ends docd.
    End,
}

/// The file service of a person.
#[derive(Debug)]
pub struct Service {
    person: Person,
    /// What the marks of the jobs come from ([`Plan::mark`]).
    marks: u32,
    now: Now,
    desks: BTreeMap<Conn, Desk>,
    jobs: Jobs,
    /// The number that was given last.
    last: u64,
    history: History,
    /// What is in the hands of apps, and on its way there.
    apps: Apps,
    /// The highest number that a job had which is off the list now.
    gone: Option<u64>,
    /// Whether what undo and redo would do is another now.
    back_changed: bool,
    /// The jobs whose rows are others now.
    changed: BTreeSet<u64>,
    /// Until when an undo waits for what the last one put back.
    renews: Option<Duration>,
    /// The jobs that are left as they were cut off, once they are read.
    leaves: BTreeSet<u64>,
    /// What a sign-out was told runs, and when.
    told: (Option<Running>, Duration),
    /// Until when the jobs have to end.
    ending: Option<Duration>,
    /// Whether docd was told to end.
    ended: bool,
    does: Vec<Does>,
}

/// What the records say of the jobs from before.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// Those that were cut off, in the order of their numbers.
    pub cut_off: Vec<(u64, Record)>,
    /// The highest number that one had.
    pub last: u64,
}

impl Service {
    /// The service of `person`, with what is known from `before`, and what
    /// apps have in `common`. `marks` is a number by chance.
    #[must_use]
    pub fn new(person: Person, before: Before, common: Common, marks: u32, now: Now) -> Service {
        let mut service = Service {
            person,
            marks,
            now,
            desks: BTreeMap::new(),
            jobs: Jobs::default(),
            last: before.last,
            history: History::default(),
            apps: Apps::new(common),
            gone: None,
            back_changed: false,
            changed: BTreeSet::new(),
            renews: None,
            leaves: BTreeSet::new(),
            told: (None, Duration::ZERO),
            ending: None,
            ended: false,
            does: Vec::new(),
        };
        for (number, record) in before.cut_off {
            service.jobs.add(service.cut_off(number, record));
        }
        service
    }

    /// The job of a record from before.
    fn cut_off(&self, number: u64, record: Record) -> Job {
        let done = || Box::new(Done::new(record.doing.clone(), record.administrator, Vec::new()));
        let is_for = match record.way {
            Way::New => For::New,
            Way::Undo => For::Undo(done()),
            Way::Redo => For::Redo(done()),
        };
        let nothing = self.items(record.doing.act.clone(), Vec::new());
        let doing = Doing { id: number, ..record.doing };
        Job {
            administrator: record.administrator,
            check: record.check,
            order: None,
            noted: Some(self.now.tick),
            stage: Stage::CutOff,
            shown: true,
            progress: Some(record.progress.clone()),
            far: Some(record.progress),
            ..Job::new(doing, is_for, nothing, (record.began, self.now.tick))
        }
    }

    /// Takes one thing, and says what is to be done about it.
    pub fn hears(&mut self, heard: Heard, now: Now) -> Vec<Does> {
        self.now = now;
        match heard {
            Heard::Connected { conn, who } => {
                self.desks.insert(conn, Desk::new(who));
            }
            Heard::Greeted { conn, hello } => self.greeted(conn, hello),
            Heard::Said { conn, asked } => self.said(conn, asked),
            Heard::Nonsense { conn, id } => self.refuse(conn, id, Refusal::Words),
            Heard::Left { conn } => self.left(conn),
            Heard::Report { job, report } => self.report(job, report),
            Heard::Over { job } => self.over(job),
            Heard::Allowed { job, allowed } => self.allowed(job, allowed),
            Heard::Real { conn, id, folder } => self.look(conn, id, folder),
            Heard::Came { conn, id, came } => self.came(conn, id, came),
            Heard::Listed { conn, id } => drop(self.close(conn, id)),
            Heard::Renewed(files) => {
                self.history.renew(&files);
                self.renews = None;
            }
            Heard::Loaded { job, loaded } => self.loaded(job, loaded.map(|loaded| *loaded)),
            Heard::Recorded { job, written } => self.recorded(job, written),
            Heard::Old(items) => {
                if !items.is_empty() {
                    let order = self.items(Act::Delete, items);
                    self.add(order, For::Age, None);
                }
            }
            Heard::Used => self.tell_recents(),
            Heard::End => self.end(),
            Heard::Ticked => {}
        }
        self.settle();
        std::mem::take(&mut self.does)
    }

    /// When the service is to be told that time passed.
    #[must_use]
    pub fn next_tick(&self) -> Option<Duration> {
        let tells = (self.running() != self.told.0).then_some(self.told.1 + TELL_EVERY);
        self.jobs
            .iter()
            .filter_map(next_note)
            .chain(tells)
            .chain(self.renews)
            .chain(self.ending.filter(|_| !self.ended))
            .chain(self.jobs.next_turn())
            .chain(self.jobs.next_shown())
            .chain(self.apps.next_tick())
            .min()
    }

    /// Does what follows from what was heard, whatever that was.
    fn settle(&mut self) {
        let tick = self.now.tick;
        self.renews = self.renews.filter(|until| *until > tick);
        let late = self.jobs.iter().filter(|job| job.is_late() && job.began.1 + AT_ONCE <= tick);
        let late: Vec<u64> = late.map(|job| job.doing.id).collect();
        for number in late {
            self.show(number);
        }
        if self.ending.is_none() {
            for number in self.jobs.to_start(self.renews.is_some()) {
                self.start(number);
            }
        }
        self.settle_apps();
        self.jobs.take_turns(tick);
        for (job, word) in self.jobs.told() {
            self.changed.insert(job);
            self.does.push(Does::Tell { job, word });
        }
        self.write_down();
        for number in self.jobs.forgotten() {
            self.take_off(number);
        }
        self.tell_rows();
        if std::mem::take(&mut self.back_changed) {
            let answer = Answer::Back(Box::new(self.history.back()));
            self.tell(&Open::Back, &answer);
        }
        let running = self.running();
        if running != self.told.0 && (running.is_none() || self.told.1 + TELL_EVERY <= tick) {
            self.told = (running, tick);
            self.does.push(Does::Running(running));
        }
        if let Some(until) = self.ending {
            let runs = self.jobs.iter().any(|job| job.stage == Stage::Alive);
            if (!runs || until <= tick) && !std::mem::replace(&mut self.ended, true) {
                self.does.push(Does::End);
            }
        }
    }

    fn start(&mut self, number: u64) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        let Some(order) = job.order.clone() else { return };
        self.changed.insert(number);
        self.does.extend(job.goes(&order).map(Does::Follow));
        if job.administrator {
            job.stage = Stage::Asking;
            let program = job.program;
            self.does.push(Does::Allow { job: number, program, order });
            return;
        }
        let check = (job.check != order.plan.check).then_some(job.check);
        job.stage = Stage::Alive;
        self.does.push(Does::Start { job: number, order });
        if let Some(check) = check {
            self.does.push(Does::Tell { job: number, word: Word::Check(check) });
        }
        self.replaces(number);
    }

    /// Takes the job off the list whose rest the job `number` does.
    fn replaces(&mut self, number: u64) {
        let of = self.jobs.get_mut(number).and_then(|job| job.instead_of.take());
        if let Some(of) = of {
            self.take_off(of);
        }
    }

    /// Writes down what has to go on after a crash, and how far it is.
    fn write_down(&mut self) {
        let tick = self.now.tick;
        let ending = self.ending.is_some();
        for job in self.jobs.iter_mut() {
            let Some(next) = next_note(job) else { continue };
            if job.noted.is_none() && (ending && job.tries <= tick || next <= tick) {
                self.does.extend(write_down(job, tick));
            } else if next <= tick {
                (job.noted, job.far) = (Some(tick), job.progress.clone());
                let note = Note::At(job.progress.clone().unwrap_or_default());
                self.does.push(Does::Note { job: job.doing.id, note });
            }
        }
    }

    /// Takes whether the record of a job is on the disk. What docd knows of
    /// the job itself stays until then, since a job that dies goes on by one
    /// of the two.
    fn recorded(&mut self, number: u64, written: bool) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if !written {
            (job.noted, job.tries) = (None, self.now.tick + TRIES_EVERY);
        } else if matches!(job.stage, Stage::Alive | Stage::CutOff) {
            // It may be long, and is read back when it is needed again.
            (job.order, job.named) = (None, Vec::new());
        }
    }

    fn tell_rows(&mut self) {
        for number in std::mem::take(&mut self.changed) {
            if let Some(job) = self.jobs.get(number).filter(|job| job.shown) {
                let answer = Answer::Row(Box::new(job.row()));
                self.tell(&Open::Jobs, &answer);
            }
        }
    }

    /// What a sign-out would cut off.
    fn running(&self) -> Option<Running> {
        let runs = |job: &&Job| {
            matches!(job.stage, Stage::New | Stage::Alive) && job.shown && !job.stopping
        };
        let left = |job: &&Job| job.progress.as_ref().and_then(|progress| progress.left_s);
        let jobs: Vec<&Job> = self.jobs.iter().filter(runs).collect();
        // The one that takes longest speaks for all.
        let longest = jobs.iter().copied().max_by_key(left)?;
        let progress = longest.progress.clone().unwrap_or_default();
        let (done, of) = match longest.doing.act {
            Act::Copy | Act::Move | Act::Pack(_) | Act::Unpack(_) if progress.bytes_of > 0 => {
                (progress.bytes, progress.bytes_of)
            }
            _ => (progress.done, progress.of),
        };
        let percent = (u128::from(done) * 100).checked_div(u128::from(of));
        Some(Running {
            doing: match longest.doing.act {
                _ if longest.is_back() => allow::Doing::Undoing,
                Act::Copy => allow::Doing::Copying,
                Act::Move => allow::Doing::Moving,
                Act::Delete => allow::Doing::Deleting,
                Act::Empty => allow::Doing::Emptying,
                Act::PutBack => allow::Doing::PuttingBack,
                _ => allow::Doing::Other,
            },
            count: progress.of.max(longest.doing.count),
            left_s: progress.left_s,
            percent: percent.map(|percent| percent.min(100) as u8),
            more: u32::try_from(jobs.len() - 1).unwrap_or(u32::MAX),
        })
    }

    // Answers.

    fn answer(&mut self, conn: Conn, id: u32, answer: Answer) {
        if self.desks.contains_key(&conn)
            && let Some(answer) = self.in_its_words((conn, id), answer)
        {
            self.does.push(Does::Answer { conn, id, answer });
        }
    }

    /// Answers each request that is open as `open`.
    fn tell(&mut self, open: &Open, answer: &Answer) {
        for (&conn, desk) in &self.desks {
            for id in desk.all(open) {
                self.does.push(Does::Answer { conn, id, answer: answer.clone() });
            }
        }
    }

    /// Takes that a request is over, and gives what it was.
    fn close(&mut self, conn: Conn, id: u32) -> Option<Open> {
        self.desks.get_mut(&conn).and_then(|desk| desk.close(id))
    }

    /// Answers a request for the last time.
    fn answer_last(&mut self, asker: Option<(Conn, u32)>, answer: Answer) {
        if let Some((conn, id)) = asker {
            self.answer(conn, id, answer);
            self.close(conn, id);
        }
    }

    // Jobs.

    /// Adds a job that does `order`.
    fn add(&mut self, mut order: Order, is_for: For, asker: Option<(Conn, u32)>) -> u64 {
        self.last += 1;
        let number = self.last;
        if is_for != For::Clear {
            order.plan.mark = self.marks ^ number as u32;
        }
        let doing = match &is_for {
            For::Undo(done) | For::Redo(done) => Doing { id: number, ..done.doing.clone() },
            _ => doing(number, &order),
        };
        let mut job = Job::new(doing, is_for, order, (self.now.wall, self.now.tick));
        let desk = asker.and_then(|(conn, _)| self.desks.get(&conn));
        job.program = desk.map_or(0, Desk::program);
        job.asker = asker;
        self.jobs.add(job);
        number
    }

    /// Has the job `number` in the list from now on.
    fn show(&mut self, number: u64) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if job.shown || !job.is_seen() {
            return;
        }
        job.shown = true;
        let asker = job.asker;
        self.changed.insert(number);
        if let Some((conn, id)) = asker {
            self.answer(conn, id, Answer::Job(number));
        }
    }

    /// Takes a job off the list.
    fn take_off(&mut self, number: u64) -> Option<Job> {
        let job = self.jobs.remove(number)?;
        self.changed.remove(&number);
        self.is_no_move(number);
        if job.shown {
            self.gone = self.gone.max(Some(number));
            self.tell(&Open::Jobs, &Answer::NoRow(number));
        }
        Some(job)
    }

    /// Takes a job off that did nothing, and has undo and redo as before
    /// it. One that was cut off earlier is so again, and stays.
    fn drop_job(&mut self, number: u64) -> Option<Job> {
        let job = self.jobs.get_mut(number)?;
        if job.goes_on {
            job.stage = Stage::CutOff;
            if job.noted.is_some() {
                (job.order, job.steps) = (None, Vec::new());
            }
            self.changed.insert(number);
            return None;
        }
        let mut job = self.take_off(number)?;
        self.does.extend(job.went().map(Does::Follow));
        self.does.extend(job.noted.map(|_| Does::Forget { job: number }));
        let steps = job.order.take().map(|order| Arc::unwrap_or_clone(order).steps);
        let is_for = std::mem::replace(&mut job.is_for, For::New);
        match (is_for, steps) {
            (For::Undo(done), Some(steps)) => self.history.redid(done.with(steps, done.partly)),
            (For::Redo(done), Some(steps)) => self.history.undid(done.with(steps, done.partly)),
            _ => return Some(job),
        }
        self.back_changed = true;
        Some(job)
    }

    fn items(&self, act: Act, items: Vec<Item>) -> Order {
        Order { plan: Plan::new(act, self.person.clone()), items, steps: Vec::new(), client: None }
    }

    fn steps(&self, steps: Vec<Step>, going_on: bool) -> Order {
        let plan = Plan { going_on, ..Plan::new(Act::Undo, self.person.clone()) };
        Order { plan, items: Vec::new(), steps, client: None }
    }

    /// Has every job end, since the person signed out. What is written down
    /// of them stays, so that they can go on the next time.
    fn end(&mut self) {
        if self.ending.is_some() {
            return;
        }
        self.ending = Some(self.now.tick + END_WITHIN);
        for job in self.jobs.iter_mut().filter(|job| job.stopping) {
            // The person ended it themselves.
            let noted = job.noted.take();
            self.does.extend(noted.map(|_| Does::Forget { job: job.doing.id }));
        }
        self.write_down();
        for job in self.jobs.iter_mut().filter(|job| job.stage == Stage::Alive && !job.stopping) {
            job.stopping = true;
            self.does.push(Does::Tell { job: job.doing.id, word: Word::Stop });
        }
    }
}

/// When something is to be written down of a job next. One that waits is as
/// far as it was.
fn next_note(job: &Job) -> Option<Duration> {
    if !job.is_open() || !job.is_seen() || job.stopping {
        return None;
    }
    match job.noted {
        None => Some((job.began.1 + RECORD_AFTER).max(job.tries)),
        Some(noted) => {
            let went_on = job.stage == Stage::Alive && job.progress != job.far;
            went_on.then_some(noted + NOTE_EVERY)
        }
    }
}

/// Writes down all of a job that has no record yet.
fn write_down(job: &mut Job, tick: Duration) -> Vec<Does> {
    let number = job.doing.id;
    let Some(order) = job.order.clone() else { return Vec::new() };
    (job.noted, job.far) = (Some(tick), job.progress.clone());
    let mut does = vec![Does::Record { job: number, record: Box::new(job.record()), order }];
    let named = job.named.iter().cloned();
    let mut notes: Vec<Note> = named.map(|(path, to, sum)| Note::Named { path, to, sum }).collect();
    if !job.steps.is_empty() {
        notes.push(Note::Did(job.steps.clone()));
    }
    does.extend(notes.into_iter().map(|note| Does::Note { job: number, note }));
    does
}
