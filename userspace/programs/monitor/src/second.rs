// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the computer did between two readings, about a second apart: the
//! rates of its parts and of each program. All that shows is made of these,
//! so that the sentence, the tiles and the list never tell different things.
//!
//! A counter that went back, a part that came or went, and a number that did
//! not read give `None`, never zero. Two readings that lie far apart, as when
//! the computer slept or the window was covered, give no second at all.

use std::collections::HashMap;
use std::time::Duration;

use crate::programs::ProgramId;
use crate::read::{Disk, Heat, Memory, Process, Reading, Volume};

/// The longest that two readings lie apart, and the shortest: rates over less
/// say more of the reading than of the computer.
const LONGEST: Duration = Duration::from_secs(5);
const SHORTEST: Duration = Duration::from_millis(50);

/// How much of a second work waited for each part, from 0 to 1. The kernel
/// does not count it, so each is `None`, and the sentence is made of how busy
/// the parts are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waited {
    pub processor: Option<f64>,
    pub memory: Option<f64>,
    pub disk: Option<f64>,
}

/// What a program used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Used {
    pub program: ProgramId,
    /// Of all processors together, from 0 to 1.
    pub processor: f64,
    /// Its bytes in memory.
    pub memory: u64,
    /// Bytes a second, read and written.
    pub disk: f64,
}

/// The busiest disk.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskUse {
    /// The share of the time with a request in flight.
    pub busy: f64,
    /// Bytes a second, read and written.
    pub rate: f64,
}

/// The network's cards together, in bytes a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetworkUse {
    pub down: f64,
    pub up: f64,
    /// What the fastest card can do.
    pub speed: Option<f64>,
}

/// What the computer did in a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Second {
    /// The time since the kernel started.
    pub at: Duration,
    pub cores: u32,
    /// The share of the time that the processors worked.
    pub processor: Option<f64>,
    pub hertz: Option<f64>,
    pub memory: Option<Memory>,
    /// Bytes a second that went to swap and came back.
    pub swapping: Option<f64>,
    pub disk: Option<DiskUse>,
    pub network: Option<NetworkUse>,
    pub heat: Option<Heat>,
    pub fan: Option<u32>,
    pub watts: Option<f64>,
    pub volumes: Vec<Volume>,
    pub waited: Waited,
    /// The programs, in no order.
    pub used: Vec<Used>,
}

impl Second {
    /// What the computer did from `before` to `now`, whose processes are of
    /// the programs `of`; none when the two lie too far apart, or too near.
    pub fn between(
        before: &Reading,
        now: &Reading,
        of: &HashMap<u64, ProgramId>,
    ) -> Option<Second> {
        let time = Duration::from_nanos(now.at_ns.checked_sub(before.at_ns)?);
        if !(SHORTEST..=LONGEST).contains(&time) {
            return None;
        }
        let seconds = time.as_secs_f64();
        let grew = |before: Option<u64>, now: Option<u64>| Some(now?.checked_sub(before?)? as f64);
        let busy = grew(before.busy_ns, now.busy_ns);
        let all = busy.zip(grew(before.idle_ns, now.idle_ns)).map(|(busy, idle)| busy + idle);
        let share = busy.zip(all).filter(|&(_, all)| all > 0.0).map(|(busy, all)| busy / all);
        let network = before.network.zip(now.network).and_then(|(was, is)| {
            Some(NetworkUse {
                down: is.received.checked_sub(was.received)? as f64 / seconds,
                up: is.sent.checked_sub(was.sent)? as f64 / seconds,
                speed: is.speed.map(|speed| speed as f64),
            })
        });
        Some(Second {
            at: Duration::from_nanos(now.at_ns),
            cores: now.cores,
            processor: share,
            hertz: now.hertz,
            memory: now.memory,
            swapping: grew(before.swapped, now.swapped).map(|bytes| bytes / seconds),
            disk: busiest(&before.disks, &now.disks, seconds),
            network,
            heat: now.heat,
            fan: now.fan,
            watts: now.watts,
            volumes: now.volumes.clone(),
            waited: Waited::default(),
            used: used(before, now, of, seconds),
        })
    }

    /// Lets go of what is only told of the last half minute: of the programs
    /// it keeps those that have much of a core to themselves. Ten minutes of
    /// some thousand programs are a hundred megabytes.
    pub fn grows_old(&mut self) {
        let cores = f64::from(self.cores.max(1));
        self.used.retain(|used| used.processor * cores >= 0.5);
        self.used.shrink_to_fit();
        self.volumes = Vec::new();
    }
}

/// The disk that was busy for longest, with what all disks moved.
fn busiest(before: &[Disk], now: &[Disk], seconds: f64) -> Option<DiskUse> {
    let moved = |disk: &Disk| {
        let was = before.iter().find(|was| was.name == disk.name)?;
        let busy = disk.busy_ms.checked_sub(was.busy_ms)? as f64 / 1000.0 / seconds;
        Some((busy.min(1.0), disk.bytes.checked_sub(was.bytes)? as f64 / seconds))
    };
    now.iter().filter_map(moved).fold(None, |all, (busy, rate)| match all {
        None => Some(DiskUse { busy, rate }),
        Some(all) => Some(DiskUse { busy: all.busy.max(busy), rate: all.rate + rate }),
    })
}

/// What each program used. The numbers of processes are never given twice
/// while the kernel runs, so one that both readings have is the same process.
fn used(before: &Reading, now: &Reading, of: &HashMap<u64, ProgramId>, seconds: f64) -> Vec<Used> {
    let was: HashMap<u64, &Process> = before.processes.iter().map(|p| (p.number, p)).collect();
    let cores = f64::from(now.cores.max(1));
    let mut all: HashMap<ProgramId, Used> = HashMap::new();
    for process in &now.processes {
        let Some(&program) = of.get(&process.number) else { continue };
        let (cpu, disk) = match was.get(&process.number) {
            Some(was) => (was.cpu_ns, was.disk),
            // All that a process used since it began is of this second.
            None if process.started_ns >= before.at_ns => (0, 0),
            None => (process.cpu_ns, process.disk),
        };
        let used = Used { program, processor: 0.0, memory: 0, disk: 0.0 };
        let used = all.entry(program).or_insert(used);
        let cpu = process.cpu_ns.saturating_sub(cpu) as f64 / 1e9;
        used.processor = (used.processor + cpu / seconds / cores).min(1.0);
        used.memory = used.memory.saturating_add(process.resident);
        used.disk += process.disk.saturating_sub(disk) as f64 / seconds;
    }
    all.into_values().collect()
}

/// The middle of `values`, of which each is one second's.
pub fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0_u32), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| sum / f64::from(count))
}

/// What each program used in the middle of `seconds`, where a program that a
/// second does not have used nothing in it. Its memory is that of the last.
pub fn middle(seconds: &[Second]) -> Vec<Used> {
    let Some(last) = seconds.last() else { return Vec::new() };
    let count = seconds.len() as f64;
    let mut sums: HashMap<ProgramId, (f64, f64)> = HashMap::new();
    for used in seconds.iter().flat_map(|second| &second.used) {
        let (processor, disk) = sums.entry(used.program).or_default();
        *processor += used.processor;
        *disk += used.disk;
    }
    let middle = |used: &Used| {
        let (processor, disk) = sums.get(&used.program).copied().unwrap_or_default();
        Used { processor: processor / count, disk: disk / count, ..*used }
    };
    last.used.iter().map(middle).collect()
}
