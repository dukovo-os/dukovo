// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cgroup v2 files of a container's `/sys/fs/cgroup`: its resource
//! domain as Linux's cgroup shows a group (cgroup-v2.rst), made from the
//! figures of [`super::container::Figures`] and the processes the domain's
//! `/processes` lists.
//!
//! A container sees its own domain as the root of its cgroup tree, so
//! `cgroup.procs` lists its processes by their numbers in the container.
//! The files are read-only: limits change from outside, with `hull
//! update`, as Podman changes them with runc. The kernel keeps no CPU
//! quota and no CPU sets, so `cpu.max` and `cpuset.*` are absent, and it
//! keeps its disk rates for all disks together, so `io.max` and `io.stat`
//! name the device `0:0`, which stands for every disk, and say nothing
//! while there is nothing to say.
//!
//! When a runtime reads a limit that is not the container's, compare the
//! file with `resource_domain info` of the domain.

use radix_abi::resource_domain::{NO_LIMIT, NO_THREAD_LIMIT};

use super::container::{Figures, PAGE_BYTES};
use super::text::Page;

/// The controllers a container's domain has: those of the kernel's
/// limits, whose files are below.
const CONTROLLERS: &str = "cpu io memory pids\n";

/// A file of the container's cgroup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CgroupFile {
    /// `cgroup.controllers`.
    Controllers,
    /// `cgroup.subtree_control`.
    SubtreeControl,
    /// `cgroup.procs`.
    Procs,
    /// `cgroup.threads`.
    Threads,
    /// `cgroup.type`.
    Type,
    /// `cgroup.events`.
    Events,
    /// `cgroup.stat`.
    Stat,
    /// `memory.current`.
    MemoryCurrent,
    /// `memory.max`.
    MemoryMax,
    /// `memory.peak`.
    MemoryPeak,
    /// `memory.events`.
    MemoryEvents,
    /// `pids.current`.
    PidsCurrent,
    /// `pids.max`.
    PidsMax,
    /// `cpu.weight`.
    CpuWeight,
    /// `cpu.stat`.
    CpuStat,
    /// `io.weight`.
    IoWeight,
    /// `io.max`.
    IoMax,
    /// `io.stat`.
    IoStat,
}

impl CgroupFile {
    /// Whether the file is made from the processes of the domain and not
    /// from its figures alone.
    pub fn needs_members(self) -> bool {
        matches!(self, Self::Procs | Self::Threads | Self::Events | Self::CpuStat)
    }
}

/// The container's processes, by their numbers in its space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Members {
    /// The processes, in the order of their numbers.
    pub processes: Vec<u64>,
    /// Every thread of those processes, in the order of their numbers.
    pub threads: Vec<u64>,
    /// The CPU time of their threads in user mode.
    pub user_ns: u64,
    /// The CPU time of their threads in the kernel.
    pub system_ns: u64,
}

/// The text of `file` for a domain with `figures` and `members`.
pub fn text(file: CgroupFile, figures: &Figures, members: &Members) -> String {
    match file {
        CgroupFile::Controllers | CgroupFile::SubtreeControl => CONTROLLERS.to_string(),
        CgroupFile::Procs => numbers(&members.processes),
        CgroupFile::Threads => numbers(&members.threads),
        CgroupFile::Type => "domain\n".to_string(),
        CgroupFile::Events => {
            format!("populated {}\nfrozen 0\n", u8::from(!members.processes.is_empty()))
        }
        // The kernel's domains below this one are not the container's
        // cgroups: a container sees no child groups.
        CgroupFile::Stat => "nr_descendants 0\nnr_dying_descendants 0\n".to_string(),
        CgroupFile::MemoryCurrent => format!("{}\n", figures.usage_pages * PAGE_BYTES),
        CgroupFile::MemoryMax => limit(figures.limit_pages, NO_LIMIT, PAGE_BYTES),
        CgroupFile::MemoryPeak => format!("{}\n", figures.peak_pages * PAGE_BYTES),
        CgroupFile::MemoryEvents => memory_events(figures),
        CgroupFile::PidsCurrent => format!("{}\n", figures.threads),
        CgroupFile::PidsMax => limit(u64::from(figures.thread_limit), NO_THREAD_LIMIT.into(), 1),
        CgroupFile::CpuWeight => format!("{}\n", figures.weight),
        CgroupFile::CpuStat => cpu_stat(members),
        CgroupFile::IoWeight => format!("default {}\n", figures.io_weight),
        CgroupFile::IoMax => io_max(figures),
        CgroupFile::IoStat => io_stat(figures),
    }
}

/// A line for each number.
fn numbers(list: &[u64]) -> String {
    let mut page = Page::new();
    for number in list {
        page.line(format_args!("{number}"));
    }
    page.finish()
}

/// `max` for a limit that is none, else the limit times `unit`.
fn limit(value: u64, none: u64, unit: u64) -> String {
    if value == none { "max\n".to_string() } else { format!("{}\n", value.saturating_mul(unit)) }
}

/// `memory.events`: how often the limit refused a charge (`max`) and how
/// often the out-of-memory policy stopped the domain, which ends its
/// processes as the killer does (`oom` and `oom_kill`).
fn memory_events(figures: &Figures) -> String {
    let mut page = Page::new();
    page.line(format_args!("low 0"));
    page.line(format_args!("high 0"));
    page.line(format_args!("max {}", figures.refused));
    page.line(format_args!("oom {}", figures.oom_stops));
    page.line(format_args!("oom_kill {}", figures.oom_stops));
    page.line(format_args!("oom_group_kill 0"));
    page.finish()
}

/// `cpu.stat`: the CPU time of the container's processes in
/// microseconds.
fn cpu_stat(members: &Members) -> String {
    let (user, system) = (members.user_ns / 1000, members.system_ns / 1000);
    let mut page = Page::new();
    page.line(format_args!("usage_usec {}", user + system));
    page.line(format_args!("user_usec {user}"));
    page.line(format_args!("system_usec {system}"));
    page.finish()
}

/// A rate as `io.max` writes it: `max` for none.
fn rate(value: u64) -> String {
    if value == NO_LIMIT { "max".to_string() } else { value.to_string() }
}

/// `io.max`: a line only while a rate is set, as Linux lists the devices
/// that have a limit.
fn io_max(figures: &Figures) -> String {
    let rates = [figures.read_bps, figures.write_bps, figures.read_iops, figures.write_iops];
    if rates.iter().all(|&value| value == NO_LIMIT) {
        return String::new();
    }
    format!(
        "0:0 rbps={} wbps={} riops={} wiops={}\n",
        rate(rates[0]),
        rate(rates[1]),
        rate(rates[2]),
        rate(rates[3])
    )
}

/// `io.stat`: a line only once the domain has used a disk, as Linux lists
/// the devices that have.
fn io_stat(figures: &Figures) -> String {
    let counts = [figures.read_bytes, figures.written_bytes, figures.reads, figures.writes];
    if counts.iter().all(|&count| count == 0) {
        return String::new();
    }
    format!(
        "0:0 rbytes={} wbytes={} rios={} wios={} dbytes=0 dios=0\n",
        counts[0], counts[1], counts[2], counts[3]
    )
}

#[cfg(test)]
mod tests {
    use super::super::container::Fake;
    use super::*;

    fn free() -> Figures {
        Fake::new(&[]).figures
    }

    fn limited() -> Figures {
        Figures {
            weight: 250,
            oom_stops: 2,
            usage_pages: 300,
            peak_pages: 512,
            limit_pages: 32768,
            refused: 7,
            threads: 5,
            thread_limit: 64,
            read_bytes: 4096,
            written_bytes: 8192,
            reads: 1,
            writes: 2,
            io_weight: 500,
            read_bps: 1_000_000,
            write_bps: NO_LIMIT,
            read_iops: NO_LIMIT,
            write_iops: 200,
        }
    }

    fn members() -> Members {
        Members {
            processes: vec![1, 7],
            threads: vec![1, 7, 8],
            user_ns: 3_000_000_000,
            system_ns: 1_500_000,
        }
    }

    fn of(file: CgroupFile, figures: &Figures) -> String {
        text(file, figures, &members())
    }

    #[test]
    fn a_domain_with_no_limits_says_max() {
        let figures = free();
        assert_eq!(of(CgroupFile::MemoryMax, &figures), "max\n");
        assert_eq!(of(CgroupFile::PidsMax, &figures), "max\n");
        assert_eq!(of(CgroupFile::CpuWeight, &figures), "100\n");
        assert_eq!(of(CgroupFile::IoWeight, &figures), "default 100\n");
        assert_eq!(of(CgroupFile::IoMax, &figures), "");
        assert_eq!(of(CgroupFile::IoStat, &figures), "");
    }

    #[test]
    fn a_domain_with_limits_shows_them_in_bytes_and_threads() {
        let figures = limited();
        assert_eq!(of(CgroupFile::MemoryMax, &figures), "134217728\n");
        assert_eq!(of(CgroupFile::MemoryCurrent, &figures), "1228800\n");
        assert_eq!(of(CgroupFile::MemoryPeak, &figures), "2097152\n");
        assert_eq!(of(CgroupFile::PidsMax, &figures), "64\n");
        assert_eq!(of(CgroupFile::PidsCurrent, &figures), "5\n");
        assert_eq!(of(CgroupFile::CpuWeight, &figures), "250\n");
        assert_eq!(of(CgroupFile::IoWeight, &figures), "default 500\n");
    }

    #[test]
    fn the_events_count_refusals_and_stops() {
        let golden = "low 0\nhigh 0\nmax 7\noom 2\noom_kill 2\noom_group_kill 0\n";
        assert_eq!(of(CgroupFile::MemoryEvents, &limited()), golden);
        assert!(of(CgroupFile::MemoryEvents, &free()).contains("\nmax 0\noom 0\noom_kill 0\n"));
    }

    #[test]
    fn the_disk_files_name_every_disk_once_there_is_something_to_say() {
        let figures = limited();
        assert_eq!(
            of(CgroupFile::IoMax, &figures),
            "0:0 rbps=1000000 wbps=max riops=max wiops=200\n"
        );
        assert_eq!(
            of(CgroupFile::IoStat, &figures),
            "0:0 rbytes=4096 wbytes=8192 rios=1 wios=2 dbytes=0 dios=0\n"
        );
    }

    #[test]
    fn the_members_are_listed_by_their_numbers_in_the_container() {
        let figures = free();
        assert_eq!(of(CgroupFile::Procs, &figures), "1\n7\n");
        assert_eq!(of(CgroupFile::Threads, &figures), "1\n7\n8\n");
        assert_eq!(of(CgroupFile::Events, &figures), "populated 1\nfrozen 0\n");
        assert_eq!(
            text(CgroupFile::Events, &figures, &Members::default()),
            "populated 0\nfrozen 0\n"
        );
    }

    #[test]
    fn the_cpu_time_is_the_processes_in_microseconds() {
        assert_eq!(
            of(CgroupFile::CpuStat, &free()),
            "usage_usec 3001500\nuser_usec 3000000\nsystem_usec 1500\n"
        );
    }

    #[test]
    fn the_controllers_are_the_kernels_limits() {
        assert_eq!(of(CgroupFile::Controllers, &free()), "cpu io memory pids\n");
        assert_eq!(of(CgroupFile::SubtreeControl, &free()), "cpu io memory pids\n");
        assert_eq!(of(CgroupFile::Type, &free()), "domain\n");
        assert_eq!(of(CgroupFile::Stat, &free()), "nr_descendants 0\nnr_dying_descendants 0\n");
    }
}
