// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `/proc` says of an app's processes: which they are, the CPU time
//! and the wake-ups of their threads, and their memory. The parsing is
//! plain functions of the files' text.

use std::collections::BTreeMap;
use std::time::Duration;

/// The parent and the process group of a process, from `/proc/PID/stat`.
/// The command's name, in parentheses, may hold spaces and parentheses.
pub fn parent_and_group(stat: &str) -> Option<(u32, u32)> {
    let mut fields = stat.get(stat.rfind(')')? + 1..)?.split_whitespace().skip(1);
    Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
}

/// Of `processes`, each with its parent and group: those of the app whose
/// first process is `leader`, which are its group and whatever descends
/// from it.
pub fn members(processes: &BTreeMap<u32, (u32, u32)>, leader: u32) -> Vec<u32> {
    let descends = |mut pid: u32| {
        // A chain no longer than the list cannot go round.
        for _ in 0..processes.len() {
            match processes.get(&pid) {
                Some(&(_, group)) if group == leader => return true,
                Some(&(parent, _)) if parent == leader => return true,
                Some(&(parent, _)) => pid = parent,
                None => return false,
            }
        }
        false
    };
    processes.keys().copied().filter(|&pid| pid == leader || descends(pid)).collect()
}

/// The processes of the app whose first process is `leader`, which runs or
/// ran.
pub fn family(leader: u32) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    let processes = entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            Some((pid, parent_and_group(&stat)?))
        })
        .collect();
    members(&processes, leader)
}

/// What the threads of some processes did so far, by the thread's number:
/// its CPU time, and how often it went to sleep.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Threads(BTreeMap<u32, (Duration, u64)>);

impl Threads {
    /// Those of the processes `pids` now. A thread that ends while it is
    /// read is left out.
    pub fn of(pids: &[u32]) -> Threads {
        let mut threads = BTreeMap::new();
        for pid in pids {
            let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/task")) else { continue };
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                let read = |file: &str| std::fs::read_to_string(path.join(file)).ok();
                let number = entry.file_name().to_str().and_then(|name| name.parse().ok());
                let (Some(number), Some(ran), Some(status)) =
                    (number, read("schedstat"), read("status"))
                else {
                    continue;
                };
                if let (Some(cpu), Some(sleeps)) = (cpu_time(&ran), sleeps(&status)) {
                    threads.insert(number, (cpu, sleeps));
                }
            }
        }
        Threads(threads)
    }

    /// The CPU time and the wake-ups since `before`. A thread that began
    /// since counts whole; what one that ended did is lost.
    pub fn since(&self, before: &Threads) -> (Duration, u64) {
        self.0.iter().fold((Duration::ZERO, 0), |(cpu, wakes), (number, &(ran, slept))| {
            let (had, had_slept) = before.0.get(number).copied().unwrap_or_default();
            (cpu + ran.saturating_sub(had), wakes + slept.saturating_sub(had_slept))
        })
    }
}

/// The time on a CPU: the first number of `schedstat`, in nanoseconds.
fn cpu_time(schedstat: &str) -> Option<Duration> {
    schedstat.split_whitespace().next()?.parse().ok().map(Duration::from_nanos)
}

/// The value of the line `name:` of a file of such lines.
fn field(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
    line.split_whitespace().next()?.parse().ok()
}

/// How often a thread gave up the CPU of itself, from its `status`.
fn sleeps(status: &str) -> Option<u64> {
    field(status, "voluntary_ctxt_switches")
}

/// A process's memory, in KiB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The pages it alone holds, with those of them that are swapped out.
    pub private: u64,
    /// The pages it shares.
    pub shared: u64,
    /// The private pages and its share of the shared ones.
    pub proportional: u64,
}

/// The memory `smaps_rollup` says.
pub fn memory_of(rollup: &str) -> Option<Memory> {
    let kib = |name| field(rollup, name);
    Some(Memory {
        private: kib("Private_Clean")? + kib("Private_Dirty")? + kib("Swap")?,
        shared: kib("Shared_Clean")? + kib("Shared_Dirty")?,
        proportional: kib("Pss")?,
    })
}

/// The memory of the processes `pids`, summed: a page that two of them
/// share counts twice as shared and once as proportional.
pub fn memory(pids: &[u32]) -> Result<Memory, String> {
    let mut sum = Memory::default();
    for pid in pids {
        let file = format!("/proc/{pid}/smaps_rollup");
        // A process that ended since it was listed holds nothing.
        let Ok(rollup) = std::fs::read_to_string(&file) else { continue };
        let Some(memory) = memory_of(&rollup) else {
            // A process that has exited and waits to be reaped has no pages.
            continue;
        };
        sum.private += memory.private;
        sum.shared += memory.shared;
        sum.proportional += memory.proportional;
    }
    if sum == Memory::default() {
        return Err("the app has no memory to read: it has ended".into());
    }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_line_is_read_past_a_name_with_parentheses() {
        assert_eq!(parent_and_group("12 (a) b (c) S 3 7 7 0"), Some((3, 7)));
        assert_eq!(parent_and_group("12 S 3"), None);
    }

    #[test]
    fn an_app_is_its_group_and_its_descendants() {
        // 10 leads; 11 is in its group but handed to 1; 12 and 13 have
        // groups of their own beneath it; 20 is another's.
        let list = [(1, (0, 1)), (10, (1, 10)), (11, (1, 10)), (12, (10, 12)), (13, (12, 13))];
        let mut processes = BTreeMap::from(list);
        processes.insert(20, (1, 20));
        assert_eq!(members(&processes, 10), [10, 11, 12, 13]);
    }

    #[test]
    fn what_passed_counts_new_threads_whole() {
        let at = |list: &[(u32, u64, u64)]| {
            let thread = |&(number, ms, sleeps): &(u32, u64, u64)| {
                (number, (Duration::from_millis(ms), sleeps))
            };
            Threads(list.iter().map(thread).collect())
        };
        let before = at(&[(1, 5, 10), (2, 9, 3)]);
        let after = at(&[(1, 8, 12), (3, 4, 1)]);
        assert_eq!(after.since(&before), (Duration::from_millis(7), 3));
    }

    #[test]
    fn the_files_of_proc_are_read() {
        assert_eq!(cpu_time("1500 20 3\n"), Some(Duration::from_nanos(1500)));
        let status = "Name:\tx\nvoluntary_ctxt_switches:\t41\nnonvoluntary_ctxt_switches:\t7\n";
        assert_eq!(sleeps(status), Some(41));
        let rollup = "00-ff ---p [rollup]\nRss: 90 kB\nPss: 50 kB\nShared_Clean: 30 kB\n\
                      Shared_Dirty: 10 kB\nPrivate_Clean: 8 kB\nPrivate_Dirty: 40 kB\n\
                      Swap: 2 kB\nSwapPss: 2 kB\n";
        assert_eq!(memory_of(rollup), Some(Memory { private: 50, shared: 40, proportional: 50 }));
        assert_eq!(memory_of("Rss: 1 kB\n"), None);
    }

    #[test]
    fn this_programs_threads_are_counted() {
        let pid = std::process::id();
        assert!(family(pid).contains(&pid));
        assert!(!Threads::of(&[pid]).0.is_empty());
        assert!(memory(&[pid]).unwrap().private > 0);
    }
}
