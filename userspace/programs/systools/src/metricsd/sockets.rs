// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The series of each processor and NUMA node (ADR 0668): `cpu{socket0}`,
//! the share of its CPUs' time at work, and `memory.used{node0}`, both only
//! with two or more; `cpu.power{socket0}`, the watts from two readings of
//! the package's energy counter; and `ras.processor{socket0}`, its corrected
//! errors in the step.

use std::fs;
use std::path::Path;

use super::sample::{Snapshot, named};
use crate::hardware::topology::Topology;

/// A package's energy counter, in millionths of a joule, and where it
/// starts over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Energy {
    pub(crate) package: u32,
    pub(crate) uj: u64,
    pub(crate) range: u64,
}

/// The counters under `kernel`; a package without one, or one this program
/// may not read, is left out.
pub(crate) fn read_energy(kernel: &Path, topology: &Topology) -> Vec<Energy> {
    topology
        .packages
        .iter()
        .filter_map(|package| {
            let dir = kernel.join(format!("class/powercap/intel-rapl:{}", package.id));
            let number =
                |file: &str| fs::read_to_string(dir.join(file)).ok()?.trim().parse::<u64>().ok();
            Some(Energy {
                package: package.id,
                uj: number("energy_uj")?,
                range: number("max_energy_range_uj")?,
            })
        })
        .collect()
}

/// The watts between two readings `seconds` apart.
fn watts(before: Energy, now: Energy, seconds: f64) -> f64 {
    let spent = if now.uj >= before.uj {
        now.uj - before.uj
    } else {
        now.range.saturating_sub(before.uj) + now.uj
    };
    spent as f64 / 1e6 / seconds
}

/// The percent of the time of `cpus` that was not idle.
fn busy(before: &Snapshot, now: &Snapshot, cpus: &[u32]) -> f64 {
    let (mut work, mut all) = (0, 0);
    for (cpu, times) in &now.cpus {
        let Some((_, was)) = before.cpus.iter().find(|(n, _)| n == cpu) else { continue };
        if !cpus.contains(cpu) {
            continue;
        }
        let grew = |now: u64, was: u64| now.checked_sub(was).unwrap_or(0);
        let used = grew(times.user_ns, was.user_ns) + grew(times.system_ns, was.system_ns);
        work += used;
        all += used + grew(times.idle_ns, was.idle_ns);
    }
    if all == 0 { f64::NAN } else { work as f64 * 100.0 / all as f64 }
}

/// Adds the series to `row`, over the `seconds` since `before`.
pub(crate) fn levels(
    before: Option<&Snapshot>,
    now: &Snapshot,
    seconds: f64,
    row: &mut Vec<(String, f64)>,
) {
    let packages = &now.topology.packages;
    for package in packages {
        let socket = format!("socket{}", package.id);
        if packages.len() > 1 {
            let share = before.map_or(f64::NAN, |before| busy(before, now, &package.cpus));
            row.push((named("cpu", &socket), share));
        }
        let of = |energy: &[Energy]| energy.iter().find(|e| e.package == package.id).copied();
        if let Some(energy) = of(&now.energy) {
            let power = before
                .and_then(|before| of(&before.energy))
                .map_or(f64::NAN, |was| watts(was, energy, seconds));
            row.push((named("cpu.power", &socket), power));
        }
        let corrected = |s: &Snapshot| {
            s.ras.counts.packages.iter().find(|(id, _)| *id == package.id).map(|p| p.1.corrected)
        };
        if let Some(count) = corrected(now) {
            let grew = before
                .and_then(corrected)
                .and_then(|was| count.checked_sub(was))
                .map_or(f64::NAN, |d| d as f64);
            row.push((named("ras.processor", &socket), grew));
        }
    }
    if now.topology.nodes.len() > 1 {
        for node in &now.topology.nodes {
            let used = node.bytes.saturating_sub(node.free) as f64;
            row.push((named("memory.used", &format!("node{}", node.id)), used));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::topology::tests::{folder, r740};
    use crate::proc::CpuTimes;

    fn snapshot(topology: Topology, user: u64, uj: u64) -> Snapshot {
        Snapshot {
            cpus: (0..88)
                .map(|cpu| {
                    let user_ns = if cpu % 2 == 0 { user } else { 0 };
                    let idle_ns = 100 - user_ns;
                    (cpu, CpuTimes { user_ns, idle_ns, ..CpuTimes::default() })
                })
                .collect(),
            energy: vec![Energy { package: 0, uj, range: 1_000_000_000 }],
            topology,
            ..Snapshot::default()
        }
    }

    #[test]
    fn each_socket_has_its_share_and_its_watts_across_a_wrap() {
        let dir = folder("sockets");
        r740(&dir, [1000, 1000]);
        let topology = Topology::read(&dir);
        let mut before = snapshot(topology.clone(), 0, 999_000_000);
        before.cpus.iter_mut().for_each(|(_, times)| times.idle_ns = 0);
        let now = snapshot(topology, 50, 599_000_000);
        let mut row = Vec::new();
        levels(Some(&before), &now, 10.0, &mut row);
        let value = |name: &str| row.iter().find(|(n, _)| n == name).unwrap().1;
        assert_eq!(value("cpu{socket0}"), 50.0);
        assert_eq!(value("cpu{socket1}"), 0.0);
        assert_eq!(value("cpu.power{socket0}"), 60.0);
        assert_eq!(value("memory.used{node1}"), 500.0 * 1024.0);
        let _ = fs::remove_dir_all(dir);
    }
}
