//! A prototype of DukUI's CPU pool (section 38.2): one worker for each
//! CPU the process may use, a queue for each priority on
//! `crossbeam-deque`, the most urgent job first, a class change only when
//! a worker's next job's priority differs, and a size that follows the
//! CPU set, read again on a timer because nothing tells a program that it
//! changed (fact 23).
//!
//! A frame's pieces and a loop's pieces are not queued one by one: they
//! sit behind one shared counter ([`Loop`]) that the thread waiting for
//! them claims from too, and the pool is handed only "help this loop"
//! jobs. So the waiter never waits for a piece that is not its own, and a
//! piece is never stolen into another loop's wait.
//!
//! A pool may also keep a reserve of workers that run only `Interactive`
//! and `UserInitiated` jobs, and only while fewer of those run than the
//! process has CPUs. A job is never preempted by the pool, so without the
//! reserve an urgent job waits for the next worker to finish whatever it
//! runs, up to a whole `Background` job; with it, the urgent job starts at
//! once on a thread of its own and the scheduler's classes take the CPU
//! from the `Background` job, which is what the `frame` and `queue-order`
//! rows compare. The prototype keeps
//! the per-priority injectors and leaves out per-worker deques: with
//! loops cut by a counter, nothing it runs spawns from a worker.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_deque::{Injector, Steal};

use crate::class::{PRIORITIES, Priority, Tracker};
use crate::os;

/// A job: a whole task, or a worker's help with one loop.
pub type Job = Box<dyn FnOnce() + Send>;

/// How the pool treats the scheduler.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Classes {
    /// Each worker takes its job's class (section 38.3).
    Follow,
    /// Every worker stays in the class it started in, as a pool without
    /// priorities does.
    Ignore,
}

/// The pool.
pub struct Pool {
    shared: Arc<Shared>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    monitor: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Tokens {
    any: usize,
    urgent: usize,
}

struct Shared {
    queues: [Injector<Job>; 4],
    classes: Classes,
    /// Wake tokens: each job queued adds one, and a worker with nothing
    /// to do sleeps while there are none, so a job queued while it looks
    /// is never missed. Urgent jobs add one for the reserve as well.
    tokens: Mutex<Tokens>,
    work: Condvar,
    urgent: Condvar,
    /// `Interactive` and `UserInitiated` jobs running now, which the
    /// reserve keeps below the allowed count.
    urgent_running: AtomicUsize,
    /// Workers whose index is at or past the allowed count wait here.
    resize: Condvar,
    /// How many workers may run jobs: the CPUs the process may use.
    allowed: AtomicUsize,
    started: AtomicUsize,
    /// Jobs running now, and the most ever seen at once since the last
    /// reset; checked against `allowed`.
    running: AtomicUsize,
    most_running: AtomicUsize,
    /// Worker thread numbers, for the row that narrows their CPUs.
    threads: Mutex<Vec<u64>>,
    stop: AtomicBool,
    /// Nanoseconds after `epoch` at which the monitor last changed
    /// `allowed`.
    resized_at: AtomicU64,
    epoch: Instant,
    changes: AtomicU64,
    refused: AtomicU64,
    first_refusal: Mutex<Option<String>>,
}

impl Pool {
    /// A pool of one worker for each CPU of the calling thread's CPU set,
    /// and `reserve` workers for urgent jobs (see the module's comment).
    pub fn new(classes: Classes, reserve: usize) -> Arc<Pool> {
        let size = os::affinity(0).map_or(1, |cpus| cpus.len().max(1));
        let shared = Arc::new(Shared {
            queues: [Injector::new(), Injector::new(), Injector::new(), Injector::new()],
            classes,
            tokens: Mutex::new(Tokens::default()),
            work: Condvar::new(),
            urgent: Condvar::new(),
            urgent_running: AtomicUsize::new(0),
            resize: Condvar::new(),
            allowed: AtomicUsize::new(size),
            started: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
            most_running: AtomicUsize::new(0),
            threads: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            resized_at: AtomicU64::new(0),
            epoch: Instant::now(),
            changes: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            first_refusal: Mutex::new(None),
        });
        let pool = Arc::new(Pool {
            shared,
            workers: Mutex::new(Vec::new()),
            monitor: Mutex::new(None),
        });
        pool.start_workers(size);
        let mut workers = pool.workers.lock().expect("pool lock");
        for _ in 0..reserve {
            let shared = Arc::clone(&pool.shared);
            workers.push(thread::spawn(move || shared.reserve()));
        }
        drop(workers);
        pool
    }

    /// The workers it has now, whether or not they may run.
    pub fn size(&self) -> usize {
        self.shared.started.load(Ordering::Acquire)
    }

    /// How many may run jobs.
    pub fn allowed(&self) -> usize {
        self.shared.allowed.load(Ordering::Acquire)
    }

    /// Queues `job` at `priority` and wakes a worker.
    pub fn spawn(&self, priority: Priority, job: Job) {
        self.shared.queues[priority.index()].push(job);
        let mut tokens = self.shared.tokens.lock().expect("pool lock");
        tokens.any += 1;
        if priority <= Priority::UserInitiated {
            tokens.urgent += 1;
            self.shared.urgent.notify_one();
        }
        drop(tokens);
        self.shared.work.notify_one();
    }

    /// Reads the CPU set of thread `watched` every `period` and resizes
    /// the pool to it. A domain's CPU set narrows every thread's mask
    /// (radix-process(2) `affinity`), so the watched thread's mask is the
    /// process's CPU set.
    pub fn follow_cpu_set(self: &Arc<Pool>, watched: u64, period: Duration) {
        let pool = Arc::clone(self);
        let monitor = thread::spawn(move || {
            while !pool.shared.stop.load(Ordering::Acquire) {
                thread::sleep(period);
                let Ok(cpus) = os::affinity(watched) else { continue };
                pool.resize(cpus.len().max(1));
            }
        });
        *self.monitor.lock().expect("pool lock") = Some(monitor);
    }

    /// Lets `count` workers run, starting more if it has fewer. A worker
    /// past the count finishes the piece it runs and then waits.
    pub fn resize(&self, count: usize) {
        if self.shared.allowed.swap(count, Ordering::AcqRel) == count {
            return;
        }
        let at = self.shared.epoch.elapsed().as_nanos() as u64;
        self.shared.resized_at.store(at, Ordering::Release);
        let started = self.size();
        if count > started {
            self.start_workers(count - started);
        }
        // Taken so that no worker is between its check and its wait.
        drop(self.shared.tokens.lock().expect("pool lock"));
        self.shared.resize.notify_all();
    }

    /// When the monitor last resized the pool.
    pub fn resized_at(&self) -> Instant {
        self.shared.epoch + Duration::from_nanos(self.shared.resized_at.load(Ordering::Acquire))
    }

    /// Jobs running now.
    pub fn running(&self) -> usize {
        self.shared.running.load(Ordering::Acquire)
    }

    /// The most jobs that ran at once since the last call.
    pub fn take_most_running(&self) -> usize {
        self.shared.most_running.swap(0, Ordering::AcqRel)
    }

    /// The thread numbers of the workers.
    pub fn threads(&self) -> Vec<u64> {
        self.shared.threads.lock().expect("pool lock").clone()
    }

    /// Class changes the workers made, those refused, and the first
    /// refusal's message.
    pub fn class_changes(&self) -> (u64, u64, Option<String>) {
        (
            self.shared.changes.load(Ordering::Acquire),
            self.shared.refused.load(Ordering::Acquire),
            self.shared.first_refusal.lock().expect("pool lock").clone(),
        )
    }

    /// Stops every worker once its job ends, and waits for them; jobs
    /// still queued are dropped.
    pub fn shut_down(&self) {
        self.shared.stop.store(true, Ordering::Release);
        drop(self.shared.tokens.lock().expect("pool lock"));
        self.shared.work.notify_all();
        self.shared.urgent.notify_all();
        self.shared.resize.notify_all();
        for worker in self.workers.lock().expect("pool lock").drain(..) {
            worker.join().expect("a worker panicked");
        }
        if let Some(monitor) = self.monitor.lock().expect("pool lock").take() {
            monitor.join().expect("the monitor panicked");
        }
    }

    fn start_workers(&self, count: usize) {
        let mut workers = self.workers.lock().expect("pool lock");
        for _ in 0..count {
            let index = self.shared.started.fetch_add(1, Ordering::AcqRel);
            let shared = Arc::clone(&self.shared);
            workers.push(thread::spawn(move || shared.work_as(index)));
        }
    }
}

impl Shared {
    fn work_as(&self, index: usize) {
        self.threads.lock().expect("pool lock").push(os::thread_id());
        let mut tracker = Tracker::default();
        while !self.stop.load(Ordering::Acquire) {
            if index >= self.allowed.load(Ordering::Acquire) {
                self.wait_to_be_allowed(index);
                continue;
            }
            match self.most_urgent() {
                Some((priority, job)) => self.run(&mut tracker, priority, job),
                None => self.wait_for_work(),
            }
        }
    }

    /// The most urgent job queued. A retry from an injector means another
    /// worker took from it at the same moment, so it is tried again
    /// before a less urgent queue is looked at.
    fn most_urgent(&self) -> Option<(Priority, Job)> {
        self.most_urgent_of(&PRIORITIES)
    }

    fn most_urgent_of(&self, priorities: &[Priority]) -> Option<(Priority, Job)> {
        for &priority in priorities {
            loop {
                match self.queues[priority.index()].steal() {
                    Steal::Success(job) => return Some((priority, job)),
                    Steal::Empty => break,
                    Steal::Retry => {}
                }
            }
        }
        None
    }

    /// A reserve worker: it waits for an urgent job and runs urgent jobs
    /// while fewer than the allowed count run.
    fn reserve(&self) {
        let mut tracker = Tracker::default();
        while !self.stop.load(Ordering::Acquire) {
            {
                let mut tokens = self.tokens.lock().expect("pool lock");
                while tokens.urgent == 0 && !self.stop.load(Ordering::Acquire) {
                    tokens = self.urgent.wait(tokens).expect("pool lock");
                }
                tokens.urgent = tokens.urgent.saturating_sub(1);
            }
            while self.urgent_running.load(Ordering::Acquire) < self.allowed.load(Ordering::Acquire) {
                let Some((priority, job)) = self.most_urgent_of(&PRIORITIES[..2]) else { break };
                self.run(&mut tracker, priority, job);
            }
        }
    }

    fn run(&self, tracker: &mut Tracker, priority: Priority, job: Job) {
        if self.classes == Classes::Follow {
            let (changes, refused) = (tracker.changes, tracker.refused);
            tracker.take(priority);
            self.changes.fetch_add(tracker.changes - changes, Ordering::AcqRel);
            if tracker.refused > refused {
                self.refused.fetch_add(1, Ordering::AcqRel);
                if let Some(refusal) = &tracker.first_refusal {
                    self.first_refusal.lock().expect("pool lock").get_or_insert_with(|| refusal.clone());
                }
            }
        }
        let urgent = priority <= Priority::UserInitiated;
        if urgent {
            self.urgent_running.fetch_add(1, Ordering::AcqRel);
        }
        let now = self.running.fetch_add(1, Ordering::AcqRel) + 1;
        self.most_running.fetch_max(now, Ordering::AcqRel);
        job();
        self.running.fetch_sub(1, Ordering::AcqRel);
        if urgent {
            self.urgent_running.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn wait_for_work(&self) {
        let mut tokens = self.tokens.lock().expect("pool lock");
        while tokens.any == 0 && !self.stop.load(Ordering::Acquire) {
            tokens = self.work.wait(tokens).expect("pool lock");
        }
        tokens.any = tokens.any.saturating_sub(1);
    }

    fn wait_to_be_allowed(&self, index: usize) {
        let mut tokens = self.tokens.lock().expect("pool lock");
        while index >= self.allowed.load(Ordering::Acquire) && !self.stop.load(Ordering::Acquire) {
            tokens = self.resize.wait(tokens).expect("pool lock");
        }
    }
}

/// A loop of `pieces` pieces behind one shared counter (section 38.2): the
/// thread that waits for it claims pieces too, and helpers the pool runs
/// claim the rest. Results land in piece order, so they are the same bits
/// however many threads took part (section 38.4).
pub struct Loop {
    next: AtomicUsize,
    done: AtomicUsize,
    results: Vec<AtomicU64>,
    by_waiter: AtomicUsize,
    body: Box<dyn Fn(usize) -> u64 + Send + Sync>,
}

impl Loop {
    /// A loop whose piece `i` computes `body(i)`.
    pub fn new(pieces: usize, body: impl Fn(usize) -> u64 + Send + Sync + 'static) -> Arc<Loop> {
        Arc::new(Loop {
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            results: (0..pieces).map(|_| AtomicU64::new(0)).collect(),
            by_waiter: AtomicUsize::new(0),
            body: Box::new(body),
        })
    }

    /// Runs the loop: `helpers` jobs at `priority` go to `pool`, and the
    /// calling thread claims pieces until none is left, then waits only
    /// for the pieces helpers claimed and still run. Returns the results
    /// in piece order.
    pub fn run(self: &Arc<Loop>, pool: Option<&Pool>, priority: Priority, helpers: usize) -> Vec<u64> {
        if let Some(pool) = pool {
            for _ in 0..helpers {
                let this = Arc::clone(self);
                pool.spawn(priority, Box::new(move || {
                    this.claim_all();
                }));
            }
        }
        let mine = self.claim_all();
        self.by_waiter.fetch_add(mine, Ordering::AcqRel);
        let pieces = self.results.len();
        while self.done.load(Ordering::Acquire) < pieces {
            std::hint::spin_loop();
        }
        self.results.iter().map(|result| result.load(Ordering::Acquire)).collect()
    }

    /// Pieces the waiting thread ran itself.
    pub fn by_waiter(&self) -> usize {
        self.by_waiter.load(Ordering::Acquire)
    }

    /// Claims and runs pieces until the counter passes the last; returns
    /// how many this thread ran.
    fn claim_all(&self) -> usize {
        let mut ran = 0;
        loop {
            let piece = self.next.fetch_add(1, Ordering::AcqRel);
            let Some(slot) = self.results.get(piece) else { return ran };
            slot.store((self.body)(piece), Ordering::Release);
            self.done.fetch_add(1, Ordering::AcqRel);
            ran += 1;
        }
    }
}
