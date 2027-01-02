// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a row costs the processor (ADR 1050): the CPU time that passed
//! between two readings, one before its steps and one 35 seconds after
//! them, by step.
//!
//! The 35 seconds are past every timer that finishes the work of a step
//! later: buffers are dropped 2 and 30 seconds after a window's last frame,
//! and a stored model is saved within 30. So work that a change puts off is
//! still counted, and one that has not ended by then is an error, never a
//! lower count. In the virtual machine that counts instructions the clock
//! jumps while nothing runs, and the wait costs no time.
//!
//! The desktop is never done: its clock changes each minute, and each minute
//! it looks at the battery. So a row that has one is read a whole number of
//! minutes apart, at a moment with nothing near it, and both readings have
//! the same work of the minutes between them.
//!
//! Two numbers come of it, and a third for a row that has the desktop. The
//! first is the apps with the window server and the desktop. The second is
//! the whole machine without this program, so that work moved to the kernel
//! or to another service is still seen. The third is the desktop's part of
//! the first. Which threads ran
//! explains a number and is never held to one: a thread that ended is in
//! its process's time and no longer on the list.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::machine::{self, Process, Thread};
use crate::stage::Stage;

/// How long after a row's last step it is read.
const AFTER: Duration = Duration::from_secs(35);

/// The end of that wait, in which nothing of a row may run any more.
const STILL: Duration = Duration::from_secs(1);

/// A desktop does the same work in each.
const MINUTE: Duration = Duration::from_mins(1);

/// How long before and after a reading the desktop has nothing to do: a
/// minute of its timers is not one to the millisecond.
const NEAR: Duration = Duration::from_secs(3);

/// How often a moment with nothing near it is looked for. The desktop wakes
/// by few timers, which cannot fill a minute.
const LOOKS: u32 = 20;

/// How long this program sleeps before a reading, so that what it did
/// before is in its own time.
const LULL: Duration = Duration::from_millis(5);

/// The CPU time of the machine and of the programs of a row at one moment.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// When it was, for a row that has the desktop.
    at: Option<Instant>,
    machine: Duration,
    itself: Duration,
    /// The apps, the window server and the desktop.
    window: Duration,
    /// The desktop alone, for a row that has one.
    desktop: Option<Duration>,
    /// How often their threads went to sleep.
    sleeps: u64,
    threads: BTreeMap<u32, Thread>,
    /// The machine's other processes.
    others: BTreeMap<u32, Process>,
}

/// What a thread or a process did between two readings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub name: String,
    pub cpu: Duration,
    /// How often it was woken: for a process, not counted.
    pub wakes: u64,
}

/// What passed between two readings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passed {
    /// The CPU time of the apps, the window server and the desktop.
    pub window: Duration,
    /// The desktop's part of it, where it ran at both readings.
    pub desktop: Option<Duration>,
    /// The CPU time of the whole machine, without this program.
    pub machine: Duration,
    /// How often the threads of all three were woken.
    pub wakes: u64,
    /// Each thread of theirs that ran and is still there, the one that ran
    /// the most first.
    pub threads: Vec<Ran>,
    /// Each other process that ran, the one that ran the most first. The
    /// rest of the machine's time was the kernel's.
    pub others: Vec<Ran>,
}

impl Passed {
    /// What passed more than in `other`, as long a time without what this
    /// one had. The desktop's part is not told apart: what it does by the
    /// clock would be most of it.
    pub fn beyond(&self, other: &Passed) -> Passed {
        Passed {
            window: self.window.saturating_sub(other.window),
            machine: self.machine.saturating_sub(other.machine),
            ..Passed::default()
        }
    }
}

impl Reading {
    /// The times now, of the apps open on `stage`, its window server, its
    /// desktop and the machine.
    ///
    /// # Errors
    ///
    /// When one of them has ended.
    pub fn take(stage: &Stage) -> Result<Reading, String> {
        std::thread::sleep(LULL);
        let itself = std::process::id();
        let desktop = stage.shell().map(|shell| shell.process);
        let mut reading = Reading {
            at: desktop.map(|_| Instant::now()),
            machine: machine::busy()?,
            itself: machine::status(itself)?.cpu,
            others: machine::processes()?,
            ..Reading::default()
        };
        reading.others.remove(&itself);
        let servers = stage.window_server().iter().copied().chain(desktop);
        for process in stage.apps().into_iter().chain(servers) {
            reading.others.remove(&process);
            let status = machine::status(process)?;
            reading.window += status.cpu;
            if desktop == Some(process) {
                reading.desktop = Some(status.cpu);
            }
            reading.sleeps += status.sleeps;
            let threads = machine::threads(process)?;
            // A process that ended keeps its time until its parent asks how
            // it went, and would read as one that does nothing.
            if threads.is_empty() {
                let program = status.program.unwrap_or_default();
                return Err(format!("process {process}, {}, has ended", program.display()));
            }
            reading.threads.extend(threads.into_iter().map(|thread| (thread.number, thread)));
        }
        Ok(reading)
    }

    /// What passed since `before`.
    pub fn since(&self, before: &Reading) -> Passed {
        let threads = self.threads.iter().map(|(number, thread)| {
            let had = before.threads.get(number).map(|had| (had.cpu, had.sleeps));
            let (cpu, sleeps) = had.unwrap_or_default();
            Ran {
                name: thread.name.clone(),
                cpu: thread.cpu.saturating_sub(cpu),
                wakes: thread.sleeps.saturating_sub(sleeps),
            }
        });
        let others = self.others.iter().map(|(number, process)| {
            let had = before.others.get(number).map_or_default(|had| had.cpu);
            Ran { name: process.name.clone(), cpu: process.cpu.saturating_sub(had), wakes: 0 }
        });
        let machine = self.machine.saturating_sub(before.machine);
        Passed {
            window: self.window.saturating_sub(before.window),
            desktop: self.desktop.zip(before.desktop).map(|(now, then)| now.saturating_sub(then)),
            machine: machine.saturating_sub(self.itself.saturating_sub(before.itself)),
            wakes: self.sleeps.saturating_sub(before.sleeps),
            threads: ran(threads),
            others: ran(others),
        }
    }
}

/// Those of `all` that ran, the one that ran the most first.
fn ran(all: impl Iterator<Item = Ran>) -> Vec<Ran> {
    let mut ran: Vec<Ran> = all.filter(|ran| !ran.cpu.is_zero()).collect();
    ran.sort_by(|one, other| other.cpu.cmp(&one.cpu).then_with(|| one.name.cmp(&other.name)));
    ran
}

/// Waits until everything a row did is done, and reads the times then.
///
/// # Errors
///
/// When the apps or the window server still ran in the last second, or one
/// of them has ended.
pub fn settled(stage: &Stage) -> Result<Reading, String> {
    if stage.shell().is_some() {
        return quiet(stage);
    }
    std::thread::sleep(AFTER.saturating_sub(STILL));
    let near = Reading::take(stage)?;
    std::thread::sleep(STILL);
    let end = Reading::take(stage)?;
    still(&end.since(&near)).map(|()| end)
}

/// As [`settled`], after the steps that began at the reading `before`, as
/// which a row with the desktop is read.
///
/// # Errors
///
/// As [`settled`].
pub fn settled_since(stage: &Stage, before: &Reading) -> Result<Reading, String> {
    let Some(began) = before.at.filter(|_| stage.shell().is_some()) else {
        return settled(stage);
    };
    let at = began + minutes(began.elapsed() + AFTER);
    std::thread::sleep(at.saturating_duration_since(Instant::now()).saturating_sub(NEAR));
    let (end, near) = between(stage, at)?;
    still(&near).map(|()| end)
}

/// The least number of whole minutes that `span` fits in.
fn minutes(span: Duration) -> Duration {
    let whole = span.as_nanos().div_ceil(MINUTE.as_nanos());
    MINUTE * u32::try_from(whole).unwrap_or(u32::MAX)
}

/// A first reading with the desktop, once it and the rest are done and at a
/// moment with nothing near it.
fn quiet(stage: &Stage) -> Result<Reading, String> {
    std::thread::sleep(AFTER.saturating_sub(NEAR));
    let mut why = String::new();
    for _ in 0..LOOKS {
        let (reading, near) = between(stage, Instant::now() + NEAR)?;
        match still(&near) {
            Ok(()) => return Ok(reading),
            Err(ran) => why = ran,
        }
    }
    Err(why)
}

/// The reading at the moment `at`, which is [`NEAR`] from now, and what
/// passed from now until as long after it.
fn between(stage: &Stage, at: Instant) -> Result<(Reading, Passed), String> {
    let first = Reading::take(stage)?;
    std::thread::sleep(at.saturating_duration_since(Instant::now()));
    let reading = Reading::take(stage)?;
    std::thread::sleep(NEAR);
    Ok((reading, Reading::take(stage)?.since(&first)))
}

/// Whether nothing of the apps, the window server and the desktop ran in
/// `passed`, but for a thread that ended for want of work: a pool lets one go
/// that had none for a while. One that did some would have been started, or
/// woken, by a thread that is still there.
fn still(passed: &Passed) -> Result<(), String> {
    if passed.wakes == 0 && passed.threads.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = passed.threads.iter().map(|ran| ran.name.as_str()).collect();
    Err(format!(
        "{} woke {} times {AFTER:?} after the last step, so its count has no end",
        if names.is_empty() { "a thread".to_owned() } else { names.join(", ") },
        passed.wakes
    ))
}

/// Does `step` `count` times, each `every` after the one before began, or as
/// soon as that one has ended. A late step puts off those after it, so that
/// two never come at once.
///
/// # Errors
///
/// The first step's that fails.
pub fn pace(
    count: u32,
    every: Duration,
    mut step: impl FnMut(u32) -> Result<(), String>,
) -> Result<(), String> {
    for number in 0..count {
        let began = Instant::now();
        step(number)?;
        std::thread::sleep(every.saturating_sub(began.elapsed()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn of(name: &str, cpu: u64, wakes: u64) -> Ran {
        Ran { name: name.into(), cpu: ms(cpu), wakes }
    }

    fn reading(
        machine: u64,
        itself: u64,
        window: u64,
        sleeps: u64,
        threads: &[(u32, &str, u64, u64)],
    ) -> Reading {
        let threads = threads.iter().map(|&(number, name, cpu, sleeps)| {
            (number, Thread { number, name: name.into(), cpu: ms(cpu), sleeps })
        });
        Reading {
            machine: ms(machine),
            itself: ms(itself),
            window: ms(window),
            sleeps,
            threads: threads.collect(),
            ..Reading::default()
        }
    }

    #[test]
    fn the_machines_time_is_without_this_programs() {
        let before = reading(100, 10, 50, 5, &[]);
        let after = reading(190, 30, 80, 9, &[]);
        let passed = after.since(&before);
        assert_eq!((passed.window, passed.machine, passed.wakes), (ms(30), ms(70), 4));
    }

    #[test]
    fn a_thread_that_began_or_ended_between_two_readings_is_told_apart_by_its_number() {
        let first = [(1, "speed-notes", 5, 8), (2, "pool", 9, 1), (3, "idle", 1, 1)];
        let then = [(1, "speed-notes", 7, 11), (3, "idle", 1, 1), (4, "pool", 4, 2)];
        let (before, after) = (reading(0, 0, 0, 0, &first), reading(0, 0, 0, 0, &then));
        assert_eq!(after.since(&before).threads, [of("pool", 4, 2), of("speed-notes", 2, 3)]);
    }

    #[test]
    fn the_other_processes_that_ran_are_named_the_most_first() {
        let others = |list: &[(u32, &str, u64)]| Reading {
            others: list
                .iter()
                .map(|&(number, name, cpu)| (number, Process { name: name.into(), cpu: ms(cpu) }))
                .collect(),
            ..Reading::default()
        };
        let before = others(&[(1, "spark", 5), (2, "logd", 5), (3, "timed", 1)]);
        let after = others(&[(1, "spark", 5), (2, "logd", 7), (3, "timed", 9), (4, "logturn", 3)]);
        let named = [of("timed", 8, 0), of("logturn", 3, 0), of("logd", 2, 0)];
        assert_eq!(after.since(&before).others, named);
    }

    #[test]
    fn the_desktops_part_is_told_where_it_ran_at_both_readings() {
        let of = |desktop| Reading { desktop, ..Reading::default() };
        assert_eq!(of(Some(ms(9))).since(&of(Some(ms(4)))).desktop, Some(ms(5)));
        assert_eq!(of(Some(ms(9))).since(&of(None)).desktop, None);
    }

    #[test]
    fn what_passed_beyond_another_is_never_less_than_nothing() {
        let of = |window, machine| Passed {
            window: ms(window),
            machine: ms(machine),
            ..Passed::default()
        };
        assert_eq!(of(9, 10).beyond(&of(4, 5)), of(5, 5));
        assert_eq!(of(4, 5).beyond(&of(9, 3)), of(0, 2));
    }

    #[test]
    fn readings_with_the_desktop_are_whole_minutes_apart() {
        let of = |seconds| minutes(Duration::from_secs(seconds)).as_secs();
        assert_eq!([1, 59, 60, 61, 125].map(of), [60, 60, 60, 120, 180]);
    }

    #[test]
    fn a_row_that_still_runs_has_no_count() {
        assert_eq!(still(&Passed { machine: ms(3), ..Passed::default() }), Ok(()));
        let ran = Passed {
            wakes: 2,
            window: ms(1),
            threads: vec![of("render", 1, 2)],
            ..Passed::default()
        };
        assert!(still(&ran).unwrap_err().starts_with("render woke 2 times 35s after"));
        assert!(still(&Passed { wakes: 1, ..Passed::default() }).is_err());
    }

    #[test]
    fn a_pools_thread_that_ends_for_want_of_work_is_no_row_that_still_runs() {
        let (all, left) =
            ([(1, "speed-notes", 5, 8), (2, "blocking", 9, 3)], [(1, "speed-notes", 5, 8)]);
        let (near, end) = (reading(20, 0, 14, 11, &all), reading(21, 0, 15, 8, &left));
        assert_eq!(still(&end.since(&near)), Ok(()));
    }

    #[test]
    fn steps_keep_their_distance_and_the_first_failure_ends_them() {
        let began = Instant::now();
        let mut done = Vec::new();
        pace(3, ms(5), |number| {
            done.push(number);
            Ok(())
        })
        .unwrap();
        assert_eq!(done, [0, 1, 2]);
        assert!(began.elapsed() >= ms(15));
        let failed = pace(3, ms(0), |number| if number == 1 { Err("no".into()) } else { Ok(()) });
        assert_eq!(failed, Err("no".to_owned()));
    }
}
