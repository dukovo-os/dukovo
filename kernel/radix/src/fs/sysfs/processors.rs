// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the processors sit, and the energy they use (ADR 0668), in
//! Linux's files:
//!
//! - `devices/system/cpu/cpu<n>`: `topology`, with the CPU's package
//!   (`physical_package_id`) and core (`core_id`), and the CPUs that share
//!   each as lists (`core_cpus_list`, `package_cpus_list`, and their old
//!   names `thread_siblings_list` and `core_siblings_list`);
//!   `microcode/version`, the revision it runs, where its maker updates
//!   it; and `node<m>`, a link to its NUMA node;
//! - `devices/system/node`: `possible`, `online`, `has_cpu` and
//!   `has_memory`, the nodes as lists, and each `node<m>`'s `cpulist`,
//!   `distance` (to each node in turn, 10 to itself) and `meminfo`
//!   (`MemTotal`, `MemFree` and `MemUsed`);
//! - `class/powercap/intel-rapl:<package>`, for each package that counts
//!   the energy it uses, of either maker, as Linux names them: `name`
//!   (`package-0`), `energy_uj` (millionths of a joule), from which it
//!   starts over at `max_energy_range_uj`, and where the processor says
//!   the power it is rated for, `constraint_0_name` (`long_term`) and
//!   `constraint_0_max_power_uw`; and `intel-rapl:<package>:<n>` with the
//!   first three, for each part of it that counts its own: `core`,
//!   `uncore`, `dram` and `psys`. `energy_uj` is the administrator's
//!   alone to read, as in Linux: over short times it gives away what the
//!   processor works on (PLATYPUS, CVE-2020-8694).
//!
//! A list has the CPUs that run threads, and is an empty line for none.

use core::fmt::{self, Write};

use radix_hal::{CpuPlace, Smp};
use radix_klog::TextBuf;
use radix_mm::{FRAMES, PAGE_SIZE};
use radix_sched::CpuSet;
use radix_sensors::rapl::{Count, Domain};
use radix_vfs::synthetic::{FixedDir, Generated, Generator, Link};
use radix_vfs::{Access, Result, Text, mem, next_id};

use super::value;
use crate::{Arch, packages};

/// The size of a frame, in KiB.
const FRAME_KIB: u64 = PAGE_SIZE as u64 / 1024;

/// Writes `cpus` (or nodes) as Linux's lists: `0-3,6`, or nothing.
fn write_list(text: &mut Text, cpus: &CpuSet) -> fmt::Result {
    if cpus.is_empty() { writeln!(text) } else { writeln!(text, "{cpus}") }
}

/// Adds the files of `cpu` to its directory.
pub(super) fn add_cpu(cpu_dir: &FixedDir, cpu: usize) -> Result<()> {
    if let Some(place) = Arch::cpu_place(cpu) {
        let CpuPlace { package, core, node, .. } = place;
        let dir = cpu_dir.add_dir("topology", next_id())?;
        dir.add("physical_package_id", value(move |text| writeln!(text, "{package}"))?)?;
        dir.add("core_id", value(move |text| writeln!(text, "{core}"))?)?;
        for name in ["core_cpus_list", "thread_siblings_list"] {
            let list = move |text: &mut Text| {
                write_list(text, &packages::cpus(|at| (at.package, at.core) == (package, core)))
            };
            dir.add(name, value(list)?)?;
        }
        for name in ["package_cpus_list", "core_siblings_list"] {
            let list = move |text: &mut Text| {
                write_list(text, &packages::cpus(|at| at.package == package))
            };
            dir.add(name, value(list)?)?;
        }
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "node{node}");
        let mut target = TextBuf::<32>::new();
        let _ = write!(target, "../../node/node{node}");
        cpu_dir.add(name.as_str(), Link::make(next_id(), target.as_str())?)?;
    }
    if let Some(revision) = packages::microcode(cpu) {
        let dir = cpu_dir.add_dir("microcode", next_id())?;
        dir.add("version", value(move |text| writeln!(text, "{revision:#x}"))?)?;
    }
    Ok(())
}

/// The nodes for which `has` holds.
fn nodes(has: impl Fn(usize) -> bool) -> CpuSet {
    let mut found = CpuSet::EMPTY;
    for node in (0..FRAMES.nodes()).filter(|&node| has(node)) {
        found.insert(node);
    }
    found
}

/// The CPUs of `node`.
fn cpus_of(node: usize) -> CpuSet {
    packages::cpus(|at| usize::from(at.node) == node)
}

/// Adds `node` to `devices/system`.
pub(super) fn add_nodes(system: &FixedDir) -> Result<()> {
    let dir = system.add_dir("node", next_id())?;
    for name in ["possible", "online"] {
        dir.add(name, value(|text| write_list(text, &nodes(|_| true)))?)?;
    }
    dir.add("has_cpu", value(|text| write_list(text, &nodes(|node| !cpus_of(node).is_empty())))?)?;
    let has_memory = |node| FRAMES.node_pages(node).0 != 0;
    dir.add("has_memory", value(move |text| write_list(text, &nodes(has_memory)))?)?;
    for node in 0..FRAMES.nodes() {
        let mut name = TextBuf::<16>::new();
        let _ = write!(name, "node{node}");
        let dir = dir.add_dir(name.as_str(), next_id())?;
        dir.add("cpulist", value(move |text| write_list(text, &cpus_of(node)))?)?;
        dir.add("distance", value(move |text| distances(text, node))?)?;
        dir.add("meminfo", value(move |text| meminfo(text, node))?)?;
    }
    Ok(())
}

/// `node`'s distance to each node: `10 21`.
fn distances(text: &mut Text, node: usize) -> fmt::Result {
    for to in 0..FRAMES.nodes() {
        let space = if to == 0 { "" } else { " " };
        write!(text, "{space}{}", FRAMES.distance(node, to))?;
    }
    writeln!(text)
}

/// The first lines of Linux's `meminfo` of `node`, in its columns.
fn meminfo(text: &mut Text, node: usize) -> fmt::Result {
    let (total, free) = FRAMES.node_pages(node);
    let used = total.saturating_sub(free);
    for (name, pages) in [("MemTotal:", total), ("MemFree:", free), ("MemUsed:", used)] {
        writeln!(text, "Node {node} {name:<15} {:>8} kB", pages * FRAME_KIB)?;
    }
    Ok(())
}

/// Adds `powercap` to `class`, if a package counts its energy.
pub(super) fn add_powercap(class: &FixedDir) -> Result<()> {
    let mut powercap = None;
    for (id, _) in packages::all() {
        let Some(reading) = packages::energy(id) else { continue };
        let dir = match &powercap {
            Some(dir) => dir,
            None => powercap.insert(class.add_dir("powercap", next_id())?),
        };
        let mut name = TextBuf::<32>::new();
        let _ = write!(name, "intel-rapl:{id}");
        if let Some(count) = reading.of(Domain::Package) {
            let zone = dir.add_dir(name.as_str(), next_id())?;
            zone.add("name", value(move |text| writeln!(text, "package-{id}"))?)?;
            add_counter(&zone, id, Domain::Package, count)?;
            if let Some(rated) = reading.rated_uw {
                zone.add("constraint_0_name", value(|text| writeln!(text, "long_term"))?)?;
                let power = value(move |text| writeln!(text, "{rated}"))?;
                zone.add("constraint_0_max_power_uw", power)?;
            }
        }
        let counted = Domain::PARTS.into_iter().filter_map(|part| Some((part, reading.of(part)?)));
        for (number, (part, count)) in counted.enumerate() {
            let mut name = TextBuf::<32>::new();
            let _ = write!(name, "intel-rapl:{id}:{number}");
            let zone = dir.add_dir(name.as_str(), next_id())?;
            zone.add("name", value(move |text| writeln!(text, "{}", part.name()))?)?;
            add_counter(&zone, id, part, count)?;
        }
    }
    Ok(())
}

/// Adds the files of the counter of `domain` of the package `id` to its
/// `zone`: what it says, and the most that it does, as `count` has it.
fn add_counter(zone: &FixedDir, id: u32, domain: Domain, count: Count) -> Result<()> {
    let energy: Generator = mem::boxed(move |text: &mut Text| {
        let count = packages::energy(id).and_then(|reading| reading.of(domain));
        writeln!(text, "{}", count.ok_or(fmt::Error)?.energy_uj)
    })?;
    let administrator = Access { owner: 0, group: 0, mode: 0o400 };
    zone.add("energy_uj", Generated::with_access(next_id(), energy, administrator)?)?;
    let range = count.range_uj;
    zone.add("max_energy_range_uj", value(move |text| writeln!(text, "{range}"))?)
}
