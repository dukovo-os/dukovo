//! The four priorities of section 38.3, the scheduler's class each maps
//! to, and the `class-change` row: what changing a thread's class costs,
//! and which changes the scheduler lets a thread make.
//!
//! Radix's fair class has no interactive class of its own: it has nice
//! levels (weights from 88761 at -20 to 15 at 19, 1.25 times a level),
//! SCHED_BATCH and SCHED_IDLE (radix-scheduling(7)). So `Interactive` maps
//! to a negative nice level, which ADR 0074 lets a thread take only
//! within RLIMIT_NICE, 0 by default: the row shows whether a thread may
//! take it, and whether one that went down may come back.

use std::io;
use std::thread;
use std::time::{Duration, Instant};

use crate::os::{self, Policy};
use crate::report::Row;

/// A job's priority (section 38.3), most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Interactive,
    UserInitiated,
    Utility,
    Background,
}

/// Every priority, most urgent first: the order a free worker looks.
pub const PRIORITIES: [Priority; 4] =
    [Priority::Interactive, Priority::UserInitiated, Priority::Utility, Priority::Background];

impl Priority {
    /// Its place in [`PRIORITIES`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The scheduler's class it maps to.
    pub fn class(self) -> Class {
        match self {
            Priority::Interactive => Class { policy: Policy::Other, nice: -10 },
            Priority::UserInitiated => Class { policy: Policy::Other, nice: 0 },
            Priority::Utility => Class { policy: Policy::Other, nice: 5 },
            Priority::Background => Class { policy: Policy::Idle, nice: 0 },
        }
    }
}

/// A scheduler class: a fair policy and, for SCHED_OTHER and
/// SCHED_BATCH, a nice level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    pub policy: Policy,
    pub nice: i32,
}

/// Puts the calling thread in `class`, the policy first and then the
/// nice level. SCHED_IDLE that is refused falls back to nice 19, the
/// nearest weight (fact 8's fallback). Returns the first refusal.
pub fn enter(class: Class) -> io::Result<()> {
    match os::set_policy(class.policy) {
        Ok(()) if class.policy == Policy::Idle => Ok(()),
        Ok(()) => os::set_nice(class.nice),
        Err(refused) if class.policy == Policy::Idle => {
            os::set_nice(19)?;
            Err(refused)
        }
        Err(refused) => Err(refused),
    }
}

/// The class a thread was last put in, so that a worker changes its
/// class only when its next job's priority differs: each change is a
/// system call or two (fact 8).
#[derive(Default)]
pub struct Tracker {
    current: Option<Priority>,
    /// Changes made.
    pub changes: u64,
    /// Changes the scheduler refused, in part or whole.
    pub refused: u64,
    /// The first refusal's message.
    pub first_refusal: Option<String>,
}

impl Tracker {
    /// Puts the calling thread in `priority`'s class, unless it is there.
    pub fn take(&mut self, priority: Priority) {
        if self.current == Some(priority) {
            return;
        }
        self.changes += 1;
        if let Err(error) = enter(priority.class()) {
            self.refused += 1;
            self.first_refusal.get_or_insert_with(|| error.to_string());
        }
        self.current = Some(priority);
    }
}

/// A change between two classes and back, timed each way.
struct Change {
    name: &'static str,
    from: Class,
    to: Class,
}

/// How many times each change is timed.
const TIMES: usize = 2000;

/// The `class-change` row: each change there and back, on a thread of
/// its own so a refused return leaves no other row lowered.
pub fn measure() {
    let other = |nice| Class { policy: Policy::Other, nice };
    let changes = [
        Change { name: "nice 0 <-> 5", from: other(0), to: other(5) },
        Change { name: "nice 0 <-> 19", from: other(0), to: other(19) },
        Change { name: "nice 0 <-> -10", from: other(0), to: other(-10) },
        Change {
            name: "other <-> idle",
            from: other(0),
            to: Class { policy: Policy::Idle, nice: 0 },
        },
        Change {
            name: "other <-> batch",
            from: other(0),
            to: Class { policy: Policy::Batch, nice: 0 },
        },
    ];
    for change in changes {
        thread::spawn(move || time_change(&change)).join().expect("a timing thread panicked");
    }
}

fn time_change(change: &Change) {
    let mut there = Vec::with_capacity(TIMES);
    let mut back = Vec::with_capacity(TIMES);
    let (mut there_error, mut back_error) = (None, None);
    for _ in 0..TIMES {
        let start = Instant::now();
        let went = set_exactly(change.to);
        there.push(start.elapsed());
        let start = Instant::now();
        let returned = set_exactly(change.from);
        back.push(start.elapsed());
        if let Err(error) = went {
            there_error.get_or_insert(error);
        }
        if let Err(error) = returned {
            back_error.get_or_insert(error);
        }
    }
    Row::new("class-change")
        .text("change", change.name)
        .int("euid", os::effective_user())
        .nanos("there", &mut there)
        .nanos("back", &mut back)
        .text("there_error", &describe(there_error.as_ref()))
        .text("back_error", &describe(back_error.as_ref()))
        .emit();
}

/// Sets the policy and, for the fair policies but idle, the nice level,
/// with no fallback, so a refusal is seen as it is.
fn set_exactly(class: Class) -> io::Result<()> {
    os::set_policy(class.policy)?;
    if class.policy != Policy::Idle {
        os::set_nice(class.nice)?;
    }
    Ok(())
}

fn describe(error: Option<&io::Error>) -> String {
    error.map_or_else(|| "none".to_string(), ToString::to_string)
}

/// A pause long enough for a CPU that just ran a timing loop to settle,
/// between rows that measure the scheduler.
pub fn settle() {
    thread::sleep(Duration::from_millis(200));
}
