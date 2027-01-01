// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel and the modules, read from the device and checked (steps 3 to
//! 5 of design 3.4).
//!
//! Everything lands in pages below 4 GiB, where the kernel's 32-bit entry
//! can reach. The kernel's range is claimed before anything but the kernel
//! file is allocated, so that no buffer the hand-off reads, or the kernel
//! needs afterward, lies where the kernel's segments are copied to. A file
//! that is missing or whose SHA-256 differs from the one in `.modules`
//! stops the start with its path and "missing" or "damaged".

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;

use efiapi::file::Volume;
use efiapi::memory::{Kept, MemoryType, PAGE_SIZE, Pages, Placement, allocate_pages};
use efiapi::{Firmware, Status};
use startup_image::elf::{self, Plan};
use startup_image::hash::{PIECE_SIZE, Sha256};
use startup_image::memory::{self, Piece};

use crate::map;
use crate::message::{Failure, firmware_call};
use crate::own::Own;

/// The last address the kernel's 32-bit entry reaches.
const BELOW_4_GIB: Placement = Placement::Below(0xFFFF_FFFF);

/// How many times the claim reads the map again after the firmware gave a
/// page of the range away between the read and the claim.
const CLAIM_TRIES: usize = 3;

/// A file read into pages.
pub struct Staged<'fw> {
    pages: Pages<'fw>,
    len: usize,
    /// Where the file was read from.
    path: String,
}

impl Staged<'_> {
    /// The file's bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.pages.bytes()[..self.len]
    }

    /// Where the file was read from.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The address of the file's first byte.
    pub fn address(&self) -> u64 {
        self.pages.address()
    }
}

/// A module in memory, as the kernel is told of it.
pub struct Module<'fw> {
    pages: Pages<'fw>,
    /// The address of the first byte.
    pub start: u32,
    /// The address after the last byte.
    pub end: u32,
    /// What the kernel finds the module by.
    pub word: String,
    /// Where the file was read from.
    pub path: String,
}

impl Module<'_> {
    /// The file's bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.pages.bytes()[..(self.end - self.start) as usize]
    }
}

/// What steps 3 to 5 took.
pub struct Loaded<'fw> {
    pub kernel: Staged<'fw>,
    pub plan: Plan,
    claims: Vec<Pages<'fw>>,
    pub modules: Vec<Module<'fw>>,
}

impl Loaded<'_> {
    /// Gives up the pages' ownership, for boot services to end with them
    /// still allocated.
    pub fn keep(self) -> Vec<Kept> {
        let modules = self.modules.into_iter().map(|module| module.pages);
        self.claims.into_iter().chain(modules).chain([self.kernel.pages]).map(Pages::keep).collect()
    }
}

/// Reads and checks the kernel and the modules, and claims the kernel's
/// range.
pub fn load<'fw>(firmware: &'fw Firmware, own: &Own) -> Result<Loaded<'fw>, Failure> {
    let volume = Volume::open(firmware, own.device)
        .map_err(firmware_call("cannot open the device the startup image was loaded from"))?;
    let kernel_path = own.path_of("kernel", &own.modules.kernel);
    let kernel = read_file(firmware, &volume, &kernel_path, Some(own.modules.kernel.sha256))?;
    let plan = elf::plan(kernel.bytes())
        .map_err(|error| Failure::refused(format!("{kernel_path} is damaged: {error}")))?;
    let mut claims = claim(firmware, &plan)?;
    let kernel = stage_outside(firmware, kernel, &plan, &mut claims)?;
    let modules = read_modules(firmware, &volume, own)?;
    Ok(Loaded { kernel, plan, claims, modules })
}

/// Takes every free page of the kernel's range, after checking that the
/// rest of it is memory the firmware lets go of once boot services end.
fn claim<'fw>(firmware: &'fw Firmware, plan: &Plan) -> Result<Vec<Pages<'fw>>, Failure> {
    let range = u64::from(plan.low)..u64::from(plan.high);
    for _ in 0..CLAIM_TRIES {
        let snapshot = map::snapshot(firmware)?;
        let pieces = memory::conventional_pieces(&snapshot.descriptors, range.clone())
            .map_err(|blocked| Failure::refused(blocked.to_string()))?;
        match take(firmware, &pieces) {
            Ok(claims) => return Ok(claims),
            // The firmware's own allocations for this call can take a page
            // the map listed as free; the map says so now.
            Err(Status::NOT_FOUND) => {}
            Err(status) => return Err(firmware_call("cannot claim the kernel's memory")(status)),
        }
    }
    Err(Failure::refused(format!(
        "the firmware keeps taking memory at {:#x} to {:#x} that Dukovo's kernel needs",
        range.start, range.end
    )))
}

/// Allocates each piece at its own address.
fn take<'fw>(firmware: &'fw Firmware, pieces: &[Piece]) -> Result<Vec<Pages<'fw>>, Status> {
    let mut claims = Vec::new();
    claims.try_reserve(pieces.len() + 1).map_err(|_| Status::OUT_OF_RESOURCES)?;
    for piece in pieces {
        let count = usize::try_from(piece.pages).map_err(|_| Status::OUT_OF_RESOURCES)?;
        claims.push(allocate_pages(
            firmware,
            count,
            MemoryType::LOADER_DATA,
            Placement::At(piece.start),
        )?);
    }
    Ok(claims)
}

/// The kernel file where the segment copy will not overwrite it. The file
/// was read before the range was known, so its pages may lie in it: they
/// are `EfiLoaderData`, which the claim allows. Such a file is copied to
/// pages that now lie outside, and the part of the old pages inside the
/// range is claimed again, so that no later buffer lands there.
fn stage_outside<'fw>(
    firmware: &'fw Firmware,
    kernel: Staged<'fw>,
    plan: &Plan,
    claims: &mut Vec<Pages<'fw>>,
) -> Result<Staged<'fw>, Failure> {
    let doing = firmware_call("cannot move the kernel out of its own range");
    let pages = u64::try_from(kernel.pages.count() * PAGE_SIZE).unwrap_or(u64::MAX);
    let held = kernel.pages.address()..kernel.pages.address().saturating_add(pages);
    let range = u64::from(plan.low)..u64::from(plan.high);
    let inside = held.start.max(range.start)..held.end.min(range.end);
    if inside.start >= inside.end {
        return Ok(kernel);
    }
    let mut fresh =
        allocate_pages(firmware, kernel.pages.count(), MemoryType::LOADER_DATA, BELOW_4_GIB)
            .map_err(&doing)?;
    fresh.bytes_mut().copy_from_slice(kernel.pages.bytes());
    let (len, path) = (kernel.len, kernel.path.clone());
    // Room for the claim first: the vector's growth must not take the
    // pages that are about to be free.
    claims.try_reserve(1).map_err(|_| doing(Status::OUT_OF_RESOURCES))?;
    drop(kernel);
    claims.push(reclaim(firmware, &inside).map_err(&doing)?);
    Ok(Staged { pages: fresh, len, path })
}

/// Takes the pages of `range`, which were just freed.
fn reclaim<'fw>(firmware: &'fw Firmware, range: &Range<u64>) -> Result<Pages<'fw>, Status> {
    let count = usize::try_from((range.end - range.start) / PAGE_SIZE as u64)
        .map_err(|_| Status::OUT_OF_RESOURCES)?;
    allocate_pages(firmware, count, MemoryType::LOADER_DATA, Placement::At(range.start))
}

/// Reads the image's modules in order, then the request's microcode.
fn read_modules<'fw>(
    firmware: &'fw Firmware,
    volume: &Volume<'fw>,
    own: &Own,
) -> Result<Vec<Module<'fw>>, Failure> {
    let mut modules = Vec::new();
    for module in &own.modules.modules {
        let path = own.path_of(&module.word, &module.file);
        let staged = read_file(firmware, volume, &path, Some(module.file.sha256))?;
        modules.push(into_module(staged, &module.word)?);
    }
    // The processor checks the vendor's signature on a microcode update, so
    // the image names no hash for it (design 3.2.4).
    if let Some(path) = &own.request.microcode {
        let staged = read_file(firmware, volume, path, None)?;
        modules.push(into_module(staged, "microcode")?);
    }
    Ok(modules)
}

/// The module the kernel is told of for a file in memory.
fn into_module<'fw>(staged: Staged<'fw>, word: &str) -> Result<Module<'fw>, Failure> {
    let span = u32::try_from(staged.address())
        .ok()
        .and_then(|start| Some((start, start.checked_add(u32::try_from(staged.len).ok()?)?)));
    let Some((start, end)) = span else {
        return Err(Failure::refused(format!("{} does not fit below 4 GiB", staged.path)));
    };
    Ok(Module { pages: staged.pages, start, end, word: word.into(), path: staged.path })
}

/// Reads the file at `path` into pages below 4 GiB, in pieces of 1 MiB with
/// the hash updated as they land, and compares it with `hash` if there is
/// one.
fn read_file<'fw>(
    firmware: &'fw Firmware,
    volume: &Volume<'fw>,
    path: &str,
    hash: Option<[u8; 32]>,
) -> Result<Staged<'fw>, Failure> {
    let unreadable = |status: Status| Failure {
        status,
        message: format!("{path} is damaged: it cannot be read ({status})"),
    };
    let mut file = volume.open_file(path).map_err(|status| match status {
        Status::NOT_FOUND => Failure { status, message: format!("{path} is missing") },
        other => unreadable(other),
    })?;
    let len = usize::try_from(file.size().map_err(unreadable)?)
        .map_err(|_| Failure::refused(format!("{path} is too large for this computer's memory")))?;
    let mut pages = allocate_pages(
        firmware,
        len.div_ceil(PAGE_SIZE).max(1),
        MemoryType::LOADER_DATA,
        BELOW_4_GIB,
    )
    .map_err(firmware_call("cannot take memory for the startup files"))?;
    let mut sha256 = Sha256::default();
    let mut filled = 0;
    while filled < len {
        let end = len.min(filled + PIECE_SIZE);
        let count = file.read(&mut pages.bytes_mut()[filled..end]).map_err(unreadable)?;
        if count == 0 {
            return Err(Failure::refused(format!("{path} is damaged: it is shorter than it was")));
        }
        sha256.update(&pages.bytes()[filled..filled + count]);
        filled += count;
    }
    if hash.is_some_and(|hash| hash != sha256.finish()) {
        return Err(Failure::refused(format!(
            "{path} is damaged: it is not the file the startup image names"
        )));
    }
    Ok(Staged { pages, len, path: path.into() })
}
