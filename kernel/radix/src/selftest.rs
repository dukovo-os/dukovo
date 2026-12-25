// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Self-tests chosen with `selftest=name`, which `ob test` boots to check
//! the paths that only run when something goes wrong.
//!
//! - `page-fault` touches an unmapped address. The page fault must panic
//!   with a register dump and a backtrace that names this module.
//! - `crash-reboot` panics, and after the restart checks that the crash
//!   log kept the panic report. It needs a restart that keeps RAM, which is
//!   why `ob test` runs it without QEMU's `-no-reboot`.
//! - `breakpoint` runs a breakpoint instruction: `kdb` takes it when booted
//!   with the `kdb` flag, otherwise it is logged and skipped.
//! - `mm-stress` runs the heap stress test on every CPU at once, maps and
//!   unmaps areas (with TLB shootdowns) alongside, and then checks that
//!   nothing leaked and nothing was damaged.
//! - `stack-overflow` recurses until the stack runs into its guard page,
//!   which must panic with a report that says so.
//! - `smep` and `smap` make the kernel run and read a user page, which must
//!   fault (or report that the CPU lacks the feature).
//! - `msr` reads a model-specific register every CPU has and one none
//!   has, whose fault must only fail the read (the sensors' reads, ADR
//!   0205).
//! - `tlb` checks TLB shootdowns and address-space switches (with PCIDs
//!   when the CPU has them) on every CPU.
//! - `copy` has `memcpy` copy each size up to 1,100 bytes, past each way
//!   the x86-64 kernel's own copies by (ADR 0775), from and to each place
//!   in a quadword, and checks that it writes nothing around the copy.
//! - `caps` runs the capability store's test suite (`captest`): no
//!   capability can be forged or its rights widened, revocation reaches
//!   everything derived, also while other CPUs derive, a file released
//!   twice in one change is dropped once the store's locks have gone, and
//!   nothing leaks.
//! - `fpu`, `sched-fair`, `sched-rt`, `sched-pi`, `sched-mutex`,
//!   `sched-balance`, `sched-hand-on`, `lockdep`, `rcu` and `oom` test the
//!   scheduler, mutexes, the lock checker, RCU and the out-of-memory
//!   policy (`schedtest`).
//! - `user`, `ipc`, `fuzz` and `bench` start user-mode programs from the
//!   `usertests` boot module: system calls and faults, IPC between
//!   programs, random system calls, and the benchmarks (`usertest`).
//! - `gpio` fires the firmware's events on the GPIO controllers the `gpio`
//!   boot test's SSDT names, and checks that each runs its method once
//!   (`gpio`).
//! - `i2c` checks how the I2C controllers the `i2c` boot test's SSDT
//!   names were set up, the devices found on their buses, and a transfer
//!   on each (`i2c::designware`).
//! - `acpi-method` checks nothing: it gives the kernel the root's file
//!   `/kernel/test/acpi-method`, which runs the AML method whose path is
//!   written to it, for the `acpi-power` boot test (`acpi::hook`).
//! - `ps2-pad` checks nothing: it gives the kernel the root's file
//!   `/kernel/test/ps2-pad`, which puts a simulated touchpad behind the
//!   second PS/2 port, for the `input-ps2-pads` boot test
//!   (`input::ps2hook`).
//! - `stuck-end` powers the machine off while a thread keeps the list of
//!   disks for good, which must be told of and must not keep the machine on
//!   (`user::power`).
//! - `slow-end` has the kernel lose patience after 3 seconds with an end of
//!   the machine that comes no further, for the boot test of that name,
//!   whose disk is slower than that (`user::power`).

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_hal::cmdline::SELFTESTS;
use radix_hal::{Cpu, CpuLocal, FaultTest, PageTable, Platform, Smp, Timer};
use radix_klog::crashlog::Ending;
use radix_klog::{error, info, warn};
use radix_mm::stress::{self, StressReport};
use radix_mm::vrange::EXTENTS;
use radix_mm::{FRAMES, Flags, HEAP, HeapStats, Owner};

use crate::panic::SELFTEST_MARKER;
use crate::{Arch, captest, crashlog, iommutest, schedtest, usertest, work};

/// Runs the self-test called `name`.
pub fn run(name: &str) {
    match name {
        "page-fault" => fault("page-fault", FaultTest::Unmapped, "touching an unmapped address"),
        "crash-reboot" => crash_reboot(),
        "breakpoint" => breakpoint(),
        "mm-stress" => mm_stress(),
        "stack-overflow" => stack_overflow(),
        "smep" => fault("smep", FaultTest::UserCode, "running code in a user page"),
        "smap" => fault("smap", FaultTest::UserData, "reading a user page"),
        "tlb" => tlb(),
        "msr" => msr(),
        "copy" => copy(),
        "caps" => captest::run(),
        "fpu" => schedtest::fpu(),
        "sched-fair" => schedtest::fair(),
        "sched-rt" => schedtest::rt(),
        "sched-pi" => schedtest::pi(),
        "sched-mutex" => schedtest::mutex(),
        "sched-balance" => schedtest::balance(),
        "sched-hand-on" => schedtest::hand_on(),
        "lockdep" => schedtest::lockdep(),
        "rcu" => schedtest::rcu(),
        "oom" => schedtest::oom(),
        "user" => usertest::user(),
        "ipc" => usertest::ipc(),
        "fuzz" => usertest::fuzz(),
        "bench" => usertest::bench(),
        "iommu" => iommutest::run(),
        "net" => crate::net::selftest(),
        "gpio" => crate::gpio::selftest(),
        "i2c" => crate::i2c::designware::selftest(),
        "acpi-method" => {
            crate::acpi::hook::allow();
            info!(
                "selftest acpi-method: /kernel/test/acpi-method runs the AML method written to it"
            );
        }
        "ps2-pad" => {
            crate::input::allow_ps2_pad_hook();
            info!(
                "selftest ps2-pad: /kernel/test/ps2-pad puts a simulated touchpad behind the port"
            );
        }
        "stuck-end" => crate::user::power::selftest_stuck_end(),
        "slow-end" => crate::user::power::selftest_slow_end(),
        _ => warn!("selftest: no test called `{name}`; the tests are {SELFTESTS:?}"),
    }
}

#[inline(never)]
fn fault(name: &str, test: FaultTest, what: &str) {
    info!("selftest {name}: {what}; a page-fault panic follows");
    let reason = Arch::self_test_fault(test);
    warn!("selftest {name}: skipped; {reason}");
}

#[inline(never)]
fn crash_reboot() {
    if !crashlog::active() {
        error!("selftest crash-reboot: failed; there is no crash log on this boot");
        return;
    }
    match crashlog::previous(SELFTEST_MARKER) {
        Some((Ending::Panicked, true)) => {
            info!(
                "selftest crash-reboot: passed; the previous boot's panic report survived the restart"
            );
        }
        Some((ending, true)) => {
            error!(
                "selftest crash-reboot: failed; the previous boot panicked as planned, but its log \
                 says it {ending}"
            );
        }
        _ => {
            info!("selftest crash-reboot: panicking now; the next boot checks the crash log");
            panic!("{SELFTEST_MARKER}");
        }
    }
}

#[inline(never)]
fn breakpoint() {
    info!("selftest breakpoint: running a breakpoint instruction");
    Arch::breakpoint();
    info!("selftest breakpoint: passed; execution continued after the breakpoint");
}

/// Heap operations per CPU in `mm-stress`: with 4 CPUs, tens of millions
/// of objects are allocated and freed (the Phase 2 exit criterion).
const STRESS_OPERATIONS: u64 = 12_500_000;
/// Areas each CPU maps and unmaps in `mm-stress`.
const STRESS_AREAS: u64 = 200;
/// Areas `mm-stress` maps in a row and gives back every other one first, so
/// that the mapping window's free space is in more pieces than its table
/// holds.
const STRESS_SCATTERED: usize = 2 * (EXTENTS + 32);
/// Rounds of large heap requests each CPU makes in `mm-stress` while
/// memory is in pieces, three requests a round.
const STRESS_PIECES: u64 = 40;

/// Times `mm-stress` counts the heap and the frames before it says what
/// leaked: other CPUs' kernel threads use the heap while it counts.
const STRESS_COUNTS: u32 = 5;

/// Every CPU's results, added up.
static STRESS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Every CPU's [`stress::AreaReport`], added up.
static PIECES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// One CPU's part of `mm-stress`.
fn stress_worker() {
    let cpu = Arch::current_cpu();
    let report = stress::run(&HEAP, 0x5eed_0000 + cpu as u64, STRESS_OPERATIONS);
    // Areas in the mapping window, checked to be zeroed, then unmapped:
    // each unmapping shoots the area down on every CPU.
    let mut area_errors = 0;
    for round in 0..STRESS_AREAS {
        let pages = 1 + (round as usize + cpu) % 8;
        let Some(area) = Arch::map_area(pages) else {
            area_errors += 1;
            continue;
        };
        let (mut first, mut last) = ([0xffu8; 8], [0xffu8; 8]);
        let end = area + pages * 4096 - 8;
        if !Arch::read(area, &mut first)
            || !Arch::read(end, &mut last)
            || first != [0; 8]
            || last != [0; 8]
        {
            area_errors += 1;
        }
        Arch::unmap_area(area, pages);
    }
    for (total, value) in STRESS.iter().zip([
        report.allocations,
        report.frees,
        report.failures,
        report.mismatches,
        area_errors,
    ]) {
        total.fetch_add(value, Ordering::Relaxed);
    }
}

/// The heap and the frames once the heap's caches are drained, counted
/// again until two counts agree or, after the run, the count equals
/// `before`. The kernel's other threads go on using the heap, and a count
/// is no single moment: a thread that frees its first object after the
/// drain makes its CPU a new magazine, which can be counted as a caller's
/// object; another may fill its cache from a class already counted. Such
/// a count settles 10 ms later, and a leak does not.
fn stress_counts(frames: impl Fn() -> u64, before: Option<(HeapStats, u64)>) -> (HeapStats, u64) {
    let count = || {
        HEAP.drain();
        (HEAP.stats(), frames())
    };
    let same = |a: &(HeapStats, u64), b: &(HeapStats, u64)| {
        (a.0.objects, a.0.large_blocks, a.0.areas, a.1)
            == (b.0.objects, b.0.large_blocks, b.0.areas, b.1)
    };
    let mut last = count();
    for _ in 1..STRESS_COUNTS {
        if before.as_ref().is_some_and(|before| same(&last, before)) {
            break;
        }
        crate::sched::sleep_ns(10_000_000);
        let next = count();
        if before.is_none() && same(&next, &last) {
            break;
        }
        last = next;
    }
    last
}

/// One CPU's large heap requests in `mm-stress`, while memory is in
/// pieces.
fn pieces_worker() {
    let report = stress::areas(&HEAP, STRESS_PIECES);
    for (total, value) in
        PIECES.iter().zip([report.areas, report.blocks, report.failures, report.mismatches])
    {
        total.fetch_add(value, Ordering::Relaxed);
    }
}

/// Gives back areas of the mapping window while its free space is in more
/// pieces than its table holds, as the stacks of thousands of threads are
/// that end in any order: the window may keep a place for good, but a panic
/// would be the end of the machine. Returns how many areas failed to map.
fn scattered_areas() -> usize {
    let mut areas = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if areas.try_reserve_exact(STRESS_SCATTERED).is_err() {
        return STRESS_SCATTERED;
    }
    for _ in 0..STRESS_SCATTERED {
        if let Some(area) = Arch::map_area(1) {
            let _ = areas.push_within_capacity(area);
        }
    }
    let failed = STRESS_SCATTERED - areas.len();
    for first in [0, 1] {
        for &area in areas.iter().skip(first).step_by(2) {
            Arch::unmap_area(area, 1);
        }
    }
    failed
}

#[inline(never)]
fn mm_stress() {
    let me = Arch::current_cpu();
    let cpus = (0..Arch::cpu_count())
        .filter(|&cpu| Arch::cpu_info(cpu).is_some_and(|info| info.online))
        .count();
    info!(
        "selftest mm-stress: {STRESS_OPERATIONS} heap operations, {STRESS_AREAS} mapped areas \
         and, with memory in pieces, {} large heap requests on each of {cpus} CPUs",
        STRESS_PIECES * 3
    );
    // Free frames, plus the ones the run may keep for good: page tables of
    // the mapping window and caches of CPUs that had not used the heap.
    let frames = || {
        FRAMES.free_pages()
            + FRAMES.owner_pages(Owner::PageTable)
            + FRAMES.owner_pages(Owner::PerCpu)
    };
    let before = stress_counts(frames, None);
    let started = Arch::now_ns();
    work::on_all(me, stress_worker);
    let millis = (Arch::now_ns() - started) / 1_000_000;
    // Then with no block larger than a frame free, where the heap serves
    // large requests with areas (ADR 0524), on every CPU at once.
    let pieces = stress::break_up(&FRAMES);
    let kept = pieces.kept();
    work::on_all(me, pieces_worker);
    pieces.join();
    let scattered_failed = scattered_areas();
    let after = stress_counts(frames, Some(before));
    let [allocations, frees, failures, mismatches, area_errors] =
        STRESS.each_ref().map(|total| total.load(Ordering::Relaxed));
    let report = StressReport { allocations, frees, failures, mismatches };
    info!(
        "selftest mm-stress: {} objects allocated and {} freed in {}.{:03} s ({} failed for lack \
         of memory)",
        report.allocations,
        report.frees,
        millis / 1000,
        millis % 1000,
        report.failures
    );
    let mut problems = 0;
    let mut problem = |what: core::fmt::Arguments<'_>| {
        error!("selftest mm-stress: {what}");
        problems += 1;
    };
    if report.mismatches > 0 {
        problem(format_args!("{} objects were damaged or handed out twice", report.mismatches));
    }
    if report.allocations != report.frees {
        problem(format_args!(
            "{} objects were allocated but never freed",
            report.allocations.abs_diff(report.frees)
        ));
    }
    if area_errors > 0 {
        problem(format_args!("{area_errors} mapped areas failed or were not zeroed"));
    }
    if scattered_failed > 0 {
        problem(format_args!("{scattered_failed} of {STRESS_SCATTERED} areas in a row failed"));
    }
    let [areas, blocks, area_failures, area_mismatches] =
        PIECES.each_ref().map(|total| total.load(Ordering::Relaxed));
    info!(
        "selftest mm-stress: with {kept} frames taken to leave memory in pieces, areas served \
         {areas} large heap requests"
    );
    if blocks > 0 || area_failures > 0 {
        problem(format_args!(
            "with memory in pieces, {blocks} large heap requests got blocks and {area_failures} \
             failed; areas should have served them all"
        ));
    }
    if area_mismatches > 0 {
        problem(format_args!("{area_mismatches} heap areas were not zeroed or were damaged"));
    }
    if after.0.areas != before.0.areas {
        problem(format_args!("the heap holds {} areas, {} before", after.0.areas, before.0.areas));
    }
    if after.0.objects != before.0.objects || after.0.large_blocks != before.0.large_blocks {
        problem(format_args!(
            "the heap holds {} objects and {} large blocks, {} and {} before",
            after.0.objects, after.0.large_blocks, before.0.objects, before.0.large_blocks
        ));
    }
    if after.0.corruptions > before.0.corruptions {
        problem(format_args!("the heap found {} damaged objects", after.0.corruptions));
    }
    if after.1 != before.1 {
        problem(format_args!("{} frames were lost", before.1.abs_diff(after.1)));
    }
    if let Err(err) = FRAMES.check() {
        problem(format_args!("the frame allocator is inconsistent: {err}"));
    }
    if problems == 0 {
        info!("selftest mm-stress: passed; nothing leaked and nothing was damaged");
    }
}

/// Uses `depth` KiB of stack, then more, until the guard page stops it.
#[inline(never)]
fn recurse(depth: u64) -> u64 {
    let mut frame = [0u8; 1024];
    frame[0] = depth as u8;
    let frame = core::hint::black_box(frame);
    if depth == u64::MAX {
        return u64::from(frame[1]);
    }
    recurse(depth + 1).wrapping_add(u64::from(frame[0]))
}

#[inline(never)]
fn stack_overflow() {
    info!("selftest stack-overflow: recursing until the stack guard page; a panic follows");
    let result = recurse(0);
    error!("selftest stack-overflow: failed; the recursion returned {result}");
}

#[inline(never)]
fn msr() {
    match Arch::self_test_msr() {
        Some(Ok(None)) => info!(
            "selftest msr: passed; a register every CPU has reads, and a read of one none has \
             faults and goes on"
        ),
        Some(Ok(Some(value))) => warn!(
            "selftest msr: skipped; MSR 2FFF_FFFFh, which no processor has, read as {value:#x}, \
             so this machine does not fault on unknown MSRs (QEMU without KVM does not)"
        ),
        Some(Err(what)) => error!("selftest msr: failed; {what}"),
        None => warn!("selftest msr: skipped; this architecture has no model-specific registers"),
    }
}

/// The largest copy `copy` makes: past each way the x86-64 kernel's
/// `memcpy` copies by, which change at 16, 32 and 512 bytes (ADR 0775).
const COPY_MAX: usize = 1100;

/// The places in a quadword `copy` starts each copy's source and
/// destination at.
const COPY_PLACES: usize = 8;

/// What `copy` fills its destination with; no source byte is this.
const COPY_GUARD: u8 = 0xFF;

/// A way of copying the `copy` self-test checks: one slice to another
/// of its length.
type CopyWay = fn(&mut [u8], &[u8]);

/// The `copy` self-test: `memcpy`, and the copy for write-combining
/// memory (ADR 0718), each copy each size up to [`COPY_MAX`] bytes from
/// each of [`COPY_PLACES`] places in a quadword to each, and write
/// nothing before or after what they copy.
#[inline(never)]
fn copy() {
    let len = COPY_MAX + COPY_PLACES;
    let mut source = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    let mut target = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if source.try_reserve_exact(len).is_err() || target.try_reserve_exact(len).is_err() {
        error!("selftest copy: failed; there is no room for two buffers of {len} bytes");
        return;
    }
    for i in 0..len {
        // 1 to 251, so that a byte differs from those near it.
        let _ = source.push_within_capacity((i % 251 + 1).to_le_bytes()[0]);
        let _ = target.push_within_capacity(COPY_GUARD);
    }
    let ways: [(&str, CopyWay); 2] = [
        ("memcpy", |to, from| to.copy_from_slice(from)),
        ("the copy in order", Arch::copy_in_order),
    ];
    let mut copies: u32 = 0;
    for (name, way) in ways {
        match copies_exactly(way, &source, &mut target) {
            Ok(made) => copies += made,
            Err((size, from, to, copied)) => {
                error!(
                    "selftest copy: failed; {name}, copying {size} bytes from byte {from} of a \
                     quadword to byte {to}, {}",
                    if copied { "wrote past their ends" } else { "did not copy them" }
                );
                return;
            }
        }
    }
    info!(
        "selftest copy: passed; {copies} copies of 0 to {COPY_MAX} bytes between each place in \
         a quadword, by memcpy and in order"
    );
}

/// Copies each size up to [`COPY_MAX`] bytes of `source` to `target` by
/// `way`, from each of [`COPY_PLACES`] places in a quadword to each.
/// Returns how many copies that was, or the first that went wrong: its
/// size, its two places, and whether the bytes themselves were copied.
fn copies_exactly(
    way: CopyWay,
    source: &[u8],
    target: &mut [u8],
) -> Result<u32, (usize, usize, usize, bool)> {
    let mut copies = 0;
    for size in 0..=COPY_MAX {
        for from in 0..COPY_PLACES {
            for to in 0..COPY_PLACES {
                target.fill(COPY_GUARD);
                // Known only as it runs, so that the copy calls `memcpy`
                // rather than moves the compiler picks for one size.
                let size = core::hint::black_box(size);
                way(&mut target[to..to + size], &source[from..from + size]);
                let copied = target[to..to + size] == source[from..from + size];
                let around =
                    target[..to].iter().chain(&target[to + size..]).all(|&b| b == COPY_GUARD);
                if !copied || !around {
                    return Err((size, from, to, copied));
                }
                copies += 1;
            }
        }
    }
    Ok(copies)
}

fn tlb() {
    let me = Arch::current_cpu();
    let on_others = |job: fn()| work::on_others(me, job);
    match Arch::self_test_tlb(&on_others) {
        Ok(()) => info!("selftest tlb: passed; shootdowns and address-space switches are correct"),
        Err(what) => error!("selftest tlb: failed; {what}"),
    }
}
