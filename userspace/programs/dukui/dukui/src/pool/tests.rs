// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pools on real threads: classes, caps, raises, and the checkpoints
//! of section 45.7, each on pools of its own, so other tests' jobs never
//! take their threads; the urgent loop's checkpoint alone runs on the
//! app's pools, which `run_loop` uses.

use std::io::{Error, ErrorKind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::cpu::{APP_THREADS, CpuRules};
use super::engine::Engine;
use super::keeper::{self, Keeper};
use super::{BlockingKind, Class, Pools, Role, run_loop};
use crate::Priority;
use crate::test_gate::Gate;

const SOON: Duration = Duration::from_secs(5);

#[test]
fn each_class_keeps_its_threads_and_an_urgent_one_stays_at_nice_0() {
    use sysapi::process::{Who, priority};
    let pools = Pools::start(4, false);
    let (send, nice) = mpsc::channel();
    // Lesser work first: had a lowered thread made the next one, the
    // urgent job would run lowered for good.
    for job_priority in [Priority::Background, Priority::Utility, Priority::UserInitiated] {
        let send = send.clone();
        pools.cpu.push(
            job_priority,
            (),
            false,
            Box::new(move || {
                let level = priority(Who::Process(0)).unwrap();
                send.send((job_priority, level, scheduling_policy())).unwrap();
            }),
        );
        let (ran, level, policy) = nice.recv_timeout(SOON).unwrap();
        assert_eq!(ran, job_priority);
        match job_priority {
            Priority::Background => assert_eq!(policy, SCHED_IDLE),
            Priority::Utility => assert_eq!((level, policy), (5, SCHED_OTHER)),
            _ => assert_eq!((level, policy), (0, SCHED_OTHER)),
        }
    }
}

const SCHED_OTHER: u32 = 0;
const SCHED_IDLE: u32 = 5;

/// The calling thread's scheduling policy, from field 41 of its stat file.
fn scheduling_policy() -> u32 {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
    // The fields after the name, which ends with the last ')', start at
    // field 3.
    let after_name = &stat[stat.rfind(')').unwrap() + 1..];
    after_name.split_whitespace().nth(41 - 3).unwrap().parse().unwrap()
}

#[test]
fn running_jobs_never_pass_their_caps() {
    let pools = Pools::start(2, false);
    let running = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let most = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let (send, done) = mpsc::channel();
    let priorities =
        [Priority::Interactive, Priority::UserInitiated, Priority::Utility, Priority::Background];
    for n in 0..200 {
        let job_priority = priorities[n % 4];
        let group = usize::from(job_priority > Priority::UserInitiated);
        let (running, most, send) = (Arc::clone(&running), Arc::clone(&most), send.clone());
        pools.cpu.push(
            job_priority,
            (),
            false,
            Box::new(move || {
                let now = running[group].fetch_add(1, Ordering::SeqCst) + 1;
                most[group].fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_micros(200));
                running[group].fetch_sub(1, Ordering::SeqCst);
                send.send(()).unwrap();
            }),
        );
    }
    for _ in 0..200 {
        done.recv_timeout(SOON).unwrap();
    }
    assert!(most[0].load(Ordering::SeqCst) <= 2);
    assert!(most[1].load(Ordering::SeqCst) <= 2);
}

#[test]
fn a_raised_job_leaves_the_queue_it_waited_in() {
    let pools = Pools::start(1, false);
    let gate = Gate::default();
    let (send, ran) = mpsc::channel();
    let held = gate.clone();
    pools.cpu.push(Priority::Utility, (), false, Box::new(move || held.wait()));
    let raised =
        pools.cpu.push(Priority::Background, (), false, Box::new(move || send.send(()).unwrap()));
    assert!(ran.recv_timeout(Duration::from_millis(50)).is_err());
    assert!(pools.cpu.raise(raised, Priority::UserInitiated, false));
    ran.recv_timeout(SOON).unwrap();
    gate.open();
}

#[test]
fn a_job_whose_thread_the_system_refuses_runs_once_it_gives_one() {
    let (keeper, orders) = Keeper::channel();
    let cpu = Engine::new(Role::Cpu, None, false, CpuRules::new(1), keeper);
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    keeper::start_with(orders, Arc::clone(&cpu), move |name, body| {
        if count.fetch_add(1, Ordering::SeqCst) < 3 {
            return Err(Error::from(ErrorKind::WouldBlock));
        }
        std::thread::Builder::new().name(name).spawn(body).map(drop)
    });
    // No other job comes that would have the pool look at its queues.
    let (send, ran) = mpsc::channel();
    let started = Instant::now();
    cpu.push(Priority::UserInitiated, (), false, Box::new(move || send.send(()).unwrap()));
    ran.recv_timeout(SOON).unwrap();
    assert!(started.elapsed() >= 3 * keeper::AGAIN, "it asked without pause");
    assert_eq!(asked.load(Ordering::SeqCst), 4);
    assert_eq!(cpu.alive(Class::Normal), 1);
}

#[test]
fn many_jobs_whose_threads_are_refused_ask_once_a_look() {
    const JOBS: usize = 12;
    const LOOKS: u32 = 5;
    let (keeper, orders) = Keeper::channel();
    let cpu = Engine::new(Role::Cpu, None, false, CpuRules::new(JOBS), keeper);
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let began = Instant::now();
    keeper::start_with(orders, Arc::clone(&cpu), move |name, body| {
        count.fetch_add(1, Ordering::SeqCst);
        if began.elapsed() < LOOKS * keeper::AGAIN {
            return Err(Error::from(ErrorKind::WouldBlock));
        }
        std::thread::Builder::new().name(name).spawn(body).map(drop)
    });
    let (send, ran) = mpsc::channel();
    for _ in 0..JOBS {
        let send = send.clone();
        cpu.push(Priority::UserInitiated, (), false, Box::new(move || send.send(()).unwrap()));
    }
    for _ in 0..JOBS {
        ran.recv_timeout(SOON).unwrap();
    }
    // Every job's thread at the start, at each look that was refused, and at
    // the one that was not.
    let most = JOBS * (usize::try_from(LOOKS).unwrap() + 2);
    let asked = asked.load(Ordering::SeqCst);
    assert!(asked <= most, "{asked} threads were asked for");
}

#[test]
fn an_urgent_loop_is_not_held_up_by_reads_that_hang() {
    let gate = Gate::default();
    let work = |_| (0..200_000_u64).fold(0_u64, |sum, n| sum.wrapping_add(n * n));
    let time = || {
        let started = Instant::now();
        run_loop(Priority::UserInitiated, 16, super::workers().saturating_sub(1), &work);
        started.elapsed()
    };
    let alone = time();
    for _ in 0..8 {
        let held = gate.clone();
        super::pools().blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            false,
            Box::new(move || held.wait()),
        );
    }
    let beside = time();
    gate.open();
    // The pools share no threads, so only a loaded machine's noise can
    // tell the two times apart.
    assert!(
        beside < alone * 3 + Duration::from_millis(50),
        "alone {alone:?}, beside hung reads {beside:?}"
    );
}

#[test]
fn dukui_s_reserve_runs_writes_and_other_volumes_while_the_app_s_reads_hang() {
    let pools = Pools::start(4, false);
    let gate = Gate::default();
    let push = |kind, held: Option<Gate>, done: Option<mpsc::Sender<()>>| {
        pools.blocking.push(
            Priority::Utility,
            kind,
            false,
            Box::new(move || {
                if let Some(held) = held {
                    held.wait();
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }),
        )
    };
    for _ in 0..APP_THREADS {
        push(BlockingKind::App, Some(gate.clone()), None);
    }
    for _ in 0..2 {
        push(BlockingKind::PictureRead { volume: 1 }, Some(gate.clone()), None);
    }
    let (send, done) = mpsc::channel();
    push(BlockingKind::StoredWrite, None, Some(send.clone()));
    done.recv_timeout(SOON).expect("a stored write beside 64 hung reads");
    let started = Instant::now();
    push(BlockingKind::PictureRead { volume: 2 }, None, Some(send.clone()));
    done.recv_timeout(SOON).expect("a read from another volume");
    assert!(started.elapsed() < Duration::from_millis(100), "{:?}", started.elapsed());
    // A third read of the dead volume, and the app's 65th job, wait.
    push(BlockingKind::PictureRead { volume: 1 }, None, Some(send.clone()));
    push(BlockingKind::App, None, Some(send));
    assert!(done.recv_timeout(Duration::from_millis(50)).is_err());
    gate.open();
    done.recv_timeout(SOON).unwrap();
    done.recv_timeout(SOON).unwrap();
}

#[test]
fn an_urgent_job_starts_past_the_caps() {
    let pools = Pools::start(4, false);
    let gate = Gate::default();
    for _ in 0..APP_THREADS {
        let held = gate.clone();
        pools.blocking.push(
            Priority::UserInitiated,
            BlockingKind::App,
            false,
            Box::new(move || held.wait()),
        );
    }
    let (send, done) = mpsc::channel();
    let waiting = send.clone();
    let queued = pools.blocking.push(
        Priority::Background,
        BlockingKind::App,
        false,
        Box::new(move || waiting.send(()).unwrap()),
    );
    assert!(done.recv_timeout(Duration::from_millis(50)).is_err());
    assert!(pools.blocking.raise(queued, Priority::UserInitiated, true));
    done.recv_timeout(SOON).unwrap();
    gate.open();
    drop(send);
}
