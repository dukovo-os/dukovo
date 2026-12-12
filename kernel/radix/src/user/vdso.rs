// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The vDSO and the clock page (ADR 0616): what `exec` maps into every
//! program so that it reads the clocks without a system call.
//!
//! At boot, once the clock is calibrated, the vDSO's image
//! (`radix_vdso::IMAGE`) is copied into frames of its own, and the clock
//! page the architecture keeps (`Timer::clock_page`, the wall clock's
//! `radix_hal::clock::ClockPage`) gets a frame object too. Both are kept
//! for good: nothing names them with a capability, so they are never
//! closed, zeroed or freed. `exec` maps the clock page read-only and the
//! vDSO read and execute right above it, where anonymous memory goes, and
//! gives the vDSO's address as AT_SYSINFO_EHDR; `fork` shares both, as it
//! shares every frame. A program may unmap them, which only costs it its
//! fast clocks, and may not make them writable: protection changes are
//! for anonymous memory only.
//!
//! Below the clock page is the clock offsets page (ADR 0956): how far the
//! clocks of the program's number space are from the machine's, which the
//! vDSO adds as the kernel's own readings for the process do. Every space
//! whose clocks are the machine's maps one page of zeros, kept for good
//! too; a number space given offsets has a page of its own
//! ([`offsets_page`]), which goes when the last space that maps it and the
//! number space have let go of it. A space takes its process's number
//! space's page as it is mapped, and again when the process joins a number
//! space or a restored thread is made in it ([`set_offsets`]), always
//! before the process runs.
//!
//! Where there is no image (other architectures) or programs may not read
//! the clock's counter, nothing is mapped and no AT_SYSINFO_EHDR given: C
//! libraries then make system calls for the time, as before. Programs the
//! kernel starts itself (`super::loader`) get no vDSO either, as they get
//! no auxiliary vector.
//!
//! A restore (ADR 0955) maps the vDSO where the checkpointed program had
//! it ([`map_at`]). The program may hold the addresses of its functions,
//! so another build of it is mapped only if its entry table, at a fixed
//! place in every build, has every entry the old one had: each exported
//! name is an entry of the table, which jumps to the function, and an
//! entry leads to the same function in every build.

use alloc::sync::Arc;

use radix_abi::address_space::PAGE_SIZE;
use radix_hal::{Timer, UserMode};
use radix_klog::{info, warn};
use radix_mm::{FRAMES, Flags, Owner};
use radix_posix::clocks::ClockOffsets;
use radix_sync::Once;

use radix_abi::errors::Kernel;

use super::memory::{FrameObject, FrameRef, SpaceObject};
use super::numbers::NumbersRef;
use super::{Result, error};
use crate::Arch;

/// The clock page's frame, the vDSO's, and the clock offsets page of every
/// space whose clocks are the machine's.
struct Pages {
    clock: FrameRef,
    image: FrameRef,
    no_offsets: FrameRef,
}

static PAGES: Once<Pages> = Once::new();

/// Makes the vDSO's frames, if programs are to have one. Called once at
/// boot, after the clock is calibrated and before any program runs.
pub fn init() {
    let image = radix_vdso::IMAGE;
    if image.is_empty() {
        return;
    }
    let Some(clock) = <Arch as Timer>::clock_page() else {
        info!("vDSO: none, as programs may not read the clock's counter");
        return;
    };
    let pages = (image.len() as u64).div_ceil(PAGE_SIZE);
    let order = pages.next_power_of_two().trailing_zeros();
    let flags = Flags { zero: true, ..Flags::MAY_SLEEP };
    let Ok(phys) = FRAMES.alloc(order, flags, Owner::Kernel) else {
        warn!("vDSO: none, as there was no memory for it");
        return;
    };
    let Ok(zeros) = FRAMES.alloc(0, flags, Owner::Kernel) else {
        // The image's frames, which nothing holds yet, go back.
        let _ = FRAMES.free(phys, order, Owner::Kernel);
        warn!("vDSO: none, as there was no memory for it");
        return;
    };
    Arch::write_frames(phys, image);
    let made = FrameObject::kept(clock, 1)
        .zip(FrameObject::kept(phys, pages))
        .zip(FrameObject::kept(zeros, 1));
    let Some(((clock, image), no_offsets)) = made else {
        warn!("vDSO: none, as there was no memory for it");
        return;
    };
    let _ = PAGES.set(Pages { clock, image, no_offsets });
    info!("vDSO: {pages} page(s), above the clock page");
}

/// Whether `frame` is the clock page's, the vDSO's or a clock offsets
/// page, the kernel's own, which no space writes: a futex word in one is
/// named by its space alone, as in a space's own memory.
pub fn is_kept(frame: &FrameRef) -> bool {
    is_offsets_page(frame)
        || PAGES.get().is_some_and(|pages| {
            Arc::ptr_eq(frame, &pages.clock) || Arc::ptr_eq(frame, &pages.image)
        })
}

/// Whether `frame` is a clock offsets page: the zeros of the spaces whose
/// clocks are the machine's, or a number space's own.
pub fn is_offsets_page(frame: &FrameRef) -> bool {
    frame.is_owned() || PAGES.get().is_some_and(|pages| Arc::ptr_eq(frame, &pages.no_offsets))
}

/// A clock offsets page of its own for a number space whose clocks are
/// `offsets` from the machine's (ADR 0956), to map below the clock page of
/// its processes' spaces: `None` if programs have no vDSO, or for no
/// offsets, whose spaces map the page of zeros all share.
///
/// # Errors
///
/// no_memory if there is no memory for the page.
pub fn offsets_page(offsets: ClockOffsets) -> Result<Option<FrameRef>> {
    if PAGES.get().is_none() || offsets == ClockOffsets::NONE {
        return Ok(None);
    }
    let flags = Flags { zero: true, ..Flags::MAY_SLEEP };
    let phys = FRAMES.alloc(0, flags, Owner::Kernel).map_err(|_| error(Kernel::NoMemory))?;
    Arch::write_frames(phys, &radix_vdso::offsets_page(offsets.monotonic_ns, offsets.boottime_ns));
    FrameObject::owned(phys).map(Some).ok_or(error(Kernel::NoMemory))
}

/// The clock offsets page the spaces of `numbers`' processes map: its own,
/// or the page of zeros for a number space with no offsets and the
/// machine's (`None`).
fn offsets_of(pages: &Pages, numbers: Option<&NumbersRef>) -> FrameRef {
    numbers.and_then(|numbers| numbers.clock_page()).unwrap_or_else(|| pages.no_offsets.clone())
}

/// Maps the clock offsets page of `numbers` (`None` for the machine's
/// number space), the clock page and the vDSO into `space`, a new space no
/// thread runs in: the vDSO's address, for AT_SYSINFO_EHDR, or `None` if
/// there is no vDSO.
///
/// # Errors
///
/// no_memory if the space has no room or no memory for them.
pub fn map(space: &SpaceObject, numbers: Option<&NumbersRef>) -> Result<Option<u64>> {
    let Some(pages) = PAGES.get() else { return Ok(None) };
    space.map_vdso(&offsets_of(pages, numbers), &pages.clock, &pages.image, None).map(Some)
}

/// Has the vDSO of `space`, if it has one, read the clock offsets of
/// `numbers` (`None` for the machine's number space): the number space its
/// process has joined, before the process runs.
///
/// # Errors
///
/// no_memory as [`SpaceObject::set_clock_offsets`].
pub fn set_offsets(space: &SpaceObject, numbers: Option<&NumbersRef>) -> Result<()> {
    let Some(pages) = PAGES.get() else { return Ok(()) };
    space.set_clock_offsets(&offsets_of(pages, numbers))
}

/// The most bytes of a build ID that [`map_at`] takes.
pub const BUILD_ID_MAX: usize = 64;

/// Maps the clock pages and the vDSO into `space`, a new space no thread
/// was made to run in, with the vDSO at `at`, as radix-address-space(2)'s
/// `map_vdso` does: where a checkpointed program had a vDSO of build
/// `build_id` with `entries` entries. Returns whether this vDSO is the
/// same build. The clock offsets page is the page of zeros until the
/// space's process joins its number space or a restored thread is made in
/// it ([`set_offsets`]), so the keeper may map the vDSO before or after it
/// restores the process.
///
/// # Errors
///
/// not_supported if there is no vDSO, or it is another build whose table
/// has fewer entries; already_mapped, busy and no_memory as
/// [`SpaceObject::map_vdso`] says.
pub fn map_at(space: &SpaceObject, at: u64, build_id: &[u8], entries: u32) -> Result<bool> {
    let Some(pages) = PAGES.get() else { return Err(error(Kernel::NotSupported)) };
    let image = radix_vdso::IMAGE;
    let same = radix_vdso::build_id(image) == Some(build_id);
    if !same && radix_vdso::entries(image).is_none_or(|has| has < entries) {
        return Err(error(Kernel::NotSupported));
    }
    space.map_vdso(&pages.no_offsets, &pages.clock, &pages.image, Some(at))?;
    if !same {
        space.set_vdso_moved(entries);
    }
    Ok(same)
}

/// What the region record of `space`'s vDSO names it by, for
/// radix-address-space(2)'s `regions`: this kernel's vDSO's build ID,
/// empty if it has none, and how many entries of its table the program
/// calls through. That is all of them, but after a restore from another
/// build ([`map_at`]): the program found its entries in the old build,
/// so a restore elsewhere needs no more than the old table's.
pub fn named(space: &SpaceObject) -> (&'static [u8], u32) {
    let image = radix_vdso::IMAGE;
    let build_id = radix_vdso::build_id(image).unwrap_or(&[]);
    let entries = radix_vdso::entries(image).unwrap_or(0);
    (build_id, space.vdso_moved().map_or(entries, |old| old.min(entries)))
}

/// Whether `address` is in `space`'s vDSO.
pub fn holds(space: &SpaceObject, address: u64) -> bool {
    let code = space.vdso_code();
    let size = (radix_vdso::IMAGE.len() as u64).next_multiple_of(PAGE_SIZE);
    code != 0 && address >= code && address - code < size
}

/// Whether a thread of a restored program may go on at `address` in
/// `space` (ADR 0955): anywhere but in a vDSO of another build than the
/// program had, where only the first `entries` entries of the table, the
/// old table's, are the same code.
pub fn may_resume_at(space: &SpaceObject, address: u64) -> bool {
    let Some(entries) = space.vdso_moved() else { return true };
    if !holds(space, address) {
        return true;
    }
    radix_vdso::in_table(address - space.vdso_code(), entries)
}
