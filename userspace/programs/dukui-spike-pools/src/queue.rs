//! The `queue-order` row (sections 38.2 and 38.3): with every worker busy
//! in 20 ms `Utility` and `Background` jobs and more of both queued, how
//! long a `UserInitiated` job waits from its queueing to its start, and
//! whether any less urgent job started in between; then a worker that
//! waits at the end of its own loop, to show it runs only that loop's
//! pieces while it waits.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::class::{self, Priority};
use crate::pool::{Classes, Loop, Pool};
use crate::report::Row;
use crate::work;

const JOB: Duration = Duration::from_millis(20);
const URGENT: usize = 150;

pub fn measure() {
    order("UserInitiated behind busy Utility and Background", 0);
    class::settle();
    order("the same, with an urgent reserve", crate::os::affinity(0).map_or(1, |cpus| cpus.len()));
    class::settle();
    own_loop();
}

fn order(case: &str, reserve: usize) {
    let pool = Pool::new(Classes::Follow, reserve);
    let feeding = Arc::new(AtomicBool::new(true));
    // How many less urgent jobs started: read before an urgent job is
    // queued and again as it starts.
    let lesser_started = Arc::new(AtomicUsize::new(0));
    let feeder = {
        let pool = Arc::clone(&pool);
        let feeding = Arc::clone(&feeding);
        let lesser_started = Arc::clone(&lesser_started);
        thread::spawn(move || {
            let queued = Arc::new(AtomicUsize::new(0));
            while feeding.load(Ordering::Acquire) {
                while queued.load(Ordering::Acquire) < pool.size() * 3 {
                    for priority in [Priority::Utility, Priority::Background] {
                        queued.fetch_add(1, Ordering::AcqRel);
                        let queued = Arc::clone(&queued);
                        let started = Arc::clone(&lesser_started);
                        pool.spawn(priority, Box::new(move || {
                            started.fetch_add(1, Ordering::AcqRel);
                            work::compute_for(JOB);
                            queued.fetch_sub(1, Ordering::AcqRel);
                        }));
                    }
                }
                thread::sleep(Duration::from_millis(2));
            }
        })
    };
    thread::sleep(Duration::from_millis(100));
    let waits = Arc::new(Mutex::new(Vec::with_capacity(URGENT)));
    let overtaken = Arc::new(AtomicUsize::new(0));
    for _ in 0..URGENT {
        let queued_at = Instant::now();
        let lesser_before = lesser_started.load(Ordering::Acquire);
        let waits = Arc::clone(&waits);
        let lesser_started = Arc::clone(&lesser_started);
        let overtaken = Arc::clone(&overtaken);
        pool.spawn(Priority::UserInitiated, Box::new(move || {
            waits.lock().expect("lock").push(queued_at.elapsed());
            // A less urgent job that started after this one was queued
            // overtook it, unless it was taken in the same instant: a
            // worker that had already popped it is counted too, so one
            // a worker may be in flight.
            let lesser_since = lesser_started.load(Ordering::Acquire) - lesser_before;
            overtaken.fetch_max(lesser_since, Ordering::AcqRel);
            work::compute_for(Duration::from_micros(100));
        }));
        thread::sleep(Duration::from_millis(7));
    }
    thread::sleep(JOB * 2);
    feeding.store(false, Ordering::Release);
    feeder.join().expect("the feeder panicked");
    pool.shut_down();
    let mut waits = std::mem::take(&mut *waits.lock().expect("lock"));
    let workers = pool.size();
    Row::new("queue-order")
        .text("case", case)
        .int("workers", workers as i128)
        .micros("wait", &mut waits)
        .int("most_lesser_started_while_waiting", overtaken.load(Ordering::Acquire) as i128)
        .text("expected", "wait below one 20 ms job; lesser starts at most one per worker in flight")
        .emit();
}

/// A `UserInitiated` job on a worker runs a loop of 64 pieces and waits
/// at its end, while `Background` jobs are queued: it must run only its
/// loop's pieces while it waits, so no `Background` job starts on its
/// thread between the loop's start and end.
fn own_loop() {
    let pool = Pool::new(Classes::Follow, 0);
    let starts = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..pool.size() * 4 {
        let starts = Arc::clone(&starts);
        pool.spawn(Priority::Background, Box::new(move || {
            starts.lock().expect("lock").push((crate::os::thread_id(), Instant::now()));
            work::compute_for(Duration::from_millis(5));
        }));
    }
    let span = Arc::new(Mutex::new(None));
    let rounds = work::rounds_for(Duration::from_micros(200));
    let (pool_for_job, span_of_job) = (Arc::clone(&pool), Arc::clone(&span));
    pool.spawn(Priority::UserInitiated, Box::new(move || {
        let begun = Instant::now();
        let pieces = Loop::new(64, move |piece| work::piece(piece as u64, rounds));
        pieces.run(Some(&pool_for_job), Priority::UserInitiated, 2);
        *span_of_job.lock().expect("lock") = Some((crate::os::thread_id(), begun, Instant::now()));
    }));
    let (joiner, begun, ended) = loop {
        if let Some(span) = *span.lock().expect("lock") {
            break span;
        }
        thread::sleep(Duration::from_millis(1));
    };
    pool.shut_down();
    let during = starts
        .lock()
        .expect("lock")
        .iter()
        .filter(|&&(thread, at)| thread == joiner && at >= begun && at <= ended)
        .count();
    Row::new("queue-order")
        .text("case", "a worker waiting at its own loop's end")
        .real("loop_ms", (ended - begun).as_secs_f64() * 1000.0)
        .int("background_jobs_on_joiner_during_loop", during as i128)
        .emit();
}
