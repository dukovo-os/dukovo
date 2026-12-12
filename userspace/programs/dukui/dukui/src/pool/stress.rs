// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pools under load from many threads at once: pushes racing takes,
//! raises racing takes, parks racing pushes, a CPU count that changes
//! under running work, and threads that end when idle. They stand in for
//! a model checker: each runs enough rounds that a lost wake hangs one of
//! them, and a passed cap or a doubled job shows in the counts.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::{BlockingKind, Class, Pools};
use crate::Priority;
use crate::test_gate::Gate;

/// Long enough for any job here on a loaded machine; a lost wake waits
/// forever, so it still fails.
const PATIENCE: Duration = Duration::from_secs(30);

const PRIORITIES: [Priority; 4] =
    [Priority::Interactive, Priority::UserInitiated, Priority::Utility, Priority::Background];

/// Counts jobs running in each of the CPU pool's two caps, and the most
/// seen at once.
#[derive(Default)]
struct Caps {
    running: [AtomicUsize; 2],
    most: [AtomicUsize; 2],
}

impl Caps {
    fn cap(priority: Priority) -> usize {
        usize::from(priority > Priority::UserInitiated)
    }

    fn enter(&self, priority: Priority) {
        let cap = Caps::cap(priority);
        let now = self.running[cap].fetch_add(1, Ordering::SeqCst) + 1;
        self.most[cap].fetch_max(now, Ordering::SeqCst);
    }

    fn leave(&self, priority: Priority) {
        self.running[Caps::cap(priority)].fetch_sub(1, Ordering::SeqCst);
    }

    fn most(&self) -> [usize; 2] {
        [self.most[0].load(Ordering::SeqCst), self.most[1].load(Ordering::SeqCst)]
    }
}

#[test]
fn jobs_pushed_and_raised_from_many_threads_each_run_once_within_the_caps() {
    const PUSHERS: usize = 8;
    const EACH: usize = 400;
    let pools = Pools::start(3, false);
    let ran: Arc<Vec<AtomicUsize>> =
        Arc::new((0..PUSHERS * EACH).map(|_| AtomicUsize::new(0)).collect());
    let caps = Arc::new(Caps::default());
    let (send, done) = mpsc::channel();
    thread::scope(|scope| {
        for pusher in 0..PUSHERS {
            let (cpu, ran, caps, send) =
                (&pools.cpu, Arc::clone(&ran), Arc::clone(&caps), send.clone());
            scope.spawn(move || {
                for n in 0..EACH {
                    let job = pusher * EACH + n;
                    let priority = PRIORITIES[(job * 7 + pusher) % 4];
                    let (ran, caps, send) = (Arc::clone(&ran), Arc::clone(&caps), send.clone());
                    let id = cpu.push(
                        priority,
                        (),
                        false,
                        Box::new(move || {
                            caps.enter(priority);
                            ran[job].fetch_add(1, Ordering::SeqCst);
                            thread::yield_now();
                            caps.leave(priority);
                            send.send(()).unwrap();
                        }),
                    );
                    // Races the raise against the threads taking jobs,
                    // within the job's cap, so `caps` counts it where the
                    // pool does.
                    if n % 3 == 0 {
                        let raised = if Caps::cap(priority) == 0 {
                            Priority::Interactive
                        } else {
                            Priority::Utility
                        };
                        cpu.raise(id, raised, false);
                    }
                }
            });
        }
    });
    for _ in 0..PUSHERS * EACH {
        done.recv_timeout(PATIENCE).expect("every job runs");
    }
    assert!(ran.iter().all(|count| count.load(Ordering::SeqCst) == 1));
    let [urgent, lesser] = caps.most();
    assert!(urgent <= 3 && lesser <= 3, "most at once: urgent {urgent}, lesser {lesser}");
}

#[test]
fn a_job_pushed_as_threads_park_is_never_left_waiting() {
    let pools = Pools::start(2, false);
    let (send, done) = mpsc::channel();
    for round in 0..2000 {
        let send = send.clone();
        let priority = PRIORITIES[round % 4];
        pools.cpu.push(priority, (), false, Box::new(move || send.send(round).unwrap()));
        // The thread that ran the last job is parking, or about to.
        assert_eq!(done.recv_timeout(PATIENCE), Ok(round));
    }
}

#[test]
fn a_utility_job_goes_before_queued_background_jobs_that_share_its_cap() {
    let pools = Pools::start(1, false);
    let gate = Gate::default();
    let (send, order) = mpsc::channel();
    let held = gate.clone();
    let first = send.clone();
    let (started_send, started) = mpsc::channel();
    pools.cpu.push(
        Priority::Background,
        (),
        false,
        Box::new(move || {
            started_send.send(()).unwrap();
            held.wait();
            first.send("background 1").unwrap();
        }),
    );
    // The first job holds the cap before the others queue.
    started.recv_timeout(PATIENCE).unwrap();
    for name in ["background 2", "background 3"] {
        let send = send.clone();
        pools.cpu.push(Priority::Background, (), false, Box::new(move || send.send(name).unwrap()));
    }
    pools.cpu.push(Priority::Utility, (), false, Box::new(move || send.send("utility").unwrap()));
    gate.open();
    let ran: Vec<_> = (0..4).map(|_| order.recv_timeout(PATIENCE).unwrap()).collect();
    assert_eq!(ran, ["background 1", "utility", "background 2", "background 3"]);
}

#[test]
fn a_helper_gives_way_only_to_more_urgent_work_that_shares_its_cap() {
    let pools = Pools::start(1, false);
    let gate = Gate::default();
    let held = gate.clone();
    let (send, done) = mpsc::channel();
    let started = send.clone();
    pools.cpu.push(
        Priority::Utility,
        (),
        false,
        Box::new(move || {
            started.send(()).unwrap();
            held.wait();
        }),
    );
    done.recv_timeout(PATIENCE).unwrap();
    let job = |send: mpsc::Sender<()>| -> super::Job { Box::new(move || send.send(()).unwrap()) };
    pools.cpu.push(Priority::Background, (), false, job(send.clone()));
    assert!(!pools.cpu.gives_way(Priority::Background), "only work at its own priority waits");
    pools.cpu.push(Priority::Utility, (), false, job(send.clone()));
    assert!(pools.cpu.gives_way(Priority::Background));
    assert!(!pools.cpu.gives_way(Priority::Utility), "only more urgent work counts");
    gate.open();
    for _ in 0..2 {
        done.recv_timeout(PATIENCE).unwrap();
    }
}

#[test]
fn a_smaller_cpu_count_holds_the_jobs_that_start_after_it() {
    let pools = Pools::start(4, false);
    let gate = Gate::default();
    let (send, done) = mpsc::channel();
    for _ in 0..4 {
        let (held, send) = (gate.clone(), send.clone());
        pools.cpu.push(
            Priority::UserInitiated,
            (),
            false,
            Box::new(move || {
                held.wait();
                send.send(()).unwrap();
            }),
        );
    }
    while pools.cpu.running() < 4 {
        thread::yield_now();
    }
    pools.cpu.update(|rules| rules.set_allowed(1));
    gate.open();
    for _ in 0..4 {
        done.recv_timeout(PATIENCE).unwrap();
    }
    let caps = Arc::new(Caps::default());
    for _ in 0..50 {
        let (caps, send) = (Arc::clone(&caps), send.clone());
        pools.cpu.push(
            Priority::UserInitiated,
            (),
            false,
            Box::new(move || {
                caps.enter(Priority::UserInitiated);
                thread::sleep(Duration::from_micros(100));
                caps.leave(Priority::UserInitiated);
                send.send(()).unwrap();
            }),
        );
    }
    for _ in 0..50 {
        done.recv_timeout(PATIENCE).unwrap();
    }
    assert_eq!(caps.most()[0], 1);
    // The threads above the new count end once they find no job.
    let deadline = Instant::now() + PATIENCE;
    while pools.cpu.alive(Class::Normal) > 1 {
        assert!(Instant::now() < deadline, "{} threads kept", pools.cpu.alive(Class::Normal));
        thread::sleep(Duration::from_millis(5));
    }
    // A larger count takes effect for queued work at once.
    pools.cpu.update(|rules| rules.set_allowed(3));
    let gate = Gate::default();
    for _ in 0..3 {
        let (held, send) = (gate.clone(), send.clone());
        pools.cpu.push(
            Priority::UserInitiated,
            (),
            false,
            Box::new(move || {
                send.send(()).unwrap();
                held.wait();
            }),
        );
    }
    for _ in 0..3 {
        done.recv_timeout(PATIENCE).expect("three jobs run at once on three CPUs");
    }
    gate.open();
}

#[test]
fn an_idle_blocking_thread_ends_and_a_later_job_still_runs() {
    let pools = Pools::start_with(2, false, Duration::from_millis(20));
    let (send, done) = mpsc::channel();
    for round in 0..20 {
        let send = send.clone();
        pools.blocking.push(
            Priority::Utility,
            BlockingKind::App,
            false,
            Box::new(move || send.send(round).unwrap()),
        );
        assert_eq!(done.recv_timeout(PATIENCE), Ok(round));
        // Every other round, long enough for the thread to end: the
        // next push races its end or finds no thread at all.
        if round % 2 == 0 {
            thread::sleep(Duration::from_millis(25));
        }
    }
    let deadline = Instant::now() + PATIENCE;
    while pools.blocking.alive(Class::Utility) > 0 {
        assert!(Instant::now() < deadline, "an idle blocking thread never ended");
        thread::sleep(Duration::from_millis(5));
    }
}
