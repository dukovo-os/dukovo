// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the kernel says of a process and of the machine, read from
//! `/processes` (radix-proc(5)).
//!
//! A process's CPU time there is as of the last time each of its threads
//! left a CPU, so it is exact once they all sleep. The program that reads
//! runs while it reads: it sleeps a moment first, so that each reading lacks
//! the same few microseconds of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the kernel shows the processes.
const PROCESSES: &str = "/processes";

/// What `/processes/N/status` says of a process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The process that started it.
    pub parent: Option<u32>,
    /// The path of the program it runs, where the kernel knows it.
    pub program: Option<PathBuf>,
    /// The CPU time of all its threads, those that ended included.
    pub cpu: Duration,
    /// How often its threads went to sleep, which is how often they were
    /// woken.
    pub sleeps: u64,
    /// The bytes it read from disks.
    pub disk_read: u64,
    /// The bytes its reads returned, from a disk or not.
    pub read: u64,
}

/// A process, as the machine's list has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    /// Its name.
    pub name: String,
    /// The CPU time it had.
    pub cpu: Duration,
}

/// What `/processes/N/threads` says of one thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// The thread's number.
    pub number: u32,
    /// Its name.
    pub name: String,
    /// The CPU time it had.
    pub cpu: Duration,
    /// How often it went to sleep.
    pub sleeps: u64,
}

/// What `/processes/N/memory` says, in KiB: a process's pages by who else
/// holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Pages no other process holds, whose memory ends with it.
    pub private: u64,
    /// Pages of programs' files, which every process that runs them shares.
    pub program: u64,
    /// The other pages another process holds too.
    pub shared: u64,
    /// Private pages in swap.
    pub swapped: u64,
}

/// What process `number` is and used.
///
/// # Errors
///
/// When there is no such process, or its file does not say what it should.
pub fn status(number: u32) -> Result<Status, String> {
    read(number, "status").and_then(|text| parse_status(&text).map_err(|why| of(number, &why)))
}

/// The threads process `number` has now.
///
/// # Errors
///
/// As [`status`].
pub fn threads(number: u32) -> Result<Vec<Thread>, String> {
    read(number, "threads").and_then(|text| parse_threads(&text).map_err(|why| of(number, &why)))
}

/// Whose the pages of process `number` are.
///
/// # Errors
///
/// As [`status`], and when the caller may not read them.
pub fn memory(number: u32) -> Result<Memory, String> {
    read(number, "memory").and_then(|text| parse_memory(&text).map_err(|why| of(number, &why)))
}

/// The time every CPU together has run something since the machine started.
///
/// # Errors
///
/// When the kernel's file cannot be read.
pub fn busy() -> Result<Duration, String> {
    let path = Path::new(PROCESSES).join("stat");
    let text =
        std::fs::read_to_string(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let keys = keys(&text);
    Ok(nanoseconds(&keys, "user_ns")? + nanoseconds(&keys, "system_ns")?)
}

/// Every process there is, by number. One that ends while the list is made
/// is left out.
///
/// # Errors
///
/// When the processes cannot be listed.
pub fn processes() -> Result<BTreeMap<u32, Process>, String> {
    Ok(numbers()?
        .into_iter()
        .filter_map(|number| {
            let text = read(number, "status").ok()?;
            let keys = keys(&text);
            let name = (*keys.get("name")?).to_owned();
            Some((number, Process { name, cpu: nanoseconds(&keys, "cpu_ns").ok()? }))
        })
        .collect())
}

/// The processes that run the program whose file is at `program`.
///
/// # Errors
///
/// When the processes cannot be listed.
pub fn running(program: &Path) -> Result<Vec<u32>, String> {
    let runs = |number: &u32| {
        status(*number).is_ok_and(|status| status.program.as_deref() == Some(program))
    };
    Ok(numbers()?.into_iter().filter(runs).collect())
}

/// The numbers of the processes, the lowest first.
fn numbers() -> Result<Vec<u32>, String> {
    let entries = std::fs::read_dir(PROCESSES).map_err(|why| format!("{PROCESSES}: {why}"))?;
    let mut numbers: Vec<u32> =
        entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()).collect();
    numbers.sort_unstable();
    Ok(numbers)
}

/// The program of the nearest process above this one that runs a file
/// called `name`.
///
/// # Errors
///
/// When there is none.
pub fn ancestor(name: &str) -> Result<PathBuf, String> {
    let mut above = Some(std::os::unix::process::parent_id());
    while let Some(number) = above.filter(|&number| number > 0) {
        let status = status(number)?;
        if let Some(program) = status.program
            && program.file_name().is_some_and(|file| file == name)
        {
            return Ok(program);
        }
        above = status.parent;
    }
    Err(format!("no program called {name} started this one"))
}

fn read(number: u32, file: &str) -> Result<String, String> {
    let path = Path::new(PROCESSES).join(number.to_string()).join(file);
    std::fs::read_to_string(&path).map_err(|why| format!("{}: {why}", path.display()))
}

fn of(number: u32, why: &str) -> String {
    format!("process {number}: {why}")
}

/// The `key: value` lines of `text`.
fn keys(text: &str) -> BTreeMap<&str, &str> {
    text.lines().filter_map(|line| line.split_once(": ")).collect()
}

/// The number `key` has in `keys`, before its unit if it has one.
fn number(keys: &BTreeMap<&str, &str>, key: &str) -> Result<u64, String> {
    let value = keys.get(key).ok_or_else(|| format!("no {key}"))?;
    let digits = value.strip_suffix(" KiB").unwrap_or(value);
    digits.parse().map_err(|_| format!("{key} is `{value}`"))
}

fn nanoseconds(keys: &BTreeMap<&str, &str>, key: &str) -> Result<Duration, String> {
    number(keys, key).map(Duration::from_nanos)
}

fn parse_status(text: &str) -> Result<Status, String> {
    let keys = keys(text);
    Ok(Status {
        parent: keys.get("parent").and_then(|value| value.parse().ok()),
        program: keys.get("program").map(PathBuf::from),
        cpu: nanoseconds(&keys, "cpu_ns")?,
        sleeps: number(&keys, "voluntary_switches")?,
        disk_read: number(&keys, "disk_read_bytes")?,
        read: number(&keys, "read_bytes")?,
    })
}

fn parse_memory(text: &str) -> Result<Memory, String> {
    let keys = keys(text);
    Ok(Memory {
        private: number(&keys, "private_memory")?,
        program: number(&keys, "program_memory")?,
        shared: number(&keys, "shared_memory")?,
        swapped: number(&keys, "swapped_memory")?,
    })
}

fn parse_threads(text: &str) -> Result<Vec<Thread>, String> {
    text.lines()
        .map(|line| {
            // The name comes last, and may hold spaces.
            let (fields, name) =
                line.split_once(" name=").ok_or_else(|| format!("no name in `{line}`"))?;
            let keys: BTreeMap<&str, &str> =
                fields.split(' ').filter_map(|field| field.split_once('=')).collect();
            let thread = number(&keys, "number")?;
            Ok(Thread {
                number: u32::try_from(thread).map_err(|_| format!("thread number {thread}"))?,
                name: name.to_owned(),
                cpu: nanoseconds(&keys, "user_ns")? + nanoseconds(&keys, "system_ns")?,
                sleeps: number(&keys, "voluntary_switches")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "\
number: 52
name: speed-notes
threads: 6
parent: 40
run: sleeping
cpu_ns: 1500
user_ns: 1000
system_ns: 500
resident_memory: 900 KiB
read_bytes: 4096
written_bytes: 0
disk_read_bytes: 512
disk_written_bytes: 0
voluntary_switches: 17
involuntary_switches: 3
login: 1 screen
program: /tmp/speed/a b/speed-notes
directory: /
";

    #[test]
    fn a_status_is_read_by_its_keys() {
        let status = parse_status(STATUS).unwrap();
        assert_eq!(
            status,
            Status {
                parent: Some(40),
                program: Some("/tmp/speed/a b/speed-notes".into()),
                cpu: Duration::from_nanos(1500),
                sleeps: 17,
                disk_read: 512,
                read: 4096,
            }
        );
    }

    #[test]
    fn a_status_that_lacks_a_number_says_which() {
        let without = STATUS.replace("cpu_ns: 1500\n", "");
        assert_eq!(parse_status(&without).unwrap_err(), "no cpu_ns");
        let wrong = STATUS.replace("cpu_ns: 1500", "cpu_ns: many");
        assert_eq!(parse_status(&wrong).unwrap_err(), "cpu_ns is `many`");
    }

    #[test]
    fn a_program_without_a_parent_or_a_path_is_still_read() {
        let status = STATUS.replace("parent: 40\n", "").replace("program: /tmp", "other: /tmp");
        let status = parse_status(&status).unwrap();
        assert_eq!((status.parent, status.program), (None, None));
    }

    #[test]
    fn threads_are_read_with_names_that_hold_spaces() {
        let text = "\
number=52 run=sleeping cpu=0 user_ns=10 system_ns=5 voluntary_switches=2 \
involuntary_switches=0 policy=other priority=20 nice=0 waits=futex seccomp=off \
no_new_privs=no name=speed-notes
number=53 run=running cpu=0 user_ns=1 system_ns=0 voluntary_switches=9 \
involuntary_switches=0 policy=other priority=20 nice=0 seccomp=off no_new_privs=no \
name=dukui render 1
";
        let threads = parse_threads(text).unwrap();
        assert_eq!(threads.len(), 2);
        assert_eq!(
            threads[1],
            Thread {
                number: 53,
                name: "dukui render 1".into(),
                cpu: Duration::from_nanos(1),
                sleeps: 9
            }
        );
        assert_eq!(threads[0].cpu, Duration::from_nanos(15));
        assert!(parse_threads("number=1 run=running\n").unwrap_err().starts_with("no name in"));
    }

    #[test]
    fn memory_is_read_in_kib() {
        let text = "private_memory: 9012 KiB\nprogram_memory: 4000 KiB\n\
                    shared_memory: 12 KiB\nswapped_memory: 0 KiB\n";
        assert_eq!(
            parse_memory(text),
            Ok(Memory { private: 9012, program: 4000, shared: 12, swapped: 0 })
        );
        assert_eq!(parse_memory("private_memory: 1 KiB\n").unwrap_err(), "no program_memory");
    }
}
