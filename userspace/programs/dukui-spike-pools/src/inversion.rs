//! The `inversion` row (section 38.3's "No priority inversion"): a thread
//! in a low class holds a `std::sync::Mutex` while it sleeps 1 ms (a page
//! fault or a read inside the lock) and then computes for about 2 ms, while
//! one nice-0 thread on every CPU computes, and a nice-0 thread waits for
//! the lock. The sleep matters: an owner that never leaves its CPU
//! finishes inside the slice it has, and only one that must be scheduled
//! again shows its class. Neither Linux's futex-based std mutex nor
//! Radix's (std on Radix takes mlibc's pthread mutex, futex wait and wake
//! underneath) passes priority on to a fair-class owner, so the wait is
//! the owner's share of a CPU at its class.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crate::class::{self, Class, enter};
use crate::os::{self, Policy};
use crate::report::Row;
use crate::work;

const HOLD: Duration = Duration::from_millis(2);
const ASLEEP: Duration = Duration::from_millis(1);
const TRIES: usize = 5;

pub fn measure() {
    let other = |nice| Class { policy: Policy::Other, nice };
    let cases = [
        ("owner nice 0, machine idle", other(0), false),
        ("owner nice 0, every CPU busy", other(0), true),
        ("owner nice 19, every CPU busy", other(19), true),
        ("owner SCHED_IDLE, every CPU busy", Class { policy: Policy::Idle, nice: 0 }, true),
    ];
    let rounds = work::rounds_for(HOLD);
    for (name, owner, busy) in cases {
        let mut waits: Vec<Duration> = (0..TRIES).map(|_| wait_once(owner, busy, rounds)).collect();
        Row::new("inversion").text("case", name).micros("wait", &mut waits).emit();
        class::settle();
    }
}

/// One try: how long the waiter waited for the lock.
fn wait_once(owner_class: Class, busy: bool, rounds: u32) -> Duration {
    let lock = Arc::new(Mutex::new(0u64));
    // The waiter blocks until the owner holds the lock, then blocks in
    // the lock: it is never spinning on a CPU the owner needs.
    let (held, owner_holds) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let cpus = if busy { os::affinity(0).map_or(1, |cpus| cpus.len()) } else { 0 };
    let spinners: Vec<_> = (0..cpus)
        .map(|_| {
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                let chunk = work::rounds_for(Duration::from_micros(100));
                let mut seed = 0;
                while !stop.load(Ordering::Acquire) {
                    seed = work::piece(seed, chunk);
                }
                std::hint::black_box(seed);
            })
        })
        .collect();
    thread::sleep(Duration::from_millis(50));
    let owner = {
        let lock = Arc::clone(&lock);
        thread::spawn(move || {
            // A refused class leaves the owner where it was, which the
            // class-change row reports; this row is about the wait.
            let _ = enter(owner_class);
            let mut value = lock.lock().expect("lock");
            held.send(()).expect("the waiter is there");
            thread::sleep(ASLEEP);
            *value = work::piece(*value, rounds);
        })
    };
    owner_holds.recv().expect("the owner holds the lock");
    let start = Instant::now();
    drop(lock.lock().expect("lock"));
    let waited = start.elapsed();
    stop.store(true, Ordering::Release);
    owner.join().expect("the owner panicked");
    for spinner in spinners {
        spinner.join().expect("a spinner panicked");
    }
    waited
}
