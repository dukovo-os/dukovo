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
//! update`, as Podman changes them with runc, and a container is frozen
//! from outside with `hull pause`, so `cgroup.freeze` only shows the
//! domain's setting. The CPU quota, burst and idle setting, the CPU time
//! and the CPU and memory node sets come from the domain's own figures
//! (`cpu.max`, `cpu.max.burst`, `cpu.idle`, `cpu.stat`, `cpuset.*`). The
//! kernel keeps its disk rates for all disks together, so `io.max` and
//! `io.stat` name the device `0:0`, which stands for every disk, and say
//! nothing while there is nothing to say.
//!
//! When a runtime reads a limit that is not the container's, compare the
//! file with `resource_domain info` of the domain.

use radix_abi::resource_domain::{NO_LIMIT, NO_QUOTA, NO_THREAD_LIMIT};
use sysapi::domain::PAGE_BYTES;

use super::container::{CpuMask, Figures};
use super::text::Page;

/// The controllers a container's domain has: those of the kernel's
/// limits, whose files are below, in the order Linux lists them.
const CONTROLLERS: &str = "cpuset cpu io memory pids\n";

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
    /// `cgroup.freeze`.
    Freeze,
    /// `cpu.weight`.
    CpuWeight,
    /// `cpu.max`.
    CpuMax,
    /// `cpu.max.burst`.
    CpuMaxBurst,
    /// `cpu.idle`.
    CpuIdle,
    /// `cpu.stat`.
    CpuStat,
    /// `cpuset.cpus`.
    CpusetCpus,
    /// `cpuset.cpus.effective`.
    CpusetCpusEffective,
    /// `cpuset.mems`.
    CpusetMems,
    /// `cpuset.mems.effective`.
    CpusetMemsEffective,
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
        matches!(self, Self::Procs | Self::Threads | Self::Events)
    }
}

/// The container's processes, by their numbers in its space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Members {
    /// The processes, in the order of their numbers.
    pub processes: Vec<u64>,
    /// Every thread of those processes, in the order of their numbers.
    pub threads: Vec<u64>,
}

/// The text of `file` for a domain with `figures` and `members`.
pub fn text(file: CgroupFile, figures: &Figures, members: &Members) -> String {
    match file {
        CgroupFile::Controllers | CgroupFile::SubtreeControl => CONTROLLERS.to_string(),
        CgroupFile::Procs => numbers(&members.processes),
        CgroupFile::Threads => numbers(&members.threads),
        CgroupFile::Type => "domain\n".to_string(),
        CgroupFile::Events => format!(
            "populated {}\nfrozen {}\n",
            u8::from(!members.processes.is_empty()),
            u8::from(figures.frozen)
        ),
        CgroupFile::Freeze => format!("{}\n", u8::from(figures.freeze_asked)),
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
        CgroupFile::CpuMax => cpu_max(figures),
        CgroupFile::CpuMaxBurst => format!("{}\n", figures.cpu_burst_ns / 1000),
        CgroupFile::CpuIdle => format!("{}\n", u8::from(figures.idle)),
        CgroupFile::CpuStat => cpu_stat(figures),
        CgroupFile::CpusetCpus => cpu_list(&figures.cpus),
        CgroupFile::CpusetCpusEffective => cpu_list(&figures.effective_cpus),
        CgroupFile::CpusetMems => ranges(bits(figures.nodes, 0)),
        CgroupFile::CpusetMemsEffective => ranges(bits(figures.effective_nodes, 0)),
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

/// `cpu.max`: the quota and the period in microseconds, `max` for no
/// quota. The period stays with `max`, as Linux keeps it.
fn cpu_max(figures: &Figures) -> String {
    let period = figures.cpu_period_ns / 1000;
    if figures.cpu_quota_ns == NO_QUOTA {
        format!("max {period}\n")
    } else {
        format!("{} {period}\n", figures.cpu_quota_ns / 1000)
    }
}

/// `cpu.stat`: the CPU time of the domain and the domains below it in
/// microseconds, then, while it has a quota, how it fared against it.
fn cpu_stat(figures: &Figures) -> String {
    let (user, system) = (figures.user_ns / 1000, figures.system_ns / 1000);
    let mut page = Page::new();
    page.line(format_args!("usage_usec {}", user.saturating_add(system)));
    page.line(format_args!("user_usec {user}"));
    page.line(format_args!("system_usec {system}"));
    if figures.cpu_quota_ns != NO_QUOTA {
        page.line(format_args!("nr_periods {}", figures.periods));
        page.line(format_args!("nr_throttled {}", figures.throttled_periods));
        page.line(format_args!("throttled_usec {}", figures.throttled_ns / 1000));
        page.line(format_args!("nr_bursts {}", figures.bursts));
        page.line(format_args!("burst_usec {}", figures.burst_ns / 1000));
    }
    page.finish()
}

/// The numbers of the bits set in `word`, counted from `first`.
fn bits(word: u64, first: u32) -> impl Iterator<Item = u32> {
    (0..64).filter(move |bit| word >> bit & 1 == 1).map(move |bit| first + bit)
}

/// The CPUs of `mask` in Linux's list form.
fn cpu_list(mask: &CpuMask) -> String {
    ranges(mask.iter().zip(0..).flat_map(|(&word, index)| bits(word, index * 64)))
}

/// `numbers`, in ascending order, as Linux lists a CPU or node set: runs
/// as `first-last`, the rest alone, joined by commas. An empty set is an
/// empty line.
fn ranges(numbers: impl Iterator<Item = u32>) -> String {
    let mut list = String::new();
    let mut run: Option<(u32, u32)> = None;
    for number in numbers {
        run = match run {
            Some((first, last)) if last + 1 == number => Some((first, number)),
            Some(done) => {
                push_run(&mut list, done);
                Some((number, number))
            }
            None => Some((number, number)),
        };
    }
    if let Some(done) = run {
        push_run(&mut list, done);
    }
    list.push('\n');
    list
}

/// Adds the run `first` to `last` to `list`, after a comma if it has one.
fn push_run(list: &mut String, (first, last): (u32, u32)) {
    if !list.is_empty() {
        list.push(',');
    }
    list.push_str(&first.to_string());
    if last != first {
        list.push('-');
        list.push_str(&last.to_string());
    }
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
            ..free()
        }
    }

    /// A domain with a quota of 50 ms in each 100 ms, a burst of 20 ms
    /// and the CPU time its threads, those that ended too, have used.
    fn capped() -> Figures {
        Figures {
            cpu_quota_ns: 50_000_000,
            cpu_period_ns: 100_000_000,
            cpu_burst_ns: 20_000_000,
            user_ns: 3_000_000_000,
            system_ns: 1_500_000,
            periods: 30,
            throttled_periods: 12,
            throttled_ns: 450_000_000,
            bursts: 2,
            burst_ns: 8_000_000,
            ..free()
        }
    }

    fn members() -> Members {
        Members { processes: vec![1, 7], threads: vec![1, 7, 8] }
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
    fn the_cpu_time_is_the_domains_in_microseconds() {
        assert_eq!(
            of(
                CgroupFile::CpuStat,
                &Figures { user_ns: 3_000_000_000, system_ns: 1_500_000, ..free() }
            ),
            "usage_usec 3001500\nuser_usec 3000000\nsystem_usec 1500\n"
        );
    }

    #[test]
    fn a_quota_adds_the_bandwidth_lines_to_the_cpu_stat() {
        let golden = "usage_usec 3001500\nuser_usec 3000000\nsystem_usec 1500\n\
            nr_periods 30\nnr_throttled 12\nthrottled_usec 450000\nnr_bursts 2\nburst_usec 8000\n";
        assert_eq!(of(CgroupFile::CpuStat, &capped()), golden);
    }

    #[test]
    fn the_quota_is_in_microseconds_and_max_keeps_the_period() {
        assert_eq!(of(CgroupFile::CpuMax, &free()), "max 100000\n");
        assert_eq!(of(CgroupFile::CpuMax, &capped()), "50000 100000\n");
        let short = Figures { cpu_quota_ns: 1_000_000, cpu_period_ns: 1_000_000, ..free() };
        assert_eq!(of(CgroupFile::CpuMax, &short), "1000 1000\n");
        let kept = Figures { cpu_period_ns: 500_000_000, ..free() };
        assert_eq!(of(CgroupFile::CpuMax, &kept), "max 500000\n");
    }

    #[test]
    fn the_burst_and_idle_files_say_their_setting() {
        assert_eq!(of(CgroupFile::CpuMaxBurst, &free()), "0\n");
        assert_eq!(of(CgroupFile::CpuMaxBurst, &capped()), "20000\n");
        assert_eq!(of(CgroupFile::CpuIdle, &free()), "0\n");
        assert_eq!(of(CgroupFile::CpuIdle, &Figures { idle: true, ..free() }), "1\n");
    }

    #[test]
    fn a_frozen_domain_says_so_in_its_events_and_a_thawed_one_does_not() {
        let asked = Figures { freeze_asked: true, ..free() };
        assert_eq!(of(CgroupFile::Freeze, &asked), "1\n");
        assert_eq!(of(CgroupFile::Freeze, &free()), "0\n");
        // The setting is the domain's own; `frozen` says every thread waits.
        assert_eq!(of(CgroupFile::Events, &asked), "populated 1\nfrozen 0\n");
        let held = Figures { frozen: true, ..asked };
        assert_eq!(of(CgroupFile::Events, &held), "populated 1\nfrozen 1\n");
        // A domain below a frozen one is frozen without asking.
        let below = Figures { frozen: true, ..free() };
        assert_eq!(of(CgroupFile::Freeze, &below), "0\n");
        assert_eq!(of(CgroupFile::Events, &below), "populated 1\nfrozen 1\n");
    }

    #[test]
    fn the_cpu_sets_are_lists_of_ranges_and_singles() {
        let sets = Figures {
            cpus: [0b100111, 0, 0, 0],
            effective_cpus: [0b100111, 0, 0, 0],
            nodes: 0b101,
            effective_nodes: 0b101,
            ..free()
        };
        assert_eq!(of(CgroupFile::CpusetCpus, &sets), "0-2,5\n");
        assert_eq!(of(CgroupFile::CpusetCpusEffective, &sets), "0-2,5\n");
        assert_eq!(of(CgroupFile::CpusetMems, &sets), "0,2\n");
        assert_eq!(of(CgroupFile::CpusetMemsEffective, &sets), "0,2\n");
    }

    #[test]
    fn a_cpu_list_crosses_words_and_a_pair_is_a_range() {
        let mask = [1 << 63, 0b11, 0, 1 << 63];
        assert_eq!(cpu_list(&mask), "63-65,255\n");
        assert_eq!(cpu_list(&[0b11, 0, 0, 0]), "0-1\n");
        assert_eq!(cpu_list(&[0b1010101, 0, 0, 0]), "0,2,4,6\n");
        assert_eq!(cpu_list(&[u64::MAX; 4]), "0-255\n");
    }

    #[test]
    fn a_domain_with_no_sets_of_its_own_has_an_empty_line_and_a_full_effective_one() {
        let figures =
            Figures { effective_cpus: [0b1111, 0, 0, 0], effective_nodes: 0b11, ..free() };
        assert_eq!(of(CgroupFile::CpusetCpus, &figures), "\n");
        assert_eq!(of(CgroupFile::CpusetCpusEffective, &figures), "0-3\n");
        assert_eq!(of(CgroupFile::CpusetMems, &figures), "\n");
        assert_eq!(of(CgroupFile::CpusetMemsEffective, &figures), "0-1\n");
    }

    #[test]
    fn the_controllers_are_the_kernels_limits() {
        assert_eq!(of(CgroupFile::Controllers, &free()), "cpuset cpu io memory pids\n");
        assert_eq!(of(CgroupFile::SubtreeControl, &free()), "cpuset cpu io memory pids\n");
        assert_eq!(of(CgroupFile::Type, &free()), "domain\n");
        assert_eq!(of(CgroupFile::Stat, &free()), "nr_descendants 0\nnr_dying_descendants 0\n");
    }
}
