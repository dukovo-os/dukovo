// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One pool's queues, threads and caps. The CPU pool and the blocking
//! pool are each an [`Engine`] with their own [`Rules`].
//!
//! Everything a decision reads sits under one lock: the queues (one for
//! each priority), what runs, and each class's threads (alive, waiting,
//! woken and not yet up, asked of the keeper and not yet made). A job is
//! taken only under the lock and only when the pool's rules admit it, so a
//! cap is never passed. A thread waits only under the lock, after finding
//! nothing it may take, and every change that may let a job start (a job
//! queued or raised, a job's end, a new CPU count) wakes or asks for as
//! many threads as there are jobs that may start, so no job that may start
//! is left waiting with no thread coming for it. When a pool misbehaves,
//! [`Engine::dispatch`] and [`Engine::work`] are where to look.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::keeper::Keeper;
use super::{Class, Role};
use crate::Priority;
use crate::log;

/// A job a pool runs.
pub(crate) type Job = Box<dyn FnOnce() + Send>;

/// A job's number in its pool, by which it can be raised while queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct JobId(u64);

/// What a pool lets run at once.
pub(crate) trait Rules: Clone + Send + 'static {
    /// What the rules tell jobs apart by.
    type Kind: Send + 'static;

    /// Whether a job of `kind` at `priority` may start beside the jobs
    /// running.
    fn admits(&self, kind: &Self::Kind, priority: Priority) -> bool;

    /// Whether any job at `priority` might start: `false` lets a scan of
    /// a long queue stop early.
    fn open(&self, priority: Priority) -> bool;

    /// Counts a job that starts.
    fn started(&mut self, kind: &Self::Kind, priority: Priority);

    /// Counts a job that ended.
    fn ended(&mut self, kind: &Self::Kind, priority: Priority);

    /// The most threads each class keeps.
    fn threads(&self) -> usize;
}

struct Entry<K> {
    id: JobId,
    priority: Priority,
    /// Something more urgent waits on it: it starts past the caps, and is
    /// not counted against them.
    urgent: bool,
    kind: K,
    job: Job,
}

/// One class's threads.
#[derive(Clone, Copy, Debug, Default)]
struct Threads {
    alive: usize,
    waiting: usize,
    /// Wakes given to waiting threads and not yet taken; never more than
    /// `waiting`.
    woken: usize,
    making: usize,
}

struct State<R: Rules> {
    rules: R,
    queues: [VecDeque<Entry<R::Kind>>; 4],
    urgent_queued: usize,
    classes: [Threads; 3],
    running: usize,
    next: u64,
}

/// A pool: its queues, its threads and its rules.
pub(crate) struct Engine<R: Rules> {
    role: Role,
    /// A thread waiting this long for a job ends; `None` keeps it.
    idle_end: Option<Duration>,
    /// The keeper is told when the pool starts its first job after none.
    watched: bool,
    state: Mutex<State<R>>,
    wake: [Condvar; 3],
    keeper: Keeper,
}

impl<R: Rules> Engine<R> {
    pub(crate) fn new(
        role: Role,
        idle_end: Option<Duration>,
        watched: bool,
        rules: R,
        keeper: Keeper,
    ) -> Arc<Engine<R>> {
        Arc::new(Engine {
            role,
            idle_end,
            watched,
            state: Mutex::new(State {
                rules,
                queues: Default::default(),
                urgent_queued: 0,
                classes: [Threads::default(); 3],
                running: 0,
                next: 0,
            }),
            wake: [Condvar::new(), Condvar::new(), Condvar::new()],
            keeper,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State<R>> {
        // No job runs under the lock, and nothing under it panics.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `job` at `priority`; `urgent` lets it start past the caps.
    pub(crate) fn push(
        self: &Arc<Self>,
        priority: Priority,
        kind: R::Kind,
        urgent: bool,
        job: Job,
    ) -> JobId {
        let mut state = self.lock();
        let id = JobId(state.next);
        state.next += 1;
        state.urgent_queued += usize::from(urgent);
        state.queues[priority.index()].push_back(Entry { id, priority, urgent, kind, job });
        self.dispatch(&mut state);
        id
    }

    /// Raises a job still queued: to `priority` if that is more urgent,
    /// and past the caps if `urgent`. A job already running keeps its
    /// thread's class, since no thread may raise its own (ADR 0074).
    /// Returns whether the job was still queued.
    pub(crate) fn raise(self: &Arc<Self>, id: JobId, priority: Priority, urgent: bool) -> bool {
        let mut state = self.lock();
        let found = state.queues.iter().enumerate().find_map(|(queue, entries)| {
            entries.iter().position(|entry| entry.id == id).map(|at| (queue, at))
        });
        let Some((queue, at)) = found else { return false };
        let Some(mut entry) = state.queues[queue].remove(at) else { return false };
        if urgent && !entry.urgent {
            entry.urgent = true;
            state.urgent_queued += 1;
        }
        entry.priority = entry.priority.min(priority);
        state.queues[entry.priority.index()].push_back(entry);
        self.dispatch(&mut state);
        true
    }

    /// Changes the rules, as a new CPU count does, and lets the threads
    /// see it: ones above the new count end, and jobs the change admits
    /// start.
    pub(crate) fn update(self: &Arc<Self>, change: impl FnOnce(&mut R)) {
        let mut state = self.lock();
        change(&mut state.rules);
        self.dispatch(&mut state);
        for wake in &self.wake {
            wake.notify_all();
        }
    }

    /// Reads the rules.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&R) -> T) -> T {
        read(&self.lock().rules)
    }

    /// Jobs running.
    pub(crate) fn running(&self) -> usize {
        self.lock().running
    }

    /// Wakes or asks for a thread for each job that may start, beyond the
    /// threads already woken or being made for its class.
    fn dispatch(self: &Arc<Self>, state: &mut State<R>) {
        // The jobs that may start together: counted on a copy of the
        // rules, in the order the threads would take them, so classes
        // that share a cap share it here too.
        let mut rules = state.rules.clone();
        for class in Class::ALL {
            let mut may_start = 0;
            let threads = state.classes[class.index()];
            // No more can start than there are threads to take them.
            let most = threads.waiting
                + threads.making
                + rules.threads().saturating_sub(threads.alive + threads.making);
            for &priority in class.priorities() {
                for entry in &state.queues[priority.index()] {
                    if may_start >= most || (state.urgent_queued == 0 && !rules.open(priority)) {
                        break;
                    }
                    if entry.urgent {
                        may_start += 1;
                    } else if rules.admits(&entry.kind, priority) {
                        rules.started(&entry.kind, priority);
                        may_start += 1;
                    }
                }
            }
            let threads = &mut state.classes[class.index()];
            let mut needed = may_start.saturating_sub(threads.woken + threads.making);
            let wake = needed.min(threads.waiting - threads.woken);
            threads.woken += wake;
            needed -= wake;
            for _ in 0..wake {
                self.wake[class.index()].notify_one();
            }
            let room = state.rules.threads().saturating_sub(threads.alive + threads.making);
            let make = needed.min(room);
            threads.making += make;
            for _ in 0..make {
                let engine = Arc::clone(self);
                let failed = Arc::clone(self);
                self.keeper.make(
                    format!("dukui {} {}", self.role.name(), class.name()),
                    Box::new(move || engine.work(class)),
                    Box::new(move || failed.lock().classes[class.index()].making -= 1),
                );
            }
        }
    }

    /// A pool thread's life: it takes its class once, then runs the jobs
    /// its class may take, waiting between them.
    fn work(self: Arc<Self>, class: Class) {
        class.enter();
        let mut state = self.lock();
        let threads = &mut state.classes[class.index()];
        threads.making -= 1;
        threads.alive += 1;
        loop {
            if let Some(entry) = state.take(class) {
                let Entry { priority, urgent, kind, job, .. } = entry;
                if urgent {
                    state.urgent_queued -= 1;
                } else {
                    state.rules.started(&kind, priority);
                }
                state.running += 1;
                let first = state.running == 1;
                drop(state);
                if first && self.watched {
                    self.keeper.watch();
                }
                self.run(priority, job);
                state = self.lock();
                state.running -= 1;
                if !urgent {
                    state.rules.ended(&kind, priority);
                }
                continue;
            }
            // Nothing this thread may take; what the end of its last job
            // lets start in another class starts now.
            self.dispatch(&mut state);
            let limit = state.rules.threads();
            let threads = &mut state.classes[class.index()];
            if threads.alive > limit {
                threads.alive -= 1;
                return;
            }
            threads.waiting += 1;
            let deadline = self.idle_end.map(|idle_end| Instant::now() + idle_end);
            loop {
                let threads = &mut state.classes[class.index()];
                if threads.woken > 0 {
                    threads.woken -= 1;
                    threads.waiting -= 1;
                    break;
                }
                let wake = &self.wake[class.index()];
                match deadline {
                    None => state = wake.wait(state).unwrap_or_else(PoisonError::into_inner),
                    Some(deadline) => {
                        let now = Instant::now();
                        if now >= deadline {
                            threads.waiting -= 1;
                            threads.alive -= 1;
                            return;
                        }
                        state = wake
                            .wait_timeout(state, deadline - now)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0;
                    }
                }
                let limit = state.rules.threads();
                let threads = &mut state.classes[class.index()];
                if threads.alive > limit && threads.woken == 0 {
                    threads.waiting -= 1;
                    threads.alive -= 1;
                    return;
                }
            }
        }
    }

    /// Runs one job, as the pool's thread at `priority`.
    fn run(&self, priority: Priority, job: Job) {
        let started = Instant::now();
        let cpu_before = super::thread_cpu();
        let outcome =
            super::with_role(self.role, priority, || panic::catch_unwind(AssertUnwindSafe(job)));
        if outcome.is_err() {
            // Tasks and loops catch their own panics and pass them on; a
            // panic here is DukUI's.
            log::info(format_args!("a job of the {} pool panicked", self.role.name()));
        }
        if let (Some(before), Some(after)) = (cpu_before, super::thread_cpu()) {
            let (wall, cpu) = (started.elapsed(), after.saturating_sub(before));
            self.note_time(wall, cpu);
        }
    }

    /// The debug lines of section 38.3: work in the wrong pool.
    fn note_time(&self, wall: Duration, cpu: Duration) {
        const LONG: Duration = Duration::from_millis(50);
        match self.role {
            Role::Blocking if cpu > LONG && cpu * 10 >= wall * 9 => log::debug(format_args!(
                "a blocking job computed for {} ms without waiting; work that computes belongs \
                 in spawn_compute",
                cpu.as_millis()
            )),
            Role::Cpu if wall.saturating_sub(cpu) > LONG => log::debug(format_args!(
                "a job of the CPU pool waited in the kernel for {} ms; work that waits belongs \
                 in spawn_blocking",
                wall.saturating_sub(cpu).as_millis()
            )),
            _ => {}
        }
    }
}

impl<R: Rules> State<R> {
    /// The most urgent job `class` may take now.
    fn take(&mut self, class: Class) -> Option<Entry<R::Kind>> {
        for &priority in class.priorities() {
            if self.urgent_queued == 0 && !self.rules.open(priority) {
                continue;
            }
            let queue = &mut self.queues[priority.index()];
            let rules = &self.rules;
            if let Some(at) =
                queue.iter().position(|entry| entry.urgent || rules.admits(&entry.kind, priority))
            {
                return queue.remove(at);
            }
        }
        None
    }
}
