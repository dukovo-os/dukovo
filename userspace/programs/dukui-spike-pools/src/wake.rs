//! The `wake-latency` row: how late a UI-like thread wakes (section 44.1's
//! typing rows, fact 8). It sleeps to a deadline every 4 ms, and in a
//! second form waits in a read of a pipe that another thread writes every
//! 4 ms, as the UI thread waits in `poll` for windowd's input. Each runs
//! with the machine idle, and with one pure-compute thread on every CPU in
//! three arrangements of classes.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::class::{self, Class, enter};
use crate::os::{self, Policy};
use crate::report::Row;
use crate::work;

const INTERVAL: Duration = Duration::from_millis(4);
const LENGTH: Duration = Duration::from_secs(4);

/// The classes of the UI thread and of the busy threads; `None` for no
/// busy threads.
struct Case {
    name: &'static str,
    ui: Class,
    busy: Option<Class>,
}

pub fn measure() {
    let other = |nice| Class { policy: Policy::Other, nice };
    let cases = [
        Case { name: "idle", ui: other(0), busy: None },
        Case { name: "busy at nice 0", ui: other(0), busy: Some(other(0)) },
        Case {
            name: "busy in SCHED_IDLE",
            ui: other(0),
            busy: Some(Class { policy: Policy::Idle, nice: 0 }),
        },
        Case { name: "busy at nice 19", ui: other(0), busy: Some(other(19)) },
        Case { name: "UI at nice -10, busy at nice 0", ui: other(-10), busy: Some(other(0)) },
    ];
    for case in &cases {
        for form in [Form::Timer, Form::Pipe] {
            run(case, form);
            class::settle();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Timer,
    Pipe,
}

fn run(case: &Case, form: Form) {
    let stop = Arc::new(AtomicBool::new(false));
    let cpus = os::affinity(0).map_or(1, |cpus| cpus.len());
    let busy: Vec<_> = case
        .busy
        .iter()
        .flat_map(|&class| std::iter::repeat_n(class, cpus))
        .map(|class| {
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                let refused = enter(class).is_err();
                let mut seed = 0;
                let chunk = work::rounds_for(Duration::from_micros(100));
                while !stop.load(Ordering::Acquire) {
                    seed = work::piece(seed, chunk);
                }
                std::hint::black_box(seed);
                refused
            })
        })
        .collect();
    // The busy threads are all running before the clock starts.
    thread::sleep(Duration::from_millis(100));
    let ui = case.ui;
    let (mut late, ui_refused) = thread::spawn(move || {
        let refused = enter(ui).err().map(|error| error.to_string());
        let late = match form {
            Form::Timer => by_timer(),
            Form::Pipe => by_pipe(),
        };
        (late, refused)
    })
    .join()
    .expect("the UI thread panicked");
    stop.store(true, Ordering::Release);
    let busy_refused =
        busy.into_iter().map(|t| t.join().unwrap_or(true)).filter(|&refused| refused).count();
    Row::new("wake-latency")
        .text("case", case.name)
        .text("form", if form == Form::Timer { "deadline sleep" } else { "pipe read" })
        .micros("late", &mut late)
        .text("ui_class_refused", ui_refused.as_deref().unwrap_or("none"))
        .int("busy_threads_refused_class", busy_refused as i128)
        .emit();
}

/// Sleeps to a deadline every interval: how late each wake was.
fn by_timer() -> Vec<Duration> {
    let start = Instant::now();
    let mut deadline = start;
    let mut late = Vec::new();
    while start.elapsed() < LENGTH {
        deadline += INTERVAL;
        let now = Instant::now();
        if deadline > now {
            thread::sleep(deadline - now);
        }
        late.push(Instant::now().saturating_duration_since(deadline));
    }
    late
}

/// Waits in a read of a pipe that a writer at nice 0 fills every
/// interval: the time from each write to the read's return.
fn by_pipe() -> Vec<Duration> {
    let (mut reader, mut writer) = std::io::pipe().expect("a pipe");
    let epoch = Instant::now();
    let written_at = Arc::new(AtomicU64::new(0));
    let stamp = Arc::clone(&written_at);
    let source = thread::spawn(move || {
        let mut deadline = Instant::now();
        while epoch.elapsed() < LENGTH {
            deadline += INTERVAL;
            let now = Instant::now();
            if deadline > now {
                thread::sleep(deadline - now);
            }
            stamp.store(epoch.elapsed().as_nanos() as u64, Ordering::Release);
            if writer.write_all(&[1]).is_err() {
                return;
            }
        }
    });
    let mut late = Vec::new();
    let mut byte = [0];
    while reader.read_exact(&mut byte).is_ok() {
        let now = epoch.elapsed();
        let written = Duration::from_nanos(written_at.load(Ordering::Acquire));
        late.push(now.saturating_sub(written));
    }
    source.join().expect("the writer panicked");
    late
}
