//! The `frame` row (sections 38.2 and 38.4): a frame of 64 pieces of
//! about 60 µs each, done by its own thread alone, with an idle pool at
//! the design's width (the app's cores minus two, the frame's thread
//! counted) and at every core, with every worker busy in 100 ms
//! `Background` jobs, with and without the pool's classes, and while the
//! CPU set shrinks under it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::class::{self, Priority};
use crate::os;
use crate::pool::{Classes, Loop, Pool};
use crate::report::Row;
use crate::work;

const PIECES: usize = 64;
const PIECE: Duration = Duration::from_micros(60);
const FRAMES: usize = 200;
/// Between frames, as a 60 Hz frame leaves the rest of its interval.
const GAP: Duration = Duration::from_millis(4);

pub fn measure() {
    let rounds = work::rounds_for(PIECE);
    let reference = frame(None, 0, rounds).0;
    let cores = os::affinity(0).map_or(1, |cpus| cpus.len());
    // The design's width: a frame's pieces run on at most the app's cores
    // minus two, its own thread counted, and never on fewer than that
    // thread alone (section 38.2).
    let width = cores.saturating_sub(2).max(1);

    report("alone", None, 0, rounds, &reference);
    class::settle();
    for (case, helpers) in [("idle pool, design width", width - 1), ("idle pool, every core", cores - 1)] {
        let pool = Pool::new(Classes::Follow, 0);
        report(case, Some(&pool), helpers, rounds, &reference);
        pool.shut_down();
        class::settle();
    }
    for (case, classes, reserve) in [
        ("busy pool, classes", Classes::Follow, 0),
        ("busy pool, no classes", Classes::Ignore, 0),
        ("busy pool, classes and urgent reserve", Classes::Follow, cores),
    ] {
        let pool = Pool::new(classes, reserve);
        let feeding = feed_background(&pool);
        report(case, Some(&pool), width - 1, rounds, &reference);
        feeding.store(false, Ordering::Release);
        pool.shut_down();
        class::settle();
    }
    shrink(rounds, &reference);
}

/// One frame: its results, and how many pieces its own thread ran.
fn frame(pool: Option<&Pool>, helpers: usize, rounds: u32) -> (Vec<u64>, usize) {
    let pieces = Loop::new(PIECES, move |piece| work::piece(piece as u64, rounds));
    let results = pieces.run(pool, Priority::Interactive, helpers);
    (results, pieces.by_waiter())
}

fn report(case: &str, pool: Option<&Pool>, helpers: usize, rounds: u32, reference: &[u64]) {
    let mut times = Vec::with_capacity(FRAMES);
    let mut own_pieces = 0;
    let mut same = true;
    for _ in 0..FRAMES {
        let start = Instant::now();
        let (results, mine) = frame(pool, helpers, rounds);
        times.push(start.elapsed());
        own_pieces += mine;
        same &= results == reference;
        thread::sleep(GAP);
    }
    let mut row = Row::new("frame")
        .text("case", case)
        .int("threads", (helpers + 1) as i128)
        .micros("frame", &mut times)
        .real("frame_thread_share", own_pieces as f64 / (FRAMES * PIECES) as f64)
        .yes("results_identical", same);
    if let Some(pool) = pool {
        let (changes, refused, refusal) = pool.class_changes();
        row = row
            .int("class_changes", changes)
            .int("class_refused", refused)
            .text("first_refusal", refusal.as_deref().unwrap_or("none"));
    }
    row.emit();
}

/// Keeps every worker busy with 100 ms `Background` jobs until the flag
/// it returns is cleared: a feeder tops the queue up to two jobs a worker.
fn feed_background(pool: &Arc<Pool>) -> Arc<AtomicBool> {
    let feeding = Arc::new(AtomicBool::new(true));
    let pool = Arc::clone(pool);
    let flag = Arc::clone(&feeding);
    thread::spawn(move || {
        let queued = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        while flag.load(Ordering::Acquire) {
            while queued.load(Ordering::Acquire) < pool.size() * 2 {
                queued.fetch_add(1, Ordering::AcqRel);
                let done = Arc::clone(&queued);
                pool.spawn(Priority::Background, Box::new(move || {
                    work::compute_for(Duration::from_millis(100));
                    done.fetch_sub(1, Ordering::AcqRel);
                }));
            }
            thread::sleep(Duration::from_millis(5));
        }
    });
    // Every worker is in a job before the first frame.
    thread::sleep(Duration::from_millis(150));
    feeding
}

/// Frames at every core while the CPU set shrinks to two CPUs, as a
/// domain's `set_cpus` would narrow it: every thread's mask is narrowed,
/// and the pool learns of it only from its monitor's next read (no notice
/// exists, fact 23).
fn shrink(rounds: u32, reference: &[u64]) {
    let main = os::thread_id();
    let Ok(before) = os::affinity(0) else { return };
    if before.len() <= 2 {
        Row::new("frame").text("case", "shrink").text("skipped", "two CPUs or fewer").emit();
        return;
    }
    let pool = Pool::new(Classes::Follow, 0);
    let period = Duration::from_millis(20);
    pool.follow_cpu_set(main, period);
    let narrow: Vec<usize> = before.iter().copied().take(2).collect();
    let mut same = true;
    let mut times = Vec::new();
    for _ in 0..50 {
        let (results, _) = frame(Some(&pool), before.len() - 1, rounds);
        same &= results == reference;
    }
    pool.take_most_running();
    let narrowed_at = Instant::now();
    for thread in pool.threads().into_iter().chain([main]) {
        // A worker that ended has no number to narrow; the rest matter.
        let _ = os::set_affinity(thread, &narrow);
    }
    let mut fitted_after = None;
    let mut most_after = 0;
    while narrowed_at.elapsed() < Duration::from_millis(600) {
        let start = Instant::now();
        let (results, _) = frame(Some(&pool), before.len() - 1, rounds);
        times.push(start.elapsed());
        same &= results == reference;
        let most = pool.take_most_running();
        if pool.allowed() == narrow.len() && fitted_after.is_none() && pool.running() <= narrow.len() {
            fitted_after = Some(narrowed_at.elapsed());
        } else if fitted_after.is_some() {
            most_after = most_after.max(most);
        }
    }
    let resized_after = pool.resized_at().saturating_duration_since(narrowed_at);
    for thread in pool.threads().into_iter().chain([main]) {
        let _ = os::set_affinity(thread, &before);
    }
    pool.shut_down();
    Row::new("frame")
        .text("case", "shrink to two CPUs")
        .real("monitor_period_ms", period.as_secs_f64() * 1000.0)
        .real("resized_after_ms", resized_after.as_secs_f64() * 1000.0)
        .real("fitted_after_ms", fitted_after.map_or(f64::NAN, |after| after.as_secs_f64() * 1000.0))
        .int("most_jobs_at_once_after", most_after as i128)
        .micros("frame", &mut times)
        .yes("results_identical", same)
        .emit();
}
