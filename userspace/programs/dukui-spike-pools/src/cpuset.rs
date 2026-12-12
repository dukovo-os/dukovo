//! The `cpu-set` row (fact 23): what a process can read of the CPUs it
//! may use and of its CPU quota, and what each read costs, so the pool's
//! monitor can pick how often to read again. Neither system sends a
//! program a notice when either changes: Linux's cgroup files can be
//! watched with inotify only for `cgroup.events`, and Radix's resource
//! domain has no watch method (radix-resource-domain(2)).

use std::fs;
use std::time::{Duration, Instant};

use crate::os;
use crate::report::Row;

const TIMES: usize = 2000;

pub fn measure() {
    let mut reads = Vec::with_capacity(TIMES);
    let mut count = 0;
    for _ in 0..TIMES {
        let start = Instant::now();
        count = os::affinity(0).map_or(0, |cpus| cpus.len());
        reads.push(start.elapsed());
    }
    Row::new("cpu-set")
        .text("read", "the calling thread's CPU mask (sched_getaffinity)")
        .int("cpus", count as i128)
        .nanos("read", &mut reads)
        .emit();

    let mut reads = Vec::with_capacity(TIMES);
    for _ in 0..TIMES {
        let start = Instant::now();
        count = std::thread::available_parallelism().map_or(0, |n| n.get());
        reads.push(start.elapsed());
    }
    Row::new("cpu-set")
        .text("read", "std::thread::available_parallelism")
        .int("cpus", count as i128)
        .nanos("read", &mut reads)
        .emit();

    // Whether std's count follows the CPU set: Linux's reads the calling
    // thread's mask (and its cgroup quota), and Radix's std port counts
    // the online CPUs (sysconf), so a narrowed set is not seen there.
    if let Ok(before) = os::affinity(0)
        && before.len() > 1
        && os::set_affinity(0, &before[..1]).is_ok()
    {
        let seen = std::thread::available_parallelism().map_or(0, |n| n.get());
        // Putting back the mask the thread had cannot fail where narrowing
        // it did not.
        let _ = os::set_affinity(0, &before);
        Row::new("cpu-set")
            .text("read", "available_parallelism with the thread narrowed to one CPU")
            .int("cpus", seen as i128)
            .yes("follows_cpu_set", seen == 1)
            .emit();
    }

    // The files a process may read about its own CPUs and domain, on each
    // system: Linux's cgroup v2 files and status, Radix's status, whose
    // `domain` line names the domain but not its quota or CPUs.
    for path in [
        "/sys/fs/cgroup/cpu.max",
        "/sys/fs/cgroup/cpuset.cpus.effective",
        "/proc/self/status",
        "/processes/self/status",
    ] {
        file_row(path);
    }
    Row::new("cpu-set")
        .text("notice", "none: a CPU set or quota change reaches a program only when it reads again")
        .emit();
}

/// Whether `path` can be read, the line about CPUs or the domain in it,
/// and what a read costs.
fn file_row(path: &str) {
    let first = fs::read_to_string(path);
    let Ok(text) = first else {
        let error = first.err().map(|error| error.to_string()).unwrap_or_default();
        Row::new("cpu-set").text("file", path).text("error", &error).emit();
        return;
    };
    let line = text
        .lines()
        .find(|line| {
            line.starts_with("Cpus_allowed_list") || line.starts_with("domain") || !text.contains(':')
        })
        .unwrap_or("")
        .trim()
        .to_string();
    let mut reads: Vec<Duration> = (0..200)
        .map(|_| {
            let start = Instant::now();
            let _ = fs::read_to_string(path);
            start.elapsed()
        })
        .collect();
    Row::new("cpu-set").text("file", path).text("shows", &line).nanos("read", &mut reads).emit();
}
