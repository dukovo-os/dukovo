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

/// An app's memory, in KiB, in the parts `dukui-speed` tells of its apps. The
/// kernel's own sums do not do: the system runs from a file system in memory,
/// whose pages it counts as private and changed, or as shared memory, though
/// they are the toolkits' programs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The pages with no file behind them, and those that were written of
    /// one: what a copy of the app costs. One that several of its processes
    /// hold counts once.
    pub private: u64,
    /// The pages of its program, its libraries and its other files, where
    /// another process holds one too, its share.
    pub program: u64,
    /// The memory it shares by a name of its own, which is its windows'
    /// pictures and what its processes hand each other.
    pub windows: u64,
}

/// What a process maps, from `/proc/PID/smaps`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Maps {
    /// Its share of the pages of files, in KiB.
    files: u64,
    /// The pages it has of each piece of shared memory, by its device and
    /// number, in KiB.
    shared: BTreeMap<String, u64>,
}

/// Reads the text of a `smaps`: a line for each mapping, and below it the
/// lines that count its pages.
fn maps_of(smaps: &str) -> Maps {
    /// The mapping that is read.
    enum Of {
        Nothing,
        File { share: u64 },
        Shared(String),
    }
    let mut maps = Maps::default();
    let mut of = Of::Nothing;
    for line in smaps.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            [name, value, "kB"] => {
                let kib = value.parse::<u64>().unwrap_or_default();
                match (&mut of, name) {
                    (Of::File { share }, "Pss:") => *share = kib,
                    // Pages of the mapping that were written are the
                    // process's own, and in `private`.
                    (Of::File { share }, "Anonymous:") => maps.files += share.saturating_sub(kib),
                    (Of::Shared(number), "Rss:") => {
                        *maps.shared.entry(number.clone()).or_default() += kib;
                    }
                    _ => {}
                }
            }
            [range, _, _, device, inode, ref path @ ..] if range.contains('-') => {
                of = match path.first() {
                    Some(path) if path.starts_with("/memfd:") || path.starts_with("/dev/shm/") => {
                        Of::Shared(format!("{device} {inode}"))
                    }
                    Some(path) if path.starts_with('/') => Of::File { share: 0 },
                    _ => Of::Nothing,
                };
            }
            _ => {}
        }
    }
    maps
}

/// The share of the pages with no file behind them that `smaps_rollup` says,
/// with those that are swapped out.
fn private_of(rollup: &str) -> Option<u64> {
    Some(field(rollup, "Pss_Anon")? + field(rollup, "SwapPss")?)
}

/// The memory of the processes `pids` together.
pub fn memory(pids: &[u32]) -> Result<Memory, String> {
    let mut sum = Memory::default();
    let mut shared: BTreeMap<String, u64> = BTreeMap::new();
    for pid in pids {
        let read = |file: &str| std::fs::read_to_string(format!("/proc/{pid}/{file}"));
        // A process that ended since it was listed holds nothing, and one
        // that waits to be reaped has no pages.
        let (Ok(rollup), Ok(smaps)) = (read("smaps_rollup"), read("smaps")) else { continue };
        let Some(private) = private_of(&rollup) else { continue };
        let maps = maps_of(&smaps);
        sum.private += private;
        sum.program += maps.files;
        for (number, kib) in maps.shared {
            // Two processes that map one piece hold the same pages of it.
            let most = shared.entry(number).or_default();
            *most = kib.max(*most);
        }
    }
    sum.windows = shared.values().sum();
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
        let rollup = "00-ff ---p [rollup]\nRss: 90 kB\nPss: 50 kB\nPss_Anon: 30 kB\n\
                      Pss_File: 1 kB\nPss_Shmem: 19 kB\nPrivate_Dirty: 40 kB\nSwapPss: 2 kB\n";
        assert_eq!(private_of(rollup), Some(32));
        assert_eq!(private_of("Rss: 1 kB\n"), None);
    }

    #[test]
    fn a_mapping_is_a_files_or_shared_memory_or_the_processs_own() {
        let smaps = "\
1000-2000 r-xp 00000000 00:02 71 /usr/lib/lib one.so
Rss: 40 kB
Pss: 24 kB
Anonymous: 4 kB
2000-3000 rw-p 00000000 00:00 0 [heap]
Rss: 500 kB
Pss: 500 kB
Anonymous: 500 kB
3000-4000 rw-p 00000000 00:00 0
Rss: 8 kB
Pss: 8 kB
Anonymous: 8 kB
4000-5000 rw-s 00000000 00:01 9 /memfd:pool (deleted)
Rss: 100 kB
Pss: 50 kB
Anonymous: 0 kB
5000-6000 rw-s 00001000 00:01 9 /memfd:pool (deleted)
Rss: 60 kB
Pss: 30 kB
Anonymous: 0 kB
VmFlags: rd wr
";
        let shared = BTreeMap::from([("00:01 9".to_owned(), 160)]);
        assert_eq!(maps_of(smaps), Maps { files: 20, shared });
    }

    #[test]
    fn this_programs_threads_are_counted() {
        let pid = std::process::id();
        assert!(family(pid).contains(&pid));
        assert!(!Threads::of(&[pid]).0.is_empty());
        assert!(memory(&[pid]).unwrap().private > 0);
    }
}
