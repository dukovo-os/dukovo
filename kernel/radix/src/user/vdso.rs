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
use radix_sync::Once;

use radix_abi::errors::Kernel;

use super::memory::{FrameObject, FrameRef, SpaceObject};
use super::{Result, error};
use crate::Arch;

/// The clock page's frame and the vDSO's.
struct Pages {
    clock: FrameRef,
    image: FrameRef,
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
    Arch::write_frames(phys, image);
    let made = FrameObject::kept(clock, 1).zip(FrameObject::kept(phys, pages));
    let Some((clock, image)) = made else {
        warn!("vDSO: none, as there was no memory for it");
        return;
    };
    let _ = PAGES.set(Pages { clock, image });
    info!("vDSO: {pages} page(s), above the clock page");
}

/// Whether `frame` is the clock page's or the vDSO's, the kernel's own,
/// which no space writes: a futex word in one is named by its space
/// alone, as in a space's own memory.
pub fn is_kept(frame: &FrameRef) -> bool {
    PAGES
        .get()
        .is_some_and(|pages| Arc::ptr_eq(frame, &pages.clock) || Arc::ptr_eq(frame, &pages.image))
}

/// Maps the clock page and the vDSO into `space`, a new space no thread
/// runs in: the vDSO's address, for AT_SYSINFO_EHDR, or `None` if there
/// is no vDSO.
///
/// # Errors
///
/// no_memory if the space has no room or no memory for them.
pub fn map(space: &SpaceObject) -> Result<Option<u64>> {
    let Some(pages) = PAGES.get() else { return Ok(None) };
    space.map_vdso(&pages.clock, &pages.image, None).map(Some)
}

/// The most bytes of a build ID that [`map_at`] takes.
pub const BUILD_ID_MAX: usize = 64;

/// Maps the clock page and the vDSO into `space`, a new space no thread
/// was made to run in, with the vDSO at `at`, as radix-address-space(2)'s
/// `map_vdso` does: where a checkpointed program had a vDSO of build
/// `build_id` with `entries` entries. Returns whether this vDSO is the
/// same build.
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
    space.map_vdso(&pages.clock, &pages.image, Some(at))?;
    if !same {
        space.set_vdso_moved(entries);
    }
    Ok(same)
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
