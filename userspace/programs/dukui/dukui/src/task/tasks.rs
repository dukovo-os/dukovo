// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The runtime's record of its tasks, from spawn to end (section 18.1):
//! when each starts, what its key does to others, how it ends, and what
//! its output becomes.
//!
//! Everything here runs on the UI thread. A task is [`Live`] from its
//! spawn until its result arrives, it is canceled, or its stream ends;
//! then its record, with whatever it still owns, is dropped here. What a
//! task hands back, the runtime takes as [`Delivery`]s, each a command
//! for the task's owner in the task's chain.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::held::Held;
use super::{
    Begin, Event, Inbox, KeyMode, Make, OnEnd, OnProgress, Priority, Progress, Report, Sent,
    TaskEnd, TaskId, TaskRecord, TaskShared, Work,
};
use crate::chain::{Chain, WorkOf};
use crate::command::AnyCommand;
use crate::ids::{Address, StepId};
use crate::key::ElementKey;
use crate::pool::{self, BlockingKind, JobId};
use crate::power::Background;
use crate::recording::batch::Brought;
use crate::runtime::{Chosen, SignedIn};
use crate::stored::store::{FileId, Written};
use crate::subscription::stream::{Flowed, unboxed};
use crate::{DateTime, FileError, Origin, Text, log};

/// The chain a delivery goes on in, or begins.
pub(crate) enum Whose {
    Chain(Arc<Chain>),
    /// The one the runtime gives a sender's command: it knows the marks.
    Sent(Sent),
}

/// A command a task hands its owner, for the runtime to queue.
pub(crate) struct Delivery {
    pub(crate) owner: Address,
    pub(crate) command: Box<dyn AnyCommand>,
    pub(crate) chain: Whose,
    /// The priority the command passes on to the tasks its `run` spawns.
    pub(crate) priority: Option<Priority>,
    /// The undo step the command records into.
    pub(crate) joins: Option<StepId>,
    /// The task whose work the command brings, which may be canceled until
    /// the command runs ([`Tasks::landed`]).
    pub(crate) task: Option<TaskId>,
}

/// What the runtime takes from a change to its tasks.
#[derive(Default)]
pub(crate) struct Outcome {
    pub(crate) deliveries: Vec<Delivery>,
    /// Undo steps a task no longer holds open.
    pub(crate) released: Vec<StepId>,
    /// Owners whose tasks ended with a result that needs no command: their
    /// views are built again.
    pub(crate) refreshed: Vec<Address>,
    /// What tasks ask of the marks a chain met, as `dukui::outbound` does.
    pub(crate) asks: Vec<Ask>,
    /// What the subscriptions' streams told, oldest first.
    pub(crate) flowed: Vec<(TaskId, Flowed)>,
    /// The writes of stored files that ended.
    pub(crate) stored: Vec<(FileId, Result<Written, FileError>)>,
    /// Whether the app's stored files are to be looked at.
    pub(crate) touched: bool,
    /// What the person chose in the desktop's choosers.
    pub(crate) chosen: Vec<Chosen>,
    /// How sign-ins went.
    pub(crate) signed_in: Vec<SignedIn>,
    /// The tasks of clients' calls that the app stopped, each by the chain
    /// of its call, with why, when the app said.
    pub(crate) stopped: Vec<(Arc<Chain>, Option<Text>)>,
    /// What tasks of clients' calls reported of their progress.
    pub(crate) told: Vec<(Arc<Chain>, Report)>,
    /// What tasks brought, for the app's past, while one is kept.
    pub(crate) came: Vec<Came>,
}

/// What a task brought, and which task it is: of those that commands of the
/// ID `spawned` spawned in `owner`, the `nth`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Came {
    pub(crate) owner: Address,
    pub(crate) spawned: &'static str,
    pub(crate) nth: u32,
    pub(crate) brought: Brought,
    /// Which of the [`Outcome::deliveries`] is the command it made.
    pub(crate) delivery: Option<usize>,
}

impl Outcome {
    /// Notes that a task of `chain` ended as `end` says, with none for one
    /// whose owner ended, when that is news to a client: one that gave up
    /// its call knows.
    fn stopped(&mut self, chain: &Arc<Chain>, end: Option<&TaskEnd>) {
        let why = match end {
            Some(TaskEnd::CallerCanceled) => return,
            Some(TaskEnd::Canceled(why)) => Some(why.clone()),
            Some(TaskEnd::Replaced) | None => None,
        };
        if chain.is_waited_for() {
            self.stopped.push((Arc::clone(chain), why));
        }
    }

    /// The tasks stopped from the `from`th on made room for one of `chain`:
    /// work of the same call goes on in it, so nothing of that call stopped.
    fn goes_on(&mut self, from: usize, chain: &Arc<Chain>) {
        self.stopped.extract_if(from.., |(stopped, _)| Arc::ptr_eq(stopped, chain)).for_each(drop);
    }
}

/// Whether the marks `chain` met allow it to use `identifier`, and where
/// the answer goes.
pub(crate) struct Ask {
    pub(crate) chain: Arc<Chain>,
    pub(crate) work: WorkOf,
    pub(crate) identifier: &'static str,
    pub(crate) answer: tokio::sync::oneshot::Sender<Option<crate::chain::Refusal>>,
}

/// Which pool runs a closure task's job.
#[derive(Clone, Copy, Debug)]
enum Pool {
    Cpu,
    Blocking,
}

enum State {
    Waiting(Begin),
    Running { task: Arc<TaskShared>, job: Option<(Pool, JobId)> },
}

/// The command that spawns a task, as the task keeps it.
pub(crate) struct Spawner {
    /// The component or model the command ran in.
    pub(crate) owner: Address,
    pub(crate) chain: Arc<Chain>,
    pub(crate) work: WorkOf,
    /// The priority of the command, the task's own unless it asked for one.
    pub(crate) priority: Priority,
    /// The undo step the commands of the task record into.
    pub(crate) joins: Option<StepId>,
}

/// A task from its spawn to its end.
struct Live {
    owner: Address,
    chain: Arc<Chain>,
    work: WorkOf,
    priority: Priority,
    joins: Option<StepId>,
    key: Option<(ElementKey, KeyMode)>,
    make: Make,
    on_progress: Option<OnProgress>,
    on_end: Option<OnEnd>,
    label: Option<Text>,
    state: State,
    /// Its commands on their way: items and reports handed on, not run yet.
    coming: usize,
    /// How many tasks its owner had before it that commands of the same ID
    /// spawned, while the app's past is kept.
    nth: Option<u32>,
    /// How many items of its stream its owner has had already, from the
    /// recording that was played: they come once more as it starts, and are
    /// passed over.
    had: usize,
}

/// A task whose work is over and whose last commands have not run yet: it
/// may still be canceled, and then they never do.
pub(crate) struct Landing {
    owner: Address,
    chain: Arc<Chain>,
    priority: Priority,
    joins: Option<StepId>,
    key: Option<(ElementKey, KeyMode)>,
    on_end: Option<OnEnd>,
    coming: usize,
}

impl Landing {
    fn has_key(&self, owner: Address, key: &ElementKey) -> bool {
        self.owner == owner && self.key.as_ref().is_some_and(|(its, _)| its == key)
    }

    fn is_latest(&self) -> bool {
        matches!(self.key, Some((_, KeyMode::Latest)))
    }
}

/// The tasks of one owner that share a key.
#[derive(Default)]
struct Keyed {
    running: Option<TaskId>,
    waiting: Option<TaskId>,
}

/// The runtime's tasks.
pub(crate) struct Tasks {
    inbox: Arc<Inbox>,
    live: HashMap<TaskId, Live>,
    landing: HashMap<TaskId, Landing>,
    keys: HashMap<(Address, ElementKey), Keyed>,
    /// Each owner's life, which its senders read.
    lives: HashMap<Address, Arc<AtomicBool>>,
    /// Spawned in this batch's commands: they start after its frame.
    to_start: Vec<TaskId>,
    /// Background tasks that wait for power.
    held: Held,
    /// The time tasks were last started at.
    now: DateTime,
    quitting: bool,
    /// How many tasks the commands of each ID spawned in each owner, while
    /// the app's past is kept.
    spawned: Option<HashMap<(Address, &'static str), u32>>,
    /// While a recording is played: no task runs, and those that would are
    /// here, to start once it was played.
    put_off: Option<Vec<TaskId>>,
}

impl Live {
    /// Whether it waits for power: one that ends by itself, at
    /// `Background`.
    fn spares(&self) -> bool {
        self.priority == Priority::Background
            && matches!(self.make, Make::Once(_))
            && !matches!(self.key, Some((_, KeyMode::Latest)))
    }

    /// What it hands its owner, as the task `id`: `command`, which records
    /// into the step `joins`.
    fn delivery(
        &self,
        id: TaskId,
        command: Box<dyn AnyCommand>,
        joins: Option<StepId>,
    ) -> Delivery {
        Delivery {
            owner: self.owner,
            command,
            chain: Whose::Chain(Arc::clone(&self.chain)),
            priority: Some(self.priority),
            joins,
            task: Some(id),
        }
    }
}

/// A task as the inspector shows it.
pub(crate) struct TaskLook {
    pub(crate) id: TaskId,
    pub(crate) owner: Address,
    /// The command that spawned it.
    pub(crate) command: &'static str,
    pub(crate) priority: Priority,
    /// Who began its chain.
    pub(crate) by: Origin,
    pub(crate) label: Option<Text>,
    /// Its key, as the app's code writes it.
    pub(crate) key: Option<String>,
    /// It has begun; one that has not waits for its turn, its key or
    /// power.
    pub(crate) running: bool,
    /// The pool a closure's job is in.
    pub(crate) pool: Option<&'static str>,
    pub(crate) fraction: Option<f64>,
    pub(crate) said: Option<Text>,
}

impl Tasks {
    /// The tasks that have not ended, the oldest first.
    pub(crate) fn look(&self) -> Vec<TaskLook> {
        let mut tasks: Vec<TaskLook> = self
            .live
            .iter()
            .map(|(id, live)| {
                let (task, job) = match &live.state {
                    State::Waiting(_) => (None, None),
                    State::Running { task, job } => (Some(task), job.as_ref()),
                };
                TaskLook {
                    id: *id,
                    owner: live.owner,
                    command: live.work.id,
                    priority: live.priority,
                    by: live.chain.origin().clone(),
                    label: live.label.clone(),
                    key: live.key.as_ref().map(|(key, _)| format!("{key:?}")),
                    running: task.is_some(),
                    pool: job.map(|(pool, _)| match pool {
                        Pool::Cpu => "cpu",
                        Pool::Blocking => "blocking",
                    }),
                    fraction: task.and_then(|task| task.fraction()),
                    said: task.and_then(|task| task.said()),
                }
            })
            .collect();
        tasks.sort_unstable_by_key(|task| task.id);
        tasks
    }

    pub(crate) fn new() -> Tasks {
        Tasks {
            inbox: Arc::new(Inbox::default()),
            live: HashMap::new(),
            landing: HashMap::new(),
            keys: HashMap::new(),
            lives: HashMap::new(),
            to_start: Vec::new(),
            held: Held::default(),
            now: DateTime::UNIX_EPOCH,
            quitting: false,
            spawned: None,
            put_off: None,
        }
    }

    pub(crate) fn inbox(&self) -> &Arc<Inbox> {
        &self.inbox
    }

    /// `owner`'s life, `true` until it ends.
    pub(crate) fn life(&mut self, owner: Address) -> Arc<AtomicBool> {
        Arc::clone(self.lives.entry(owner).or_insert_with(|| Arc::new(AtomicBool::new(true))))
    }

    fn is_alive(&self, owner: Address) -> bool {
        self.lives.get(&owner).is_some_and(|life| life.load(Ordering::Acquire))
    }

    /// Tasks not yet ended, but for those held to spare power, the
    /// subscriptions' streams that wait for something to come and the tasks
    /// that listen to the system.
    pub(crate) fn len(&self) -> usize {
        let waits = |live: &&Live| match (&live.make, &live.state) {
            (Make::Flow, State::Running { task, .. }) => task.is_idle(),
            (_, State::Running { task, .. }) => task.is_listening(),
            _ => false,
        };
        self.live.len() - self.live.values().filter(waits).count() - self.held.len()
    }

    /// Whether a subscription's stream has something to give that did not
    /// come yet.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn has_waking_streams(&self) -> bool {
        self.live.values().any(|live| match (&live.make, &live.state) {
            (Make::Flow, State::Running { task, .. }) => !task.is_idle(),
            _ => false,
        })
    }

    /// Has background tasks run at `pace` from now on.
    pub(crate) fn pace_background(&mut self, pace: Background) {
        self.held.set_pace(pace);
    }

    /// When a task is held no longer, if one is held.
    pub(crate) fn held_until(&self) -> Option<DateTime> {
        self.held.until(self.background_runs())
    }

    /// Whether a background task that waits for power runs.
    fn background_runs(&self) -> bool {
        let runs = |live: &Live| live.spares() && matches!(live.state, State::Running { .. });
        self.live.values().any(runs)
    }

    /// Takes a task `by` spawned, to start after the batch's frame. A task
    /// it replaces ends now, so that what that one handed back and has not
    /// run yet never runs, in this batch either.
    pub(crate) fn add(&mut self, by: Spawner, task: TaskRecord, out: &mut Outcome) -> TaskId {
        let Spawner { owner, chain, work, priority, joins } = by;
        let TaskRecord { begin, make, key, priority: asked, on_progress, on_end, label, .. } = task;
        if let Some((key, KeyMode::Replacing)) = &key {
            let stopped = out.stopped.len();
            self.end_key(owner, key.clone(), &TaskEnd::Replaced, out);
            out.goes_on(stopped, &chain);
        }
        let priority = task_priority(asked, priority);
        let id = TaskId::new();
        // What a subscription's stream brings is its owner's to tell apart.
        let nth = self.spawned.as_mut().filter(|_| !matches!(make, Make::Flow)).map(|spawned| {
            let count = spawned.entry((owner, work.id)).or_default();
            *count += 1;
            *count - 1
        });
        let state = State::Waiting(begin);
        let live = Live {
            owner,
            chain,
            work,
            priority,
            joins,
            key,
            make,
            on_progress,
            on_end,
            label,
            state,
            coming: 0,
            nth,
            had: 0,
        };
        self.live.insert(id, live);
        self.to_start.push(id);
        id
    }

    /// Starts a task at once, as `start`'s tasks start, beside the first
    /// frame.
    pub(crate) fn start_now(&mut self, id: TaskId, now: DateTime, out: &mut Outcome) {
        self.now = now;
        self.to_start.retain(|waiting| *waiting != id);
        self.begin(id, out);
    }

    /// Starts the tasks spawned in the commands of the batch at `now`, and
    /// the held ones that may start: step 6.
    pub(crate) fn start_spawned(&mut self, now: DateTime, out: &mut Outcome) {
        self.now = now;
        for id in std::mem::take(&mut self.to_start) {
            self.begin(id, out);
        }
        while let Some(id) = self.held.next(now, self.background_runs()) {
            self.run(id);
        }
    }

    /// A task may start: its key decides whether it runs now, waits, or
    /// ends another.
    fn begin(&mut self, id: TaskId, out: &mut Outcome) {
        let Some(live) = self.live.get(&id) else { return };
        let (owner, priority, chain) = (live.owner, live.priority, Arc::clone(&live.chain));
        if let Some((key, mode)) = live.key.clone() {
            let slot = (owner, key);
            let stopped = out.stopped.len();
            match mode {
                KeyMode::Replacing => {
                    let keyed = self.keys.remove(&slot).unwrap_or_default();
                    for earlier in [keyed.running, keyed.waiting].into_iter().flatten() {
                        self.cancel(earlier, Some(TaskEnd::Replaced), out);
                    }
                    out.goes_on(stopped, &chain);
                    self.keys.insert(slot, Keyed { running: Some(id), waiting: None });
                }
                KeyMode::Latest => {
                    let keyed = self.keys.entry(slot).or_default();
                    if let Some(running) = keyed.running {
                        let replaced = keyed.waiting.replace(id);
                        if let Some(replaced) = replaced {
                            self.cancel(replaced, Some(TaskEnd::Replaced), out);
                            out.goes_on(stopped, &chain);
                        }
                        // Nothing waits behind less urgent work.
                        self.raise(running, priority, true);
                        return;
                    }
                    keyed.running = Some(id);
                }
            }
        }
        self.run_or_hold(id);
    }

    /// Starts a task, or has it wait for power.
    fn run_or_hold(&mut self, id: TaskId) {
        if let Some(put_off) = &mut self.put_off {
            put_off.push(id);
            return;
        }
        let spares = self.live.get(&id).is_some_and(Live::spares);
        if spares && !self.held.is_free() {
            self.held.push(id, self.now);
        } else {
            self.run(id);
        }
    }

    /// Hands a task's work to the async runtime or a pool.
    fn run(&mut self, id: TaskId) {
        let quitting = self.quitting;
        let Some(live) = self.live.get_mut(&id) else { return };
        let latest = matches!(live.key, Some((_, KeyMode::Latest)));
        let mut priority = live.priority;
        if latest && quitting {
            priority = priority.min(Priority::UserInitiated);
        }
        let (chain, inbox) = (Arc::clone(&live.chain), Arc::clone(&self.inbox));
        let task = TaskShared::new(id, priority, chain, live.work, inbox);
        let State::Waiting(begin) = std::mem::replace(
            &mut live.state,
            State::Running { task: Arc::clone(&task), job: None },
        ) else {
            return;
        };
        let job = match begin(Progress::new(Arc::clone(&task))) {
            Work::Async(future) => {
                pool::spawn_async(task.watched(future));
                None
            }
            Work::Stream(stream) => {
                pool::spawn_async(task.streamed(stream));
                None
            }
            Work::Compute(work) => {
                let job = pool::pools().cpu.push(priority, (), false, task.job(work));
                Some((Pool::Cpu, job))
            }
            Work::Blocking(work) => {
                // A `.latest` write takes DukUI's reserve, at `Utility` or
                // above, since a raise cannot lift a running job's class.
                let (kind, priority) = if latest {
                    (BlockingKind::LatestWrite, priority.min(Priority::Utility))
                } else {
                    (BlockingKind::App, priority)
                };
                let urgent = latest && quitting;
                let job = pool::pools().blocking.push(priority, kind, urgent, task.job(work));
                Some((Pool::Blocking, job))
            }
        };
        if let State::Running { job: slot, .. } = &mut live.state {
            *slot = job;
        }
    }

    /// Raises a running task's job while it is queued, as more urgent work
    /// waiting on it asks; `urgent` lets a blocking job past the caps.
    fn raise(&self, id: TaskId, priority: Priority, urgent: bool) {
        let Some(Live { state: State::Running { job: Some((pool, job)), .. }, .. }) =
            self.live.get(&id)
        else {
            return;
        };
        match pool {
            Pool::Cpu => pool::pools().cpu.raise(*job, priority, false),
            Pool::Blocking => pool::pools().blocking.raise(*job, priority, urgent),
        };
    }

    /// Cancels the tasks of `owner` with `key`, for `reason` or DukUI's own.
    pub(crate) fn cancel_key(
        &mut self,
        owner: Address,
        key: ElementKey,
        reason: Option<Text>,
        out: &mut Outcome,
    ) {
        let reason = reason.unwrap_or_else(|| Text::message("dukui-task-stopped"));
        self.end_key(owner, key, &TaskEnd::Canceled(reason), out);
    }

    /// Ends the tasks of `owner` with `key` as `end` says: those running or
    /// waiting behind them, those spawned in this batch, which have not
    /// begun, and those whose results have not run yet.
    fn end_key(&mut self, owner: Address, key: ElementKey, end: &TaskEnd, out: &mut Outcome) {
        let not_begun = self.to_start.iter().copied().filter(|id| {
            self.live.get(id).is_some_and(|live| {
                live.owner == owner && live.key.as_ref().is_some_and(|(its, _)| *its == key)
            })
        });
        let mut ids: Vec<TaskId> = not_begun.collect();
        let slot = (owner, key);
        if let Some(keyed) = self.keys.remove(&slot) {
            ids.extend([keyed.running, keyed.waiting].into_iter().flatten());
        }
        for id in ids {
            self.cancel(id, Some(end.clone()), out);
        }
        self.cancel_landing(|landing| landing.has_key(owner, &slot.1), end, out);
    }

    /// Cancels the tasks whose work is over that `which` names, as `end`
    /// says: their owners hear it, and what they handed back never runs.
    fn cancel_landing(
        &mut self,
        which: impl Fn(&Landing) -> bool,
        end: &TaskEnd,
        out: &mut Outcome,
    ) {
        let canceled: Vec<Landing> = self
            .landing
            .extract_if(|_, landing| which(landing))
            .map(|(_, landing)| landing)
            .collect();
        for landing in canceled {
            out.stopped(&landing.chain, Some(end));
            if let Some(on_end) = landing.on_end
                && self.is_alive(landing.owner)
            {
                out.deliveries.push(Delivery {
                    owner: landing.owner,
                    command: landing.chain.making(|| on_end(end.clone())),
                    chain: Whose::Chain(landing.chain),
                    priority: Some(landing.priority),
                    joins: None,
                    task: None,
                });
            }
            out.released.extend(landing.joins);
        }
    }

    /// A command that `task` handed back is about to run. Returns false
    /// when the task was canceled since, and then the command must not.
    /// `last` gets what is known of a task whose last command it is, for
    /// [`Tasks::hold_back`].
    pub(crate) fn landed(&mut self, task: TaskId, last: &mut Option<Landing>) -> bool {
        if let Some(live) = self.live.get_mut(&task) {
            live.coming -= 1;
            return true;
        }
        let Some(landing) = self.landing.get_mut(&task) else { return false };
        landing.coming -= 1;
        if landing.coming == 0 {
            *last = self.landing.remove(&task);
        }
        true
    }

    /// The command of `task` that was about to run waits for the person
    /// instead: a cancel stops it until it runs. `last` is what
    /// [`Tasks::landed`] gave with it, and its undo step is held open for
    /// the command itself from here on.
    pub(crate) fn hold_back(&mut self, task: TaskId, last: Option<Landing>) {
        if let Some(live) = self.live.get_mut(&task) {
            live.coming += 1;
        } else if let Some(landing) = self.landing.get_mut(&task) {
            landing.coming += 1;
        } else if let Some(last) = last {
            self.landing.insert(task, Landing { coming: 1, joins: None, ..last });
        }
    }

    /// Whether a command that `task` handed back may run still.
    pub(crate) fn is_coming(&self, task: TaskId) -> bool {
        self.live.contains_key(&task) || self.landing.contains_key(&task)
    }

    /// Ends the task `id`, a subscription's stream, which nothing asks for
    /// now.
    pub(crate) fn stop(&mut self, id: TaskId, out: &mut Outcome) {
        self.cancel(id, None, out);
    }

    /// Ends a task without its result, telling its owner through its
    /// `on_end` maker when `end` says why. What it still owns is dropped
    /// here; a job already running is told and its output dropped when it
    /// comes.
    fn cancel(&mut self, id: TaskId, end: Option<TaskEnd>, out: &mut Outcome) {
        let Some(live) = self.live.remove(&id) else { return };
        out.stopped(&live.chain, end.as_ref());
        if let State::Running { task, .. } = &live.state {
            task.cancel();
        }
        self.held.forget(id);
        self.forget_key(&live, id);
        if let (Some(end), Some(on_end)) = (end, live.on_end)
            && self.is_alive(live.owner)
        {
            out.deliveries.push(Delivery {
                owner: live.owner,
                command: live.chain.making(|| on_end(end)),
                chain: Whose::Chain(live.chain),
                priority: Some(live.priority),
                joins: None,
                task: None,
            });
        }
        out.released.extend(live.joins);
    }

    /// A task with a key ended: the next one waiting with its `.latest`
    /// key starts.
    fn forget_key(&mut self, live: &Live, id: TaskId) {
        let Some((key, _)) = &live.key else { return };
        let slot = (live.owner, key.clone());
        let Some(keyed) = self.keys.get_mut(&slot) else { return };
        if keyed.waiting == Some(id) {
            keyed.waiting = None;
        }
        if keyed.running == Some(id) {
            keyed.running = keyed.waiting.take();
            match (keyed.running, &mut self.put_off) {
                (Some(next), Some(put_off)) => put_off.push(next),
                (Some(next), None) => self.run(next),
                (None, _) => {}
            }
        }
        if self
            .keys
            .get(&slot)
            .is_some_and(|keyed| keyed.running.is_none() && keyed.waiting.is_none())
        {
            self.keys.remove(&slot);
        }
    }

    /// `owner` ended: its tasks end with it, but `.latest` ones, whose
    /// writes still finish; nothing they send reaches it.
    pub(crate) fn owner_ended(&mut self, owner: Address, out: &mut Outcome) {
        if let Some(life) = self.lives.remove(&owner) {
            life.store(false, Ordering::Release);
        }
        if let Some(spawned) = &mut self.spawned {
            spawned.retain(|(its, _), _| *its != owner);
        }
        let ending: Vec<TaskId> = self
            .live
            .iter()
            .filter(|(_, live)| {
                live.owner == owner && !matches!(live.key, Some((_, KeyMode::Latest)))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ending {
            self.cancel(id, None, out);
        }
        self.forget_landing(|landing| landing.owner == owner, out);
    }

    /// Drops the tasks whose work is over that `which` names, but `.latest`
    /// ones, with no word to their owners.
    fn forget_landing(&mut self, which: impl Fn(&Landing) -> bool, out: &mut Outcome) {
        let forgotten =
            self.landing.extract_if(|_, landing| which(landing) && !landing.is_latest());
        for (_, landing) in forgotten {
            out.stopped(&landing.chain, None);
            out.released.extend(landing.joins);
        }
    }

    /// Whether a task of `chain`, a client's call's, has yet to end, with
    /// what it handed back.
    pub(crate) fn work_for(&self, chain: &Arc<Chain>) -> bool {
        self.live.values().any(|live| Arc::ptr_eq(&live.chain, chain))
            || self.landing.values().any(|landing| Arc::ptr_eq(&landing.chain, chain))
    }

    /// The person stopped the client whose call `chain` is of, which its
    /// running tasks see in [`Progress::is_held`](super::Progress::is_held).
    pub(crate) fn hold(&self, chain: &Arc<Chain>) {
        for live in self.live.values().filter(|live| Arc::ptr_eq(&live.chain, chain)) {
            if let State::Running { task, .. } = &live.state {
                task.hold();
            }
        }
    }

    /// The client gave up the call of `chain`: its tasks end, and their
    /// owners hear it, but `.latest` ones, whose writes keep what the call
    /// changed already.
    pub(crate) fn give_up(&mut self, chain: &Arc<Chain>, out: &mut Outcome) {
        let ending: Vec<TaskId> = self
            .live
            .iter()
            .filter(|(_, live)| {
                Arc::ptr_eq(&live.chain, chain) && !matches!(live.key, Some((_, KeyMode::Latest)))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ending {
            self.cancel(id, Some(TaskEnd::CallerCanceled), out);
        }
        let of_call =
            |landing: &Landing| Arc::ptr_eq(&landing.chain, chain) && !landing.is_latest();
        self.cancel_landing(of_call, &TaskEnd::CallerCanceled, out);
    }

    /// The app quits: every task ends but `.latest` ones, which run at
    /// once past the caps, since the app waits for them (section 7.6).
    pub(crate) fn quit(&mut self, out: &mut Outcome) {
        self.quitting = true;
        let (latest, ending): (Vec<TaskId>, Vec<TaskId>) = self
            .live
            .keys()
            .copied()
            .partition(|id| matches!(self.live[id].key, Some((_, KeyMode::Latest))));
        for id in ending {
            self.cancel(id, None, out);
        }
        self.forget_landing(|_| true, out);
        for id in latest {
            self.raise(id, Priority::UserInitiated, true);
        }
    }

    /// The `.latest` writes not yet done, running or waiting behind one:
    /// what an app waits for before it ends (section 18.1). Each with the
    /// command that spawned it and the words it is named by.
    pub(crate) fn writes(&self) -> impl Iterator<Item = (&'static str, Option<Text>)> + '_ {
        let writes = |live: &&Live| matches!(live.key, Some((_, KeyMode::Latest)));
        self.live.values().filter(writes).map(|live| {
            let said = match &live.state {
                State::Running { task, .. } => task.said(),
                State::Waiting(_) => None,
            };
            (live.work.id, said.or_else(|| live.label.clone()))
        })
    }

    /// Cancels every `.latest` write, as the person says to stop waiting:
    /// a blocking closure sees it through `is_canceled` and is left behind.
    pub(crate) fn stop_writes(&mut self) {
        for (_, live) in
            self.live.extract_if(|_, live| matches!(live.key, Some((_, KeyMode::Latest))))
        {
            if let State::Running { task, .. } = &live.state {
                task.cancel();
            }
        }
        self.keys.clear();
    }

    /// Takes what came back: outputs become their owners' commands,
    /// reports become `.on_progress` commands, senders' commands are
    /// queued, and what canceled tasks still owned is dropped.
    ///
    /// # Panics
    ///
    /// Again with a task's panic, which ends the app as a panic in `run`
    /// does.
    pub(crate) fn arrived(&mut self, out: &mut Outcome) {
        for event in self.inbox.take() {
            match event {
                Event::Finished { task, output } => self.finished(task, output, out),
                Event::Item { task, item } => self.item(task, item, out),
                Event::Ended { task } => {
                    let Some(live) = self.live.remove(&task) else { continue };
                    if matches!(live.make, Make::Flow) {
                        out.flowed.push((task, Flowed::Ended));
                    }
                    came(&live, Brought::End, None, out);
                    self.stream_ended(task, live, out);
                }
                Event::Reported { task } => self.reported(task, out),
                Event::Panicked(panic) => std::panic::resume_unwind(panic),
                Event::Leftover(owned) => drop(owned),
                Event::Sent { owner, command, sent } => {
                    if !self.is_alive(owner) {
                        continue;
                    }
                    out.deliveries.push(Delivery {
                        owner,
                        command,
                        chain: Whose::Sent(sent),
                        priority: None,
                        joins: None,
                        task: None,
                    });
                }
                Event::MayUse { chain, work, identifier, answer } => {
                    out.asks.push(Ask { chain, work, identifier, answer });
                }
                Event::Stored { file, written } => out.stored.push((file, written)),
                Event::StoredTouched => out.touched = true,
                Event::Chosen(chosen) => out.chosen.push(chosen),
                Event::SignedIn(signed_in) => out.signed_in.push(signed_in),
            }
        }
    }

    /// A task's work ended with `output`: its result command, when its
    /// owner still lives.
    fn finished(&mut self, task: TaskId, output: Box<dyn Any + Send>, out: &mut Outcome) {
        let Some(mut live) = self.live.remove(&task) else { return };
        self.forget_key(&live, task);
        let made = match std::mem::replace(&mut live.make, Make::Made) {
            Make::Once(make) if self.is_alive(live.owner) => {
                let command = live.chain.making(|| make(output));
                if command.is_none() {
                    out.refreshed.push(live.owner);
                }
                command
            }
            _ => None,
        };
        came(&live, Brought::Result, made.is_some().then_some(out.deliveries.len()), out);
        self.has_result(task, live, made, out);
    }

    /// The task `task`, whose work is over, hands its owner `made`.
    fn has_result(
        &mut self,
        task: TaskId,
        mut live: Live,
        made: Option<Box<dyn AnyCommand>>,
        out: &mut Outcome,
    ) {
        match made {
            Some(command) => {
                live.coming += 1;
                let joins = live.joins;
                out.deliveries.push(live.delivery(task, command, joins));
            }
            None => out.released.extend(live.joins.take()),
        }
        self.land(task, live);
    }

    /// The stream of the task `task` came to its end.
    fn stream_ended(&mut self, task: TaskId, mut live: Live, out: &mut Outcome) {
        self.forget_key(&live, task);
        out.released.extend(live.joins.take());
        self.land(task, live);
    }

    /// `live`'s work is over: it may be canceled until its last command has
    /// run.
    fn land(&mut self, id: TaskId, live: Live) {
        if live.coming == 0 {
            return;
        }
        let Live { owner, chain, priority, joins, key, on_end, coming, .. } = live;
        self.landing.insert(id, Landing { owner, chain, priority, joins, key, on_end, coming });
    }

    /// A stream's item: its item command, when its owner still lives.
    fn item(&mut self, task: TaskId, item: Box<dyn Any + Send>, out: &mut Outcome) {
        let Some(owner) = self.live.get(&task).map(|live| live.owner) else { return };
        let alive = self.is_alive(owner);
        let Some(live) = self.live.get_mut(&task) else { return };
        if let State::Running { task: shared, .. } = &live.state {
            shared.item_taken();
        }
        if !alive {
            return;
        }
        if live.had > 0 {
            live.had -= 1;
            return;
        }
        match &mut live.make {
            Make::Each(make) => {
                live.coming += 1;
                let command = live.chain.making(|| make(item));
                came(live, Brought::Item, Some(out.deliveries.len()), out);
                out.deliveries.push(live.delivery(task, command, None));
            }
            Make::Flow => out.flowed.push((task, unboxed(item))),
            Make::Once(_) | Make::Made => {}
        }
    }

    fn reported(&mut self, task: TaskId, out: &mut Outcome) {
        let Some(owner) = self.live.get(&task).map(|live| live.owner) else { return };
        let alive = self.is_alive(owner);
        let Some(live) = self.live.get_mut(&task) else { return };
        let State::Running { task: shared, .. } = &live.state else { return };
        let Some(report) = shared.take_report() else { return };
        if live.chain.is_waited_for() {
            out.told.push((Arc::clone(&live.chain), report.clone()));
        }
        if let Some(make) = &mut live.on_progress
            && alive
        {
            live.coming += 1;
            let command = live.chain.making(|| make(report));
            came(live, Brought::Report, Some(out.deliveries.len()), out);
            out.deliveries.push(live.delivery(task, command, None));
        }
    }

    // A recording that is played.

    /// Counts the tasks each command spawns from now on, by which the app's
    /// past names them.
    pub(crate) fn count_spawned(&mut self) {
        self.spawned = Some(HashMap::new());
    }

    /// Runs no task from now on, until [`Tasks::start_put_off`].
    pub(crate) fn put_off(&mut self) {
        self.put_off = Some(Vec::new());
    }

    /// Starts the tasks that were put off and have not ended since.
    pub(crate) fn start_put_off(&mut self, now: DateTime) {
        self.now = now;
        for id in self.put_off.take().unwrap_or_default() {
            self.run_or_hold(id);
        }
    }

    /// Has a task bring what it `brought` as the recording was made, with
    /// `command` for its owner: the one that is named by its owner, the ID
    /// of the commands that spawned it, and its number among those (see
    /// [`Came`]). Returns false when there is no such task.
    pub(crate) fn brings(
        &mut self,
        (owner, spawned, nth): (Address, &str, u32),
        brought: Brought,
        command: Option<Box<dyn AnyCommand>>,
        out: &mut Outcome,
    ) -> bool {
        let is_it =
            |live: &Live| live.owner == owner && live.work.id == spawned && live.nth == Some(nth);
        let Some(task) = self.live.iter().find(|(_, live)| is_it(live)).map(|(id, _)| *id) else {
            return false;
        };
        match (brought, command) {
            (Brought::Result, command) => {
                let Some(live) = self.live.remove(&task) else { return false };
                self.forget_key(&live, task);
                if command.is_none() {
                    out.refreshed.push(live.owner);
                }
                self.has_result(task, live, command, out);
            }
            (Brought::End, _) => {
                let Some(live) = self.live.remove(&task) else { return false };
                self.stream_ended(task, live, out);
            }
            (Brought::Item | Brought::Report, Some(command)) => {
                let Some(live) = self.live.get_mut(&task) else { return false };
                live.coming += 1;
                live.had += usize::from(brought == Brought::Item);
                out.deliveries.push(live.delivery(task, command, None));
            }
            (Brought::Item | Brought::Report, None) => {}
        }
        true
    }
}

/// Notes that the task `live` brought `brought`, for the app's past.
fn came(live: &Live, brought: Brought, delivery: Option<usize>, out: &mut Outcome) {
    if let Some(nth) = live.nth {
        let (owner, spawned) = (live.owner, live.work.id);
        out.came.push(Came { owner, spawned, nth, brought, delivery });
    }
}

/// One task call of a command: a spawn or a cancel.
pub(crate) enum Asked {
    Spawn(TaskRecord),
    Cancel(ElementKey, Option<Text>),
}

/// A command's spawns and cancels in the order it made them, so a cancel
/// reaches the tasks spawned before it and none spawned after.
pub(crate) fn in_order(
    tasks: Vec<TaskRecord>,
    cancels: Vec<(usize, ElementKey, Option<Text>)>,
) -> Vec<Asked> {
    let mut asked = Vec::with_capacity(tasks.len() + cancels.len());
    let mut cancels = cancels.into_iter().peekable();
    for (index, task) in tasks.into_iter().enumerate() {
        while let Some((_, key, reason)) = cancels.next_if(|(spawned, ..)| *spawned <= index) {
            asked.push(Asked::Cancel(key, reason));
        }
        asked.push(Asked::Spawn(task));
    }
    asked.extend(cancels.map(|(_, key, reason)| Asked::Cancel(key, reason)));
    asked
}

/// The priority a task runs at: the one it asked for, or else `chain`'s.
/// `Interactive` is DukUI's own, so a task that asks for it runs as
/// `UserInitiated` (section 18.1).
pub(crate) fn task_priority(asked: Option<Priority>, chain: Priority) -> Priority {
    match asked {
        Some(Priority::Interactive) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                log::debug(format_args!(
                    "a task asked for Priority::Interactive, which is DukUI's own; it runs as \
                     UserInitiated"
                ));
            }
            Priority::UserInitiated
        }
        Some(asked) => asked,
        None => chain,
    }
}

/// The priority a chain gives the tasks its commands spawn: a person's,
/// a script's, a client's or a page's work is waited on; the app's own,
/// from `start`, subscriptions, timers and `run_apart`, is not (section
/// 18.1).
pub(crate) fn chain_priority(chain: &Chain) -> Priority {
    if *chain.origin() == Origin::App { Priority::Utility } else { Priority::UserInitiated }
}
