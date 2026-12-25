// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot report: memory map, reservations, frame allocator zones, the
//! heap and CPUs.

use core::fmt;

use radix_hal::{
    BootParams, CpuInfo, CpuPlace, InterruptController, MemoryKind, MemoryRegion, PageTable,
    Reservation, Smp, Timer,
};
use radix_klog::info;
use radix_mm::{FRAMES, HEAP, PAGE_SIZE};

use crate::Arch;

/// A byte count in the largest whole unit.
pub struct Size(pub u64);

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let units = [("GiB", 1u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
        for (unit, size) in units {
            if self.0 >= size && self.0.is_multiple_of(size) || self.0 >= 16 * size {
                return write!(f, "{} {unit}", self.0 / size);
            }
        }
        write!(f, "{} bytes", self.0)
    }
}

/// Writes the memory map, one line per region.
pub fn write_memory_map(regions: &[MemoryRegion], line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    for region in regions {
        line(format_args!(
            "  {:#014x}-{:#014x} {:>9}  {}",
            region.start,
            region.end - 1,
            Size(region.len()).to_string_buf().as_str(),
            region.kind
        ));
    }
}

/// Writes the reservations, one line per range.
pub fn write_reservations(reservations: &[Reservation], line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    for r in reservations {
        line(format_args!(
            "  {:#014x}-{:#014x} {:>9}  {}",
            r.start,
            r.end - 1,
            Size(r.end - r.start).to_string_buf().as_str(),
            r.name
        ));
    }
}

impl Size {
    fn to_string_buf(&self) -> radix_klog::TextBuf<16> {
        use core::fmt::Write;
        let mut buf = radix_klog::TextBuf::new();
        let _ = write!(buf, "{self}");
        buf
    }
}

/// Logs the memory map and the kernel's reservations.
pub fn memory(params: &BootParams) {
    let usable = usable_memory(params);
    let regions = params.memory_map.iter().filter(|r| r.kind == MemoryKind::Usable).count();
    info!("Memory: {} MiB usable in {regions} regions; memory map:", usable >> 20);
    write_memory_map(params.memory_map, &mut |args| info!("{args}"));
    info!("Memory: reserved by the kernel:");
    write_reservations(params.reservations, &mut |args| info!("{args}"));
}

/// Bytes of memory the firmware's map gives as usable.
pub fn usable_memory(params: &BootParams) -> u64 {
    params.memory_map.iter().filter(|r| r.kind == MemoryKind::Usable).map(MemoryRegion::len).sum()
}

/// Writes the frame allocator's zones, one line each.
pub fn write_zones(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    FRAMES.zone_stats(|zone| {
        line(format_args!(
            "  node {} {:<6} {:#014x}-{:#014x} {:>9} managed, {:>9} free, {:>7} reserve",
            zone.node,
            zone.kind.name(),
            zone.span.0,
            zone.span.1.saturating_sub(1),
            Size(zone.managed * PAGE_SIZE as u64).to_string_buf().as_str(),
            Size(zone.free * PAGE_SIZE as u64).to_string_buf().as_str(),
            Size(zone.reserve * PAGE_SIZE as u64).to_string_buf().as_str(),
        ));
    });
}

/// Writes the heap's totals and its size classes, one line each.
pub fn write_heap(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let stats = HEAP.stats();
    line(format_args!(
        "Heap: {} objects in use ({}), {} cached in magazines, {} of slabs, {} large blocks \
         ({}), {} areas ({}); {} failed requests, {} damaged objects found",
        stats.objects,
        Size(stats.object_bytes).to_string_buf().as_str(),
        stats.cached,
        Size(stats.slab_bytes).to_string_buf().as_str(),
        stats.large_blocks,
        Size(stats.large_bytes).to_string_buf().as_str(),
        stats.areas,
        Size(stats.area_bytes).to_string_buf().as_str(),
        stats.failures,
        stats.corruptions
    ));
    HEAP.class_stats(|class| {
        line(format_args!(
            "  {:>5} bytes: {:>5} slabs ({:>9}), {:>7} in use, {:>6} cached{}",
            class.size,
            class.slabs,
            Size(class.slab_bytes).to_string_buf().as_str(),
            class.in_use,
            class.cached,
            if class.quarantined > 0 { ", has quarantined slabs" } else { "" }
        ));
    });
}

/// Logs the frame allocator's zones once it has started.
pub fn frames() {
    if !FRAMES.is_running() {
        info!("Memory: the frame allocator did not start");
        return;
    }
    info!(
        "Memory: {} free of {} in the frame allocator's zones:",
        Size(FRAMES.free_pages() * PAGE_SIZE as u64),
        Size(FRAMES.managed_pages() * PAGE_SIZE as u64)
    );
    write_zones(&mut |args| info!("{args}"));
}

/// Writes one line per CPU.
pub fn write_cpus(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    for index in 0..Arch::cpu_count() {
        let Some(CpuInfo { hardware_id, boot_cpu, online, .. }) = Arch::cpu_info(index) else {
            continue;
        };
        line(format_args!(
            "  cpu{index}: APIC ID {hardware_id}{}, {}",
            if boot_cpu { ", boot CPU" } else { "" },
            if online { "online" } else { "offline" }
        ));
    }
}

/// Writes the CPUs, with the timer interrupts and pings each has taken:
/// for kdb's `cpus` and the crash dump.
pub fn write_cpu_activity(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    line(format_args!(
        "{} CPUs, interrupts by {}, timer at {} Hz:",
        Arch::cpu_count(),
        Arch::name(),
        Arch::tick_hz()
    ));
    for index in 0..Arch::cpu_count() {
        let Some(cpu) = Arch::cpu_info(index) else { continue };
        line(format_args!(
            "  cpu{index}: APIC ID {}{}, {}, {} timer interrupts, {} pings",
            cpu.hardware_id,
            if cpu.boot_cpu { ", boot CPU" } else { "" },
            if cpu.online { "online" } else { "offline" },
            Arch::ticks(index),
            Arch::pings_received(index)
        ));
    }
}

/// Writes the memory map, the kernel's reservations, the frame allocator's
/// zones and the page cache: for kdb's `mem` and the crash dump.
pub fn write_memory(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let Some(boot) = crate::boot_summary() else {
        line(format_args!("the memory map was not recorded"));
        return;
    };
    line(format_args!("Memory map:"));
    write_memory_map(boot.memory_map, line);
    line(format_args!("Reserved by the kernel:"));
    write_reservations(boot.reservations, line);
    line(format_args!("Frame allocator zones:"));
    write_zones(line);
    let (dropped, failed) = crate::fs::writeback::stats();
    let (throttled, stuck) = crate::fs::writeback::throttle_stats();
    line(format_args!(
        "Page cache: {} pages held, {} waiting to be written beside {} \
         of the filesystems' own, {dropped} dropped to reclaim \
         memory, {failed} failed write-backs; {throttled} writers waited for write-back, \
         {stuck} gave up on a disk that took nothing",
        radix_block::mem::pages(),
        radix_vfs::cache::dirty_pages(),
        radix_vfs::unwritten::held_pages()
    ));
    Arch::describe(line);
}

/// Logs the CPU list, and how the CPUs group.
pub fn cpus(online: usize) {
    info!("CPUs: {online} of {} online:", Arch::cpu_count());
    write_cpus(&mut |args| info!("{args}"));
    write_topology(&mut |args| info!("{args}"));
}

/// Writes how the CPUs group: into cores, last-level caches, packages and
/// NUMA nodes (ADR 0797).
pub fn write_topology(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let count = Arch::cpu_count();
    // How many CPUs have no CPU before them in the same group. Quadratic,
    // but done once at boot over at most a few hundred CPUs.
    let groups = |same: fn(&CpuPlace, &CpuPlace) -> bool| {
        (0..count)
            .filter_map(|index| Some((index, Arch::cpu_place(index)?)))
            .filter(|(index, place)| {
                !(0..*index).any(|other| Arch::cpu_place(other).is_some_and(|o| same(place, &o)))
            })
            .count()
    };
    let cores = groups(|a, b| a.package == b.package && a.node == b.node && a.core == b.core);
    let caches = groups(|a, b| a.package == b.package && a.node == b.node && a.cache == b.cache);
    let packages = groups(|a, b| a.package == b.package);
    let nodes = groups(|a, b| a.node == b.node);
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    line(format_args!(
        "CPU topology: {count} hardware thread{} on {cores} core{}, {caches} last-level \
         cache{}, {packages} package{}, {nodes} NUMA node{}",
        plural(count),
        plural(cores),
        plural(caches),
        plural(packages),
        plural(nodes)
    ));
}
