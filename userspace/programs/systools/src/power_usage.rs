// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `power usage`: what the machine draws, how much its processors rest, and
//! which programs keep them from it (power(8), ADR 1186).
//!
//! It reads the kernel's counters, waits, and reads them again: each
//! process's time on the processors and how often it waited
//! (`/processes/N/status`), each processor's stays in its idle states
//! (`/kernel/devices/system/cpu/cpuN/cpuidle`), the battery, and, as root
//! alone may, the energy the processors count of themselves
//! (`/kernel/class/powercap`).
//!
//! A program costs power by the time it computes and by how often it wakes
//! a processor that rested. A wait that ends is counted as a wake-up,
//! which it is unless the processor had other work. Nothing measures what
//! one program draws, so its share is an estimate: its computing and its
//! wake-ups, these at [`WAKE_NS`] each, out of those of every program.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use radix_abi::process::{self, ClockKind};
use radix_abi::startup::SLOT_PROCESS;
use serde::Serialize;
use supplies::{Charge, words};

use crate::proc;
use crate::sys::{SYS, status_name};
use crate::util::{self, Fail, fail};

/// How long it counts unless told otherwise, in seconds.
pub const SECONDS: u64 = 10;

/// How many programs it lists unless told to list all.
const LISTED: usize = 15;

/// The processor time a wake-up counts as in a program's share, in
/// nanoseconds: leaving a deep idle state and going back to one costs about
/// what this much computing does.
const WAKE_NS: u64 = 100_000;

/// From how many seconds on the energy left in the battery says what the
/// machine drew, and no longer the power it says it gives: that is right
/// for the moment, and the energy moves in steps of a few seconds' worth.
const BY_ENERGY: f64 = 300.0;

/// How often the energy counters are read during a long count: one of a
/// server's starts again after a few minutes, and two readings cannot tell
/// how often it did.
const ENERGY_EVERY: Duration = Duration::from_secs(60);

/// The processors' folders.
const PROCESSORS: &str = "/kernel/devices/system/cpu";

/// The processors' energy counters.
const POWERCAP: &str = "/kernel/class/powercap";

/// What the counters said at one moment.
struct Counted {
    /// The time by the clock that stands while the machine sleeps, as its
    /// programs do.
    at: Instant,
    /// The time since the machine started, with what it slept, during which
    /// it draws power too.
    since_start: Duration,
    charge: Option<Charge>,
    /// Each process by its number.
    processes: BTreeMap<u64, Work>,
    idle: Idle,
}

/// Each package's energy counter with where it starts again, in microjoules.
type Energy = Vec<(u64, u64)>;

/// What a process has done.
#[derive(Clone, Debug, Default)]
struct Work {
    name: String,
    cpu_ns: u64,
    waits: u64,
}

/// What the processors' idle states count together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Idle {
    /// How often a processor began to rest.
    rests: u64,
    /// How long they rested, in microseconds.
    rested_us: u64,
    /// How many processors there are.
    processors: u64,
}

/// What a program used.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Program {
    pub name: String,
    /// How many processes of that name there were at the end.
    pub processes: usize,
    pub wakes_per_second: f64,
    /// Its time on the processors, in percent of one of them.
    pub cpu_percent: f64,
    /// Its part of what the programs cost, in percent.
    pub share_percent: f64,
    /// That part of what the processors used, in watts, if that is known.
    pub watts: Option<f64>,
}

/// What `power usage` found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Usage {
    pub seconds: f64,
    pub on_battery: bool,
    /// What the machine drew from its battery, in watts, if it says.
    pub battery_watts: Option<f64>,
    /// How long the battery lasts at that, in seconds.
    pub battery_seconds: Option<u64>,
    /// What the processors used, in watts, if they count it and root asks.
    pub processor_watts: Option<f64>,
    /// How much of the time the processors rested, in percent.
    pub rested_percent: Option<f64>,
    /// How often one of them woke.
    pub wakes_per_second: Option<f64>,
    /// The programs, the one that costs the most power first.
    pub programs: Vec<Program>,
}

/// Counts for `seconds`, and says what was used.
///
/// # Errors
///
/// If the processes cannot be listed.
pub fn measure(seconds: u64) -> Result<Usage, Fail> {
    let before = count()?;
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut last = energy(Path::new(POWERCAP));
    let mut energy_uj = Some(0);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        thread::sleep(left.min(ENERGY_EVERY));
        let next = energy(Path::new(POWERCAP));
        energy_uj = energy_uj.zip(energy_used(&last, &next)).map(|(all, more)| all + more);
        last = next;
    }
    let after = count()?;
    Ok(compare(&before, &after, energy_uj))
}

/// Reads every counter once, but for this process's own.
fn count() -> Result<Counted, Fail> {
    let me = u64::from(std::process::id());
    let processes = proc::processes().map_err(|err| util::failed(&proc::PROC, err))?;
    let processes = processes
        .into_iter()
        .filter(|process| process.number != me)
        .map(|process| {
            let work = Work {
                cpu_ns: process.cpu_ns(),
                waits: process.voluntary_switches,
                name: process.name,
            };
            (process.number, work)
        })
        .collect();
    let since_start = process::clock(&SYS, SLOT_PROCESS, ClockKind::Boottime)
        .map_err(|status| fail(format!("cannot read the clock: {}", status_name(status.0))))?;
    Ok(Counted {
        at: Instant::now(),
        since_start: Duration::from_nanos(since_start.ns),
        charge: supplies::charge(Path::new(supplies::POWER_SUPPLY)),
        processes,
        idle: idle(Path::new(PROCESSORS)),
    })
}

/// The number in the file at `path`.
fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The folders in `folder` whose name is `start` and a number.
fn numbered(folder: &Path, start: &str) -> Vec<std::path::PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<_> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let rest = name.to_str().and_then(|name| name.strip_prefix(start));
            rest.is_some_and(|rest| rest.parse::<u32>().is_ok())
        })
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// What the idle states of the processors in `folder` count.
fn idle(folder: &Path) -> Idle {
    let mut idle = Idle::default();
    for processor in numbered(folder, "cpu") {
        let states = numbered(&processor.join("cpuidle"), "state");
        idle.processors += u64::from(!states.is_empty());
        for state in states {
            idle.rests += number(&state.join("usage")).unwrap_or(0);
            idle.rested_us += number(&state.join("time")).unwrap_or(0);
        }
    }
    idle
}

/// What the packages in `folder` have used; nothing where they count
/// nothing, or for a user who may not read it.
fn energy(folder: &Path) -> Energy {
    numbered(folder, "intel-rapl:")
        .iter()
        .filter(|zone| {
            fs::read_to_string(zone.join("name")).is_ok_and(|name| name.starts_with("package-"))
        })
        .filter_map(|zone| {
            Some((number(&zone.join("energy_uj"))?, number(&zone.join("max_energy_range_uj"))?))
        })
        .collect()
}

/// What the packages used from the reading `first` to `last`, in
/// microjoules; none where nothing counts it.
fn energy_used(first: &Energy, last: &Energy) -> Option<u64> {
    let used = |(&(first, _), &(last, range)): (&(u64, u64), &(u64, u64))| {
        if last >= first { last - first } else { last + range.saturating_sub(first) }
    };
    (!last.is_empty() && first.len() == last.len()).then(|| first.iter().zip(last).map(used).sum())
}

/// What was used from `before` to `after`, in which the processors used
/// `energy_uj` microjoules, if they count them.
fn compare(before: &Counted, after: &Counted, energy_uj: Option<u64>) -> Usage {
    let seconds = after.at.duration_since(before.at).as_secs_f64().max(0.001);
    let a_second = |count: u64| count as f64 / seconds;
    // Energy goes on being used while the machine sleeps.
    let with_sleep =
        after.since_start.saturating_sub(before.since_start).as_secs_f64().max(seconds);
    let charge = after.charge.filter(|charge| !charge.on_mains);
    // Both ends on the battery.
    let battery_uw = before.charge.filter(|charge| !charge.on_mains).and_then(|first| {
        let last = charge?;
        let by_energy = (with_sleep >= BY_ENERGY)
            .then(|| Some(first.energy_uwh?.saturating_sub(last.energy_uwh?)))
            .flatten()
            .map(|used| (used as f64 * 3600.0 / with_sleep) as u64);
        let by_power = || Some(first.power_uw?.midpoint(last.power_uw?));
        by_energy.filter(|&power| power > 0).or_else(by_power).filter(|&power| power > 0)
    });
    let battery_seconds = battery_uw
        .and_then(|power| charge?.energy_uwh.map(|energy| energy.saturating_mul(3600) / power));
    let rested = (after.idle.processors > 0).then(|| {
        let us = after.idle.rested_us.saturating_sub(before.idle.rested_us) as f64;
        (us / 10_000.0 / seconds / after.idle.processors as f64).min(100.0)
    });
    let wakes = (after.idle.processors > 0)
        .then(|| a_second(after.idle.rests.saturating_sub(before.idle.rests)));
    let processor_watts = energy_uj.map(|used| used as f64 / 1e6 / with_sleep);
    Usage {
        seconds,
        on_battery: charge.is_some(),
        battery_watts: battery_uw.map(|power| power as f64 / 1e6),
        battery_seconds,
        processor_watts,
        rested_percent: rested,
        wakes_per_second: wakes,
        programs: programs(&before.processes, &after.processes, seconds, processor_watts),
    }
}

/// What each program did in `seconds`, in which the processors used
/// `watts`; those that did nothing left out, the costliest first.
fn programs(
    before: &BTreeMap<u64, Work>,
    after: &BTreeMap<u64, Work>,
    seconds: f64,
    watts: Option<f64>,
) -> Vec<Program> {
    // Processes, waits and nanoseconds, by name.
    let mut used: BTreeMap<&str, (usize, u64, u64)> = BTreeMap::new();
    for (process, work) in after {
        // One of the same number and another name is another process.
        let first = before.get(process).filter(|first| first.name == work.name);
        let (cpu, waits) = first.map_or((0, 0), |first| (first.cpu_ns, first.waits));
        let entry = used.entry(&work.name).or_default();
        entry.0 += 1;
        entry.1 += work.waits.saturating_sub(waits);
        entry.2 += work.cpu_ns.saturating_sub(cpu);
    }
    let mut used: Vec<_> =
        used.into_iter().filter(|(_, (_, waits, cpu))| waits + cpu > 0).collect();
    let cost = |waits: u64, cpu: u64| cpu.saturating_add(waits.saturating_mul(WAKE_NS));
    used.sort_by_key(|&(_, (_, waits, cpu))| std::cmp::Reverse(cost(waits, cpu)));
    let all: u64 = used.iter().map(|&(_, (_, waits, cpu))| cost(waits, cpu)).sum();
    used.into_iter()
        .map(|(name, (processes, waits, cpu))| {
            let share = cost(waits, cpu) as f64 / all as f64;
            Program {
                name: name.to_string(),
                processes,
                wakes_per_second: waits as f64 / seconds,
                cpu_percent: cpu as f64 / 1e7 / seconds,
                share_percent: share * 100.0,
                watts: watts.map(|watts| watts * share),
            }
        })
        .collect()
}

/// `usage` as lines to read, with every program for `all`.
pub fn shown(usage: &Usage, all: bool) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(match (usage.on_battery, usage.battery_watts) {
        (true, Some(watts)) => {
            let left = usage
                .battery_seconds
                .map_or_default(|left| format!(": it lasts {} at that", words::about(left)));
            format!("The machine drew {watts:.1} W from its battery{left}.")
        }
        (true, None) => "The battery does not say how much the machine draws.".to_string(),
        (false, _) => {
            "The machine is plugged in, so nothing says how much all of it draws.".to_string()
        }
    });
    if let Some(watts) = usage.processor_watts {
        lines.push(format!("Its processors used {watts:.1} W."));
    }
    if let (Some(rested), Some(wakes)) = (usage.rested_percent, usage.wakes_per_second) {
        let processors = if usage.processor_watts.is_some() { "They" } else { "Its processors" };
        lines.push(format!(
            "{processors} rested {rested:.0}% of the time, and woke {wakes:.0} times a second."
        ));
    }
    lines.push(String::new());
    let known = usage.processor_watts.is_some();
    let watts = if known { "  WATTS" } else { "" };
    lines.push(format!("{:>9}  {:>6}  {:>6}{watts}  PROGRAM", "WAKES/S", "CPU%", "SHARE%"));
    let most = if all { usize::MAX } else { LISTED };
    for program in usage.programs.iter().take(most) {
        let several =
            if program.processes > 1 { format!(" ({})", program.processes) } else { String::new() };
        let watts = program.watts.map_or_default(|watts| format!("  {watts:>5.2}"));
        lines.push(format!(
            "{:>9.1}  {:>6.1}  {:>6.1}{watts}  {}{several}",
            program.wakes_per_second, program.cpu_percent, program.share_percent, program.name
        ));
    }
    if usage.programs.len() > most {
        lines.push(format!("and {} that did less; --all lists them", usage.programs.len() - most));
    }
    lines
}

#[cfg(test)]
mod tests {
    use supplies::State;

    use super::*;

    fn work(name: &str, cpu_ms: u64, waits: u64) -> Work {
        Work { name: name.into(), cpu_ns: cpu_ms * 1_000_000, waits }
    }

    fn discharging(power_uw: Option<u64>) -> Option<Charge> {
        Some(Charge {
            percent: 60,
            state: State::Discharging,
            on_mains: false,
            energy_uwh: Some(30_000_000),
            full_uwh: Some(50_000_000),
            power_uw,
        })
    }

    /// Two readings ten seconds apart.
    fn readings() -> (Counted, Counted) {
        let start = Instant::now();
        let before = Counted {
            at: start,
            since_start: Duration::from_secs(100),
            charge: discharging(Some(6_000_000)),
            processes: [
                (3, work("windowd", 1000, 500)),
                (7, work("logd", 10, 100)),
                (9, work("sh", 900, 40)),
            ]
            .into(),
            idle: Idle { rests: 1000, rested_us: 5_000_000, processors: 4 },
        };
        let after = Counted {
            at: start + Duration::from_secs(10),
            since_start: Duration::from_secs(110),
            charge: discharging(Some(8_000_000)),
            processes: [
                (3, work("windowd", 1150, 1100)),
                (7, work("logd", 10, 100)),
                // Another process with the number of the one that ended.
                (9, work("photos", 400, 20)),
                (12, work("photos", 100, 20)),
            ]
            .into(),
            idle: Idle { rests: 2420, rested_us: 43_800_000, processors: 4 },
        };
        (before, after)
    }

    #[test]
    fn two_readings_say_what_was_used() {
        let (before, after) = readings();
        let usage = compare(&before, &after, Some(20_000_000));
        assert_eq!(usage.battery_watts, Some(7.0));
        // 30 Wh at 7 W.
        assert_eq!(usage.battery_seconds, Some(15_428));
        // 20 J in 10 s.
        assert!((usage.processor_watts.unwrap() - 2.0).abs() < 0.001);
        assert!((usage.rested_percent.unwrap() - 97.0).abs() < 0.001);
        assert!((usage.wakes_per_second.unwrap() - 142.0).abs() < 0.001);
        let seen: Vec<_> = usage
            .programs
            .iter()
            .map(|p| (p.name.as_str(), p.processes, p.wakes_per_second, p.cpu_percent))
            .collect();
        // 500 ms and 40 wakes come before 150 ms and 600 of them; logd did
        // nothing.
        assert_eq!(seen, [("photos", 2, 4.0, 5.0), ("windowd", 1, 60.0, 1.5)]);
        // 504 ms and 210 ms of the 714 ms they cost.
        let share: Vec<_> = usage.programs.iter().map(|p| p.share_percent.round()).collect();
        assert_eq!(share, [71.0, 29.0]);
    }

    #[test]
    fn a_long_count_goes_by_the_energy_left() {
        let (before, mut after) = readings();
        after.at = before.at + Duration::from_mins(30);
        after.since_start = before.since_start + Duration::from_mins(30);
        // 2.5 Wh in half an hour, whatever power it says at the ends.
        after.charge = after.charge.map(|c| Charge { energy_uwh: Some(27_500_000), ..c });
        assert_eq!(compare(&before, &after, None).battery_watts, Some(5.0));
        // It slept on the way, and used that much in five hours.
        after.since_start = before.since_start + Duration::from_hours(5);
        let usage = compare(&before, &after, Some(1_800_000_000));
        assert_eq!((usage.battery_watts, usage.processor_watts), (Some(0.5), Some(0.1)));
        // A battery whose energy did not move says its power.
        after.charge = after.charge.map(|c| Charge { energy_uwh: Some(30_000_000), ..c });
        assert_eq!(compare(&before, &after, None).battery_watts, Some(7.0));
    }

    #[test]
    fn a_counter_that_started_again_is_counted_on() {
        let first = vec![(262_143_000_000, 262_143_999_938), (5, 100)];
        let last = vec![(19_000_062, 262_143_999_938), (8, 100)];
        assert_eq!(energy_used(&first, &last), Some(20_000_003));
        // Nothing counts it, or one of two answered once only.
        assert_eq!(energy_used(&vec![], &vec![]), None);
        assert_eq!(energy_used(&first, &vec![(8, 100)]), None);
    }

    #[test]
    fn what_it_found_reads_as_lines() {
        let (before, after) = readings();
        assert_eq!(
            shown(&compare(&before, &after, Some(20_000_000)), false),
            [
                "The machine drew 7.0 W from its battery: it lasts about 4 h 17 min at that.",
                "Its processors used 2.0 W.",
                "They rested 97% of the time, and woke 142 times a second.",
                "",
                "  WAKES/S    CPU%  SHARE%  WATTS  PROGRAM",
                "      4.0     5.0    70.6   1.41  photos (2)",
                "     60.0     1.5    29.4   0.59  windowd",
            ]
        );
    }

    #[test]
    fn a_plugged_in_machine_does_not_say_what_it_draws() {
        let (mut before, mut after) = readings();
        after.charge = after.charge.map(|charge| Charge { on_mains: true, ..charge });
        let usage = compare(&before, &after, None);
        assert_eq!(
            (usage.on_battery, usage.battery_watts, usage.processor_watts),
            (false, None, None)
        );
        let lines = shown(&usage, false);
        assert!(lines[0].starts_with("The machine is plugged in"));
        assert_eq!(lines[1], "Its processors rested 97% of the time, and woke 142 times a second.");
        assert_eq!(lines[3], "  WAKES/S    CPU%  SHARE%  PROGRAM");
        // Unplugged on the way, it drew nothing at first.
        after.charge = discharging(Some(8_000_000));
        before.charge = None;
        let usage = compare(&before, &after, None);
        assert_eq!((usage.on_battery, usage.battery_watts), (true, None));
    }

    #[test]
    fn the_kernels_files_are_added_up() {
        let folder = std::env::temp_dir().join(format!("power-usage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let put = |path: &str, text: &str| {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        for (cpu, state, usage, time) in
            [(0, 0, 10, 500), (0, 1, 5, 4000), (1, 0, 1, 20), (1, 1, 2, 300)]
        {
            put(&format!("cpu{cpu}/cpuidle/state{state}/usage"), &format!("{usage}\n"));
            put(&format!("cpu{cpu}/cpuidle/state{state}/time"), &format!("{time}\n"));
        }
        put("cpuidle/current_driver", "acpi_idle\n");
        assert_eq!(idle(&folder), Idle { rests: 18, rested_us: 4820, processors: 2 });
        for (zone, name) in [("0", "package-0"), ("0:0", "core"), ("1", "psys")] {
            put(&format!("intel-rapl:{zone}/name"), &format!("{name}\n"));
            put(&format!("intel-rapl:{zone}/energy_uj"), "77\n");
            put(&format!("intel-rapl:{zone}/max_energy_range_uj"), "100\n");
        }
        assert_eq!(energy(&folder), [(77, 100)]);
        fs::remove_file(folder.join("intel-rapl:0/energy_uj")).unwrap();
        assert_eq!(energy(&folder), []);
        fs::remove_dir_all(&folder).unwrap();
    }
}
