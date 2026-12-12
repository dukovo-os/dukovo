// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The records of an address space's memory (ADR 0955):
//! radix-address-space(2)'s `regions` writes a `RegionRecord` for each
//! mapping, then the path of the file it maps and its name, padded with
//! zeros to 8 bytes; `save_pages` writes a `PageRun` for each run of the
//! pages it saves. The kernel writes them with this code and Hull reads
//! them back with it, so both agree on one form.
//!
//! [`Runs`] joins pages into runs: a page joins the run before it when it
//! is the next page, of the same kind, and for pages another space wrote
//! first, the next page of that space too. So a save of a heap of written
//! pages is one run, and a restore reads them back in one go.
//!
//! [`NotedFrames`] keeps, while a domain's spaces are saved, the frames a
//! save wrote that other spaces map too, so that their saves name the
//! page the first one wrote.

use alloc::collections::TryReserveError;
use alloc::vec::Vec;
use core::alloc::Allocator;

use radix_abi::checkpoint::{PageRun, PageRunKind, RegionRecord};

use crate::RecordError;

/// The size of a page.
pub const PAGE: u64 = 4096;

/// The size of a region's record with a path of `path` bytes and a name
/// of `name` bytes: the record, then both, padded to 8 bytes.
#[must_use]
pub const fn region_size(path: usize, name: usize) -> usize {
    (RegionRecord::SIZE + path + name).next_multiple_of(8)
}

/// Writes `record` at the start of `out`, with `path` and `name` after it
/// and the lengths of both in it: how many bytes that took, or `None` if
/// they do not fit (then nothing is written).
pub fn write_region(
    out: &mut [u8],
    record: &RegionRecord,
    path: &[u8],
    name: &[u8],
) -> Option<usize> {
    let size = region_size(path.len(), name.len());
    let path_length = u32::try_from(path.len()).ok()?;
    let name_length = u32::try_from(name.len()).ok()?;
    let out = out.get_mut(..size)?;
    put_u64(out, RegionRecord::OFFSET_START, record.start);
    put_u64(out, RegionRecord::OFFSET_END, record.end);
    put_u64(out, RegionRecord::OFFSET_RIGHTS, record.rights);
    put_u64(out, RegionRecord::OFFSET_OFFSET, record.offset);
    put_u64(out, RegionRecord::OFFSET_TOKEN, record.token);
    put_u32(out, RegionRecord::OFFSET_KIND, record.kind);
    put_u32(out, RegionRecord::OFFSET_FLAGS, record.flags);
    put_u32(out, RegionRecord::OFFSET_PATH_LENGTH, path_length);
    put_u32(out, RegionRecord::OFFSET_NAME_LENGTH, name_length);
    let (path_at, name_at) = (RegionRecord::SIZE, RegionRecord::SIZE + path.len());
    out[path_at..name_at].copy_from_slice(path);
    out[name_at..name_at + name.len()].copy_from_slice(name);
    out[name_at + name.len()..].fill(0);
    Some(size)
}

/// A region's record as [`read_region`] finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region<'a> {
    /// The record.
    pub record: RegionRecord,
    /// The path of the file it maps, empty for none.
    pub path: &'a [u8],
    /// Its name, empty for none.
    pub name: &'a [u8],
}

/// Reads the region's record at the start of `bytes`: the region, and the
/// size of its record, where the next one starts.
///
/// # Errors
///
/// [`RecordError::Truncated`] if the record, its path or its name runs
/// past `bytes`, and [`RecordError::Padding`] if its padding is not
/// zeros.
pub fn read_region(bytes: &[u8]) -> Result<(Region<'_>, usize), RecordError> {
    if bytes.len() < RegionRecord::SIZE {
        return Err(RecordError::Truncated);
    }
    let record = RegionRecord {
        start: u64_at(bytes, RegionRecord::OFFSET_START),
        end: u64_at(bytes, RegionRecord::OFFSET_END),
        rights: u64_at(bytes, RegionRecord::OFFSET_RIGHTS),
        offset: u64_at(bytes, RegionRecord::OFFSET_OFFSET),
        token: u64_at(bytes, RegionRecord::OFFSET_TOKEN),
        kind: u32_at(bytes, RegionRecord::OFFSET_KIND),
        flags: u32_at(bytes, RegionRecord::OFFSET_FLAGS),
        path_length: u32_at(bytes, RegionRecord::OFFSET_PATH_LENGTH),
        name_length: u32_at(bytes, RegionRecord::OFFSET_NAME_LENGTH),
    };
    let path_end = RegionRecord::SIZE
        .checked_add(record.path_length as usize)
        .ok_or(RecordError::Truncated)?;
    let name_end =
        path_end.checked_add(record.name_length as usize).ok_or(RecordError::Truncated)?;
    let size = name_end.checked_next_multiple_of(8).ok_or(RecordError::Truncated)?;
    let bytes = bytes.get(..size).ok_or(RecordError::Truncated)?;
    if bytes[name_end..].iter().any(|&byte| byte != 0) {
        return Err(RecordError::Padding);
    }
    let region = Region {
        record,
        path: &bytes[RegionRecord::SIZE..path_end],
        name: &bytes[path_end..name_end],
    };
    Ok((region, size))
}

/// Writes `run` at the start of `out`: `false` if it does not fit.
pub fn write_run(out: &mut [u8], run: &PageRun) -> bool {
    let Some(out) = out.get_mut(..PageRun::SIZE) else { return false };
    put_u64(out, PageRun::OFFSET_ADDRESS, run.address);
    put_u64(out, PageRun::OFFSET_PAGES, run.pages);
    put_u64(out, PageRun::OFFSET_FROM_PROCESS, run.from_process);
    put_u64(out, PageRun::OFFSET_FROM_ADDRESS, run.from_address);
    put_u32(out, PageRun::OFFSET_KIND, run.kind);
    put_u32(out, PageRun::OFFSET_RESERVED, 0);
    true
}

/// Reads the run at the start of `bytes`.
///
/// # Errors
///
/// [`RecordError::Truncated`] for fewer bytes than a run,
/// [`RecordError::Kind`] for a kind no run has, and
/// [`RecordError::Padding`] if its reserved word is not zero.
pub fn read_run(bytes: &[u8]) -> Result<PageRun, RecordError> {
    if bytes.len() < PageRun::SIZE {
        return Err(RecordError::Truncated);
    }
    let run = PageRun {
        address: u64_at(bytes, PageRun::OFFSET_ADDRESS),
        pages: u64_at(bytes, PageRun::OFFSET_PAGES),
        from_process: u64_at(bytes, PageRun::OFFSET_FROM_PROCESS),
        from_address: u64_at(bytes, PageRun::OFFSET_FROM_ADDRESS),
        kind: u32_at(bytes, PageRun::OFFSET_KIND),
        reserved: u32_at(bytes, PageRun::OFFSET_RESERVED),
    };
    if PageRunKind::from_raw(run.kind).is_none() {
        return Err(RecordError::Kind);
    }
    if run.reserved != 0 {
        return Err(RecordError::Padding);
    }
    Ok(run)
}

/// What a save makes of one page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// It is written to the file.
    Written,
    /// It is the page another space of the domain saved first: the one at
    /// `address` of the process numbered `process`.
    Shared {
        /// The process's machine number.
        process: u64,
        /// The page's address there.
        address: u64,
    },
    /// It was not written since the last save that noted written pages:
    /// the earlier image holds it.
    Unchanged,
}

/// Joins the pages a save goes through, in order of address, into runs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Runs {
    open: Option<PageRun>,
}

impl Runs {
    /// No pages yet.
    #[must_use]
    pub const fn new() -> Self {
        Runs { open: None }
    }

    /// Whether a run is open: one more page that does not join it closes
    /// it, and makes one run more.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the page at `address`, which `page` says what becomes of,
    /// joins the run open now: otherwise [`Runs::add`] closes that run.
    #[must_use]
    pub fn joins(&self, address: u64, page: Page) -> bool {
        let Some(open) = &self.open else { return false };
        let size = open.pages * PAGE;
        if open.address.checked_add(size) != Some(address) || open.kind != kind_of(page).raw() {
            return false;
        }
        match page {
            Page::Shared { process, address: from } => {
                open.from_process == process && open.from_address.checked_add(size) == Some(from)
            }
            Page::Written | Page::Unchanged => true,
        }
    }

    /// Adds the page at `address`, after every page added before, which
    /// `page` says what becomes of: the run it closes, if it does not join
    /// the open one.
    pub fn add(&mut self, address: u64, page: Page) -> Option<PageRun> {
        if self.joins(address, page) {
            if let Some(open) = &mut self.open {
                open.pages += 1;
            }
            return None;
        }
        let (from_process, from_address) = match page {
            Page::Shared { process, address } => (process, address),
            Page::Written | Page::Unchanged => (0, 0),
        };
        let run = PageRun {
            address,
            pages: 1,
            from_process,
            from_address,
            kind: kind_of(page).raw(),
            reserved: 0,
        };
        self.open.replace(run)
    }

    /// Closes the open run, if there is one.
    pub fn finish(&mut self) -> Option<PageRun> {
        self.open.take()
    }
}

/// The kind of the run a page of `page` is in.
const fn kind_of(page: Page) -> PageRunKind {
    match page {
        Page::Written => PageRunKind::Written,
        Page::Shared { .. } => PageRunKind::Shared,
        Page::Unchanged => PageRunKind::Unchanged,
    }
}

/// A frame a save wrote that other spaces map too: the process whose
/// space wrote it, and the page's address there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Noted {
    /// The frame's physical address.
    pub phys: u64,
    /// The machine number of the process whose space wrote it.
    pub process: u64,
    /// The page's address in that space.
    pub address: u64,
}

/// The `phys` of a free slot of [`NotedFrames`]: no frame is at an
/// address that is not a page's.
const FREE: u64 = u64::MAX;

/// The frames the saves of one domain's spaces wrote that other spaces
/// map too, by physical address: a table of open addressing, kept at most
/// three quarters full, so that a frame is noted and looked up in a probe
/// or two however many there are. A domain whose spaces share a gibibyte
/// notes 262,144 frames, a few at a time as its saves come to them, and a
/// list kept in order would move half of them for each.
pub struct NotedFrames<A: Allocator + Clone> {
    /// The slots, a power of two of them or none.
    slots: Vec<Noted, A>,
    /// How many slots hold a frame.
    len: usize,
}

impl<A: Allocator + Clone> NotedFrames<A> {
    /// No frames, kept in `alloc`'s memory once there are some.
    #[must_use]
    pub fn new_in(alloc: A) -> Self {
        NotedFrames { slots: Vec::new_in(alloc), len: 0 }
    }

    /// The process and address the frame at `phys` was noted with.
    #[must_use]
    pub fn get(&self, phys: u64) -> Option<(u64, u64)> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut at = self.home(phys);
        loop {
            let slot = &self.slots[at];
            if slot.phys == phys {
                return Some((slot.process, slot.address));
            }
            if slot.phys == FREE {
                return None;
            }
            at = (at + 1) & mask;
        }
    }

    /// Notes each of `frames` but those noted already, by this save or an
    /// earlier one: the first space to write a frame is the one the
    /// others name.
    ///
    /// # Errors
    ///
    /// Without the memory for them; then none is noted.
    pub fn note(&mut self, frames: &[Noted]) -> Result<(), TryReserveError> {
        self.make_room(frames.len())?;
        for &frame in frames {
            self.place(frame);
        }
        Ok(())
    }

    /// Makes the table large enough to take `more` frames more and stay
    /// three quarters full at most.
    fn make_room(&mut self, more: usize) -> Result<(), TryReserveError> {
        let need = self.len.saturating_add(more);
        if need.saturating_mul(4) <= self.slots.len().saturating_mul(3) {
            return Ok(());
        }
        // Past what a usize holds, the reservation below fails.
        let size = need
            .saturating_mul(4)
            .div_ceil(3)
            .max(16)
            .checked_next_power_of_two()
            .unwrap_or(usize::MAX);
        let mut slots = Vec::new_in(self.slots.allocator().clone());
        slots.try_reserve_exact(size)?;
        while slots.len() < size {
            // Within the capacity reserved above.
            let _ = slots.push_within_capacity(Noted { phys: FREE, process: 0, address: 0 });
        }
        let old = core::mem::replace(&mut self.slots, slots);
        self.len = 0;
        for &frame in old.iter().filter(|frame| frame.phys != FREE) {
            self.place(frame);
        }
        Ok(())
    }

    /// Puts `frame` in its slot, in room made, unless its frame is there.
    fn place(&mut self, frame: Noted) {
        let mask = self.slots.len() - 1;
        let mut at = self.home(frame.phys);
        loop {
            let slot = &mut self.slots[at];
            if slot.phys == frame.phys {
                return;
            }
            if slot.phys == FREE {
                *slot = frame;
                self.len += 1;
                return;
            }
            at = (at + 1) & mask;
        }
    }

    /// The slot a probe for the frame at `phys` starts at, in a table of
    /// 16 slots or more: Fibonacci hashing of its page number, whose top
    /// bits spread frames that lie side by side over the whole table.
    fn home(&self, phys: u64) -> usize {
        let bits = self.slots.len().trailing_zeros();
        let spread = (phys / PAGE).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        // The shift leaves `bits` bits, fewer than a usize holds.
        (spread >> (64 - bits)) as usize
    }
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut [u8], at: usize, value: u64) {
    out[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut word = [0u8; 8];
    word.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(word)
}

#[cfg(test)]
mod tests;
