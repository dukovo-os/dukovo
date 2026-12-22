// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The processor packages (sockets) and what each says of itself (ADR
//! 0668): which CPUs are in one, their microcode, and the energy the
//! package has used, for `/kernel/devices/system/cpu` and
//! `/kernel/class/powercap`.
//!
//! [`find`] asks every CPU once, when they run, what its microcode is and
//! whether its package counts energy (`radix_sensors::rapl`). After that
//! one CPU of each package reads its counters, for a reader who asks at
//! least [`ENERGY_LIFE_NS`] after the last did.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_hal::{Cpu, CpuLocal, CpuPlace, MAX_CPUS, Smp, Timer};
use radix_klog::{info, warn};
use radix_sched::CpuSet;
use radix_sensors::rapl::Reading;
use radix_sync::{Mutex, SpinLock};

use crate::{Arch, sched, work};

/// The most packages whose energy is read and whose errors are counted:
/// twice as many as the largest x86-64 machines have.
pub const MAX_PACKAGES: usize = 16;

/// How long a reading of the energy lasts: 100 ms, with which the power
/// over a second is right to a tenth, and a reader who asks over and over
/// interrupts a CPU ten times a second at most.
const ENERGY_LIFE_NS: u64 = 100_000_000;

/// The microcode each CPU runs; 0 for one that said none.
static MICROCODE: [AtomicU32; MAX_CPUS] = [const { AtomicU32::new(0) }; MAX_CPUS];
/// What each package's counters last said, by the package's place in
/// [`all`]; `None` for one without a counter.
static ENERGY: [SpinLock<Option<Reading>>; MAX_PACKAGES] =
    [const { SpinLock::new(None) }; MAX_PACKAGES];
/// When they last did.
static READ_NS: AtomicU64 = AtomicU64::new(0);
/// One reader has the CPUs read the counters at a time.
static READING: Mutex<()> = Mutex::new(());

/// The packages, each by its id and its first CPU, in the order of those.
pub fn all() -> impl Iterator<Item = (u32, usize)> {
    let package = |cpu: usize| Arch::cpu_place(cpu).map(|place| place.package);
    (0..Arch::cpu_count()).filter_map(move |cpu| {
        let id = package(cpu)?;
        (!(0..cpu).any(|before| package(before) == Some(id))).then_some((id, cpu))
    })
}

/// The place in [`all`] of the package `id`, if it is among the first
/// [`MAX_PACKAGES`].
pub fn index(id: u32) -> Option<usize> {
    all().take(MAX_PACKAGES).position(|(package, _)| package == id)
}

/// The package of the CPU whose APIC ID is `id`.
pub fn of_apic(id: u64) -> Option<u32> {
    let mut cpus = 0..Arch::cpu_count();
    let cpu = cpus
        .find(|&cpu| Arch::cpu_info(cpu).is_some_and(|info| u64::from(info.hardware_id) == id))?;
    Some(Arch::cpu_place(cpu)?.package)
}

/// The CPUs that run threads and sit where `at` says.
pub fn cpus(at: impl Fn(CpuPlace) -> bool) -> CpuSet {
    let mut found = CpuSet::EMPTY;
    for cpu in sched::online().iter() {
        if Arch::cpu_place(cpu).is_some_and(&at) {
            found.insert(cpu);
        }
    }
    found
}

/// The revision of the microcode `cpu` runs, if its maker updates it.
pub fn microcode(cpu: usize) -> Option<u32> {
    MICROCODE.get(cpu).map(|slot| slot.load(Ordering::Relaxed)).filter(|&revision| revision != 0)
}

/// Asks every CPU for its microcode and its package's energy, and logs
/// which packages count it. Called once the CPUs run.
pub fn find() {
    work::on_each(&sched::online(), ask_here);
    READ_NS.store(Arch::now_ns(), Ordering::Relaxed);
    let packages = all().count();
    if packages > MAX_PACKAGES {
        warn!(
            "Processors: {packages} packages; the energy and the errors of the first \
             {MAX_PACKAGES} are kept"
        );
    }
    for (index, (id, _)) in all().take(MAX_PACKAGES).enumerate() {
        let Some(reading) = *ENERGY[index].lock() else { continue };
        match reading.rated_uw {
            Some(rated) => info!(
                "Processors: package {id} counts the energy it uses; it is rated for {} W",
                rated / 1_000_000
            ),
            None => info!("Processors: package {id} counts the energy it uses"),
        }
    }
}

/// On each CPU, once: its microcode, and its package's energy.
fn ask_here() {
    if let Some(slot) = MICROCODE.get(Arch::current_cpu()) {
        slot.store(Arch::microcode_revision().unwrap_or(0), Ordering::Relaxed);
    }
    read_here();
}

/// On the first CPU of each package: its counters are read. One that stands
/// at 0 the moment it wraps reads as none, and what it said last stays.
fn read_here() {
    let me = Arch::current_cpu();
    if let Some(index) = all().take(MAX_PACKAGES).position(|(_, first)| first == me)
        && let Some(reading) = Arch::package_energy()
    {
        let mut last = ENERGY[index].lock();
        *last = Some(reading.after(*last));
    }
}

/// What the counters of the package `id` said, no more than
/// [`ENERGY_LIFE_NS`] ago; `None` if it has none.
pub fn energy(id: u32) -> Option<Reading> {
    let slot = &ENERGY[index(id)?];
    // One that had none at the start has none now.
    if slot.lock().is_none() {
        return None;
    }
    let _one = READING.lock();
    if Arch::now_ns().saturating_sub(READ_NS.load(Ordering::Relaxed)) >= ENERGY_LIFE_NS {
        let mut readers = CpuSet::EMPTY;
        for (index, (_, cpu)) in all().take(MAX_PACKAGES).enumerate() {
            if ENERGY[index].lock().is_some() {
                readers.insert(cpu);
            }
        }
        work::on_each(&readers, read_here);
        READ_NS.store(Arch::now_ns(), Ordering::Relaxed);
    }
    *slot.lock()
}
