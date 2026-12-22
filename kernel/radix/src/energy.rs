// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The energy that each processor package counts of itself
//! (`radix_sensors::energy`, ADR 1186), for `/kernel/class/powercap`.
//!
//! A package's counters are read by a CPU of it: by the caller's where that
//! is one, which is always so on a machine with one package, else by every
//! CPU, each of which keeps what it read.

use core::fmt::{self, Write};

use radix_hal::{Cpu, CpuLocal, MAX_CPUS, Smp};
use radix_klog::{TextBuf, info};
use radix_sensors::energy::{Count, Counts, Domain};
use radix_sync::{Once, SpinLock};

use crate::{Arch, work};

/// What each CPU last read of its package's counters.
static COUNTS: [SpinLock<Option<Counts>>; MAX_CPUS] = [const { SpinLock::new(None) }; MAX_CPUS];

/// How many packages have counters; they are numbered from 0.
static PACKAGES: Once<u32> = Once::new();

/// Finds the counters, and logs what they count.
pub fn find() {
    if Arch::energy().is_none() {
        return;
    }
    read_all();
    let packages = (0..Arch::cpu_count()).filter_map(Arch::cpu_place).map(|place| place.package);
    let packages = PACKAGES.call_once(|| packages.max().map_or(1, |last| last + 1));
    let mut line = TextBuf::<64>::new();
    zones(&mut |zone| {
        if zone.package == 0 {
            let comma = if line.is_empty() { "" } else { ", " };
            let _ = write!(line, "{comma}{}", zone.domain.name());
        }
    });
    info!(
        "Sensors: {packages} processor package{} count{} the energy used: {}",
        if *packages == 1 { "" } else { "s" },
        if *packages == 1 { "s" } else { "" },
        line.as_str()
    );
}

/// One counter: of what, and of which package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    /// The package's number.
    pub package: u32,
    /// What it counts.
    pub domain: Domain,
}

/// Calls `found` with every counter there is, package by package.
pub fn zones(found: &mut dyn FnMut(Zone)) {
    for package in 0..PACKAGES.get().copied().unwrap_or(0) {
        let Some(counts) = kept(package) else { continue };
        for domain in Domain::ALL {
            if counts.of(domain).is_some() {
                found(Zone { package, domain });
            }
        }
    }
}

/// What the counter `zone` says now.
pub fn read(zone: Zone) -> Option<Count> {
    let here = {
        Arch::preempt_disable();
        let mine = Arch::cpu_place(Arch::current_cpu()).unwrap_or_default().package;
        let counts = if mine == zone.package { Arch::energy() } else { None };
        Arch::preempt_enable();
        counts
    };
    let counts = here.or_else(|| {
        read_all();
        kept(zone.package)
    })?;
    counts.of(zone.domain)
}

/// Where the counter `zone` comes back to 0, in microjoules.
pub fn range(zone: Zone) -> Option<u64> {
    kept(zone.package)?.of(zone.domain).map(|count| count.range)
}

/// Writes `zone`'s name, as Linux names it: `package-0`, `core`.
pub fn write_name(zone: Zone, out: &mut dyn Write) -> fmt::Result {
    out.write_str(zone.domain.name())?;
    if zone.domain == Domain::Package { write!(out, "-{}", zone.package) } else { Ok(()) }
}

/// What a CPU of `package` last read.
fn kept(package: u32) -> Option<Counts> {
    (0..Arch::cpu_count())
        .filter(|&cpu| Arch::cpu_place(cpu).unwrap_or_default().package == package)
        .find_map(|cpu| *COUNTS[cpu].lock())
}

/// Has every CPU read its package's counters.
fn read_all() {
    Arch::preempt_disable();
    let me = Arch::current_cpu();
    read_here();
    Arch::preempt_enable();
    work::on_others(me, read_here);
}

fn read_here() {
    *COUNTS[Arch::current_cpu()].lock() = Arch::energy();
}
