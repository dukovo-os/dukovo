// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Radix block layer (Phase 7): block devices and what sits on them.
//!
//! - [`BlockDevice`] is a disk, or a part of one, addressed in 512-byte
//!   sectors, as Linux addresses them, whatever the size of its logical
//!   blocks ([`Info::logical_block`]): 512 bytes, or 4 KiB on a disk with
//!   4 KiB sectors (4Kn), whose requests start and end on whole blocks of
//!   eight sectors. A request reads or writes sectors from one place into
//!   [`Segment`]s of pages, which the device reaches by DMA: nothing is
//!   copied on the way (spec 6.3). Requests block the calling thread until
//!   the device is done; the driver below keeps its own queue (a virtqueue
//!   for virtio-blk, a command list for AHCI), so many threads have
//!   requests in flight at once. Besides reads, writes and flushes, a
//!   device writes through its cache ([`BlockDevice::write_through`]),
//!   forgets sectors ([`BlockDevice::discard`]) as well as it can,
//!   says what it knows of its health ([`BlockDevice::health`]), and
//!   counts what it has done ([`BlockDevice::stats`]).
//! - [`partition`] reads MBR and GPT partition tables, and [`Slice`] is a
//!   partition as a block device of its own.
//! - [`cache::BlockCache`] keeps a device's blocks in pages, for the
//!   metadata of the filesystems on it, written back when they sync.
//! - [`pagemap::PageMap`] is the radix tree that indexes page caches.
//! - [`Wanted`] is what of the caches is wanted back when memory is short.
//! - [`mem`] is where the storage compartments get memory.
//! - [`swap`] reads the header of Linux's swap areas.
//!
//! The crate is a compartment: it has no `unsafe` code, and builds for
//! the host (feature `host`), where its tests run against [`ram::RamDisk`].

#![cfg_attr(not(any(test, kani, feature = "host")), no_std)]
#![forbid(unsafe_code)]
#![cfg_attr(not(kani), feature(allocator_ext))]
// Kani's own, older nightly has the allocator API unstable still.
#![cfg_attr(kani, feature(allocator_api))]
#![feature(vec_push_within_capacity)]

extern crate alloc;

pub mod cache;
pub mod crc32;
pub mod mem;
pub mod pagemap;
pub mod partition;
pub mod ram;
pub mod share;
pub mod swap;
mod wanted;

#[cfg(test)]
mod tests;

use core::fmt;
use core::ops::Range;

pub use radix_hw::{PAGE_SIZE, Page};

pub use self::wanted::{Reach, Wanted};

use crate::mem::KArc;

/// The size of a sector, the unit of block addresses.
pub const SECTOR: u64 = 512;

/// Sectors in a page.
pub const SECTORS_PER_PAGE: u64 = PAGE_SIZE as u64 / SECTOR;

/// The largest logical block a device may have, in bytes: a page.
pub const MAX_LOGICAL_BLOCK: u32 = PAGE_SIZE as u32;

/// The most frames one [`BlockDevice::read_frames`] or
/// [`BlockDevice::write_frames`] takes: a mebibyte of whole pages.
pub const MAX_FRAMES: usize = 256;

/// What can go wrong with a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The device failed to read or write.
    Io,
    /// The device refuses writes.
    ReadOnly,
    /// The request reaches past the end of the device, or is not whole
    /// logical blocks.
    OutOfRange,
    /// Out of memory for the request.
    NoMemory,
    /// The device does not do this kind of request.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Io => "input/output error",
            Error::ReadOnly => "the device is read-only",
            Error::OutOfRange => "the request is outside the device",
            Error::NoMemory => "out of memory",
            Error::Unsupported => "the device does not do that",
        })
    }
}

impl From<mem::NoMemory> for Error {
    fn from(_: mem::NoMemory) -> Error {
        Error::NoMemory
    }
}

/// What a block device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// Its size in sectors, a whole number of logical blocks.
    pub sectors: u64,
    /// The size of its logical blocks in bytes: the least it reads or
    /// writes, a power of two from 512 to [`MAX_LOGICAL_BLOCK`] (4096 on
    /// a 4Kn disk). A request's first sector, and every segment's offset
    /// and length, are whole blocks.
    pub logical_block: u32,
    /// The smallest unit it writes without reading first, in bytes.
    pub block_size: u32,
    /// Whether it refuses writes.
    pub read_only: bool,
    /// The most segments one request takes.
    pub max_segments: usize,
    /// The most sectors it discards in one command, or 0 if it does not
    /// discard; [`BlockDevice::discard`] takes any number and splits them.
    pub discard_sectors: u64,
    /// Whether it spins, so that seeks cost: a hard disk.
    pub rotational: bool,
}

impl Info {
    /// The sectors in one of its logical blocks.
    pub fn unit(&self) -> u64 {
        (u64::from(self.logical_block) / SECTOR).max(1)
    }
}

/// Part of a page the device reads from: `len` bytes from `offset`, both
/// whole logical blocks ([`Info::logical_block`]).
pub struct Segment<'a> {
    /// The page.
    pub page: &'a Page,
    /// Where in the page.
    pub offset: usize,
    /// How many bytes.
    pub len: usize,
}

/// Part of a page the device writes into.
pub struct SegmentMut<'a> {
    /// The page.
    pub page: &'a mut Page,
    /// Where in the page.
    pub offset: usize,
    /// How many bytes.
    pub len: usize,
}

/// One write of several the device has at once ([`BlockDevice::write_all`]).
#[derive(Clone, Copy)]
pub struct Write<'a> {
    /// Its first sector.
    pub sector: u64,
    /// What it writes, in order.
    pub segments: &'a [Segment<'a>],
    /// Durable once done, as [`BlockDevice::write_through`] has it.
    pub through: bool,
}

/// How far the encryption of a filesystem in place has come
/// ([`BlockDevice::convert`]), in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Converted {
    /// What is left to move: 0 once all of it is encrypted.
    pub left: u64,
    /// All that there was to move.
    pub all: u64,
}

/// A disk, or part of one.
pub trait BlockDevice: Send + Sync {
    /// What it is.
    fn info(&self) -> Info;

    /// Reads the sectors from `sector` into `segments`, in order: as many
    /// as their lengths add up to. Returns once the device is done.
    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error>;

    /// Writes `segments`, in order, to the sectors from `sector`. Returns
    /// once the device has the data (in its cache, until [`flush`]).
    ///
    /// [`flush`]: BlockDevice::flush
    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error>;

    /// Makes every write that returned durable.
    fn flush(&self) -> Result<(), Error>;

    /// Writes `segments` as [`write`] does, and returns once they are
    /// durable: a write with forced unit access, on a disk that has it.
    /// It makes no other write durable. The default writes, then flushes.
    ///
    /// [`write`]: BlockDevice::write
    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.write(sector, segments)?;
        self.flush()
    }

    /// Carries out every one of `writes`, as [`write`] and
    /// [`write_through`] do, and returns once each is done, with the first
    /// error if any failed. A disk driver has them in flight at once, the
    /// device told of them together, so that they cost one wait rather
    /// than one each; the default writes them one after another.
    ///
    /// [`write`]: BlockDevice::write
    /// [`write_through`]: BlockDevice::write_through
    fn write_all(&self, writes: &[Write<'_>]) -> Result<(), Error> {
        let mut result = Ok(());
        for write in writes {
            let done = if write.through {
                self.write_through(write.sector, write.segments)
            } else {
                self.write(write.sector, write.segments)
            };
            if result.is_ok() {
                result = done;
            }
        }
        result
    }

    /// Reads the sectors from `sector` straight into `frames` (physical
    /// address, length), in order, as [`read`] does into pages: memory
    /// that its owner, a program, lends for the request, at most
    /// [`MAX_FRAMES`] parts of pages, each whole logical blocks long and
    /// starting at one. They stay in place, and their owner's, until
    /// it returns, so it returns only once the device is done with every
    /// one of them, even when the request fails. Fails with
    /// [`Error::Unsupported`] on a device that cannot, which the default
    /// does; the caller then reads through pages of its own.
    ///
    /// [`read`]: BlockDevice::read
    fn read_frames(&self, _sector: u64, _frames: &[(u64, u32)]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    /// Writes `frames` to the sectors from `sector`, as [`write`] does,
    /// from memory lent as [`BlockDevice::read_frames`] has it.
    ///
    /// [`write`]: BlockDevice::write
    fn write_frames(&self, _sector: u64, _frames: &[(u64, u32)]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    /// Writes `frames` as [`BlockDevice::write_frames`] does, from memory
    /// that is filled only as it goes out: `fill` is told which of them to
    /// fill next, a part as `cut` has them at a time, in order, each once.
    /// A disk driver sends a part while `fill` fills the next, so that the
    /// disk does not wait for all of them; it has requests in flight
    /// meanwhile, so `fill` must wait for no disk and no memory. Once a part
    /// fails, no more are filled. The default fills and writes one part
    /// after another.
    fn write_filled(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
        cut: Cut,
        fill: &mut dyn FnMut(Range<usize>),
    ) -> Result<(), Error> {
        let mut at = sector;
        let parts = frames.chunks(cut.at_once).scan(0, |start, part| {
            *start += part.len();
            Some((*start - part.len()..*start, part))
        });
        for (range, part) in parts {
            fill(range);
            self.write_frames(at, part)?;
            at += part.iter().map(|&(_, len)| u64::from(len)).sum::<u64>() / SECTOR;
        }
        Ok(())
    }

    /// Tells the device that the `count` sectors from `sector` hold
    /// nothing worth keeping (ATA's TRIM, NVMe's deallocate): it may free
    /// them, and what they read afterwards is the device's choice. Fails
    /// with [`Error::Unsupported`] on a device that does not discard
    /// ([`Info::discard_sectors`] is 0), which the default does.
    fn discard(&self, _sector: u64, _count: u64) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    /// Has a disk with platters stop them, for a machine that goes to
    /// sleep: they turn again for the next request that needs them. Fails
    /// with [`Error::Unsupported`] on a device that has none, or whose
    /// driver cannot, which the default does.
    fn stand_by(&self) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    /// Reads what the disk says of its health into `page`: in its first
    /// 512 bytes the record a SATA disk keeps (SMART READ DATA) or an
    /// NVMe controller's SMART / Health Information log, and for a SATA
    /// disk its SMART thresholds in the next 512. A partition answers for
    /// its disk. Fails with [`Error::Unsupported`] on a device that keeps
    /// no such record, which the default does.
    fn health(&self, _page: &mut Page) -> Result<Health, Error> {
        Err(Error::Unsupported)
    }

    /// Asks the disk of its own self-test, after starting or aborting one
    /// as `test` says (radix-block(2)'s SELF_TEST), and reads its log of
    /// them into the first 512 bytes of `page`: a SATA disk's SMART
    /// self-test log, or the head of an NVMe controller's Device
    /// Self-test log or of a SCSI disk's log page 0x10. A partition answers for its disk. Fails with
    /// [`Error::Unsupported`] on a device that runs no self-test, which
    /// the default does.
    fn self_test(&self, _test: SelfTest, _page: &mut Page) -> Result<SelfTestState, Error> {
        Err(Error::Unsupported)
    }

    /// Moves on the encryption of a filesystem in place by at most `most`
    /// bytes, or by none with 0 (ADR 0982). Fails with
    /// [`Error::Unsupported`] on a device that is not being encrypted, which
    /// the default does.
    fn convert(&self, _most: u64) -> Result<Converted, Error> {
        Err(Error::Unsupported)
    }

    /// What it has done since it was found, as Linux counts it in
    /// `/sys/block/<disk>/stat`; `None` for a device that does not count,
    /// which the default is.
    fn stats(&self) -> Option<Stats> {
        None
    }

    /// Where the last session of a disc of several sessions starts, in
    /// sectors: a CD or DVD written more than once, whose last session's
    /// volume describes the files of all of them (ADR 0431). 0, which the
    /// default is, for every other device.
    fn last_session(&self) -> u64 {
        0
    }

    /// Ends the device: a partition that left its disk's table when the
    /// table was read again (ADR 0301). Its requests fail with
    /// [`Error::Io`] from then on, as a disk's do once it is unplugged, so
    /// that what still has it open cannot write where another partition
    /// may be now. The default, a disk's, does nothing.
    fn retire(&self) {}

    /// Grows the device to `sectors`, in place: a partition whose table
    /// entry, read again, keeps its number and start and reaches further
    /// (ADR 0327), as Linux's BLKPG_RESIZE_PARTITION grows one in use.
    /// What has it open sees the new size at once. Returns whether it
    /// grew; the default, a disk's, never does.
    fn grow(&self, _sectors: u64) -> bool {
        false
    }
}

/// What a disk has done ([`BlockDevice::stats`]): for each kind of
/// request, how many ended, the 512-byte sectors they moved and the
/// nanoseconds they took, added up; and how many are in flight and for
/// how long one was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// The requests that ended, by kind: reads, writes, discards and
    /// flushes, in that order ([`Stats::READ`] and the rest).
    pub requests: [u64; 4],
    /// The 512-byte sectors they moved, by kind.
    pub sectors: [u64; 4],
    /// The nanoseconds they took, added up, by kind.
    pub ns: [u64; 4],
    /// The requests in flight now.
    pub in_flight: u64,
    /// The nanoseconds during which at least one request was in flight.
    pub busy_ns: u64,
}

impl Stats {
    /// Where reads are counted.
    pub const READ: usize = 0;
    /// Where writes are counted.
    pub const WRITE: usize = 1;
    /// Where discards are counted.
    pub const DISCARD: usize = 2;
    /// Where flushes are counted.
    pub const FLUSH: usize = 3;
}

/// Which record of its health a disk gave ([`BlockDevice::health`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// A SATA disk's SMART data and thresholds.
    Ata,
    /// Nothing: the SATA disk has SMART, and it is off.
    AtaOff,
    /// Nothing: the SATA disk is in standby, or did not say whether it
    /// is, so it was not read, so that asking does not wake it.
    Asleep,
    /// An NVMe controller's SMART / Health Information log.
    Nvme,
    /// A SCSI disk's log pages and grown defect count, packed as
    /// `radix_scsi::health` does.
    Scsi,
}

/// What [`BlockDevice::self_test`] asks of a disk before it says how its
/// self-test goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfTest {
    /// Nothing more.
    Status,
    /// Start the short self-test, a minute or two.
    Short,
    /// Start the extended self-test, which reads every sector: hours on
    /// a large disk.
    Extended,
    /// Abort the self-test that runs.
    Abort,
}

/// How a disk's self-test goes ([`BlockDevice::self_test`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelfTestState {
    /// Which log the page holds: [`Health::Ata`]'s, [`Health::Nvme`]'s or
    /// [`Health::Scsi`]'s.
    pub kind: Health,
    /// Whether a self-test runs now.
    pub running: bool,
    /// How much of the one that runs is left, in percent; 0 when none
    /// runs.
    pub percent_left: u8,
    /// How long the disk says each test takes, in minutes: the short and
    /// the extended; 0 where it does not say.
    pub minutes: (u16, u16),
}

/// How a write that is filled as it goes out is cut into parts
/// ([`BlockDevice::write_filled`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    /// How many frames are filled and sent together: a power of two, and a
    /// smaller one on a device whose requests take fewer, so that no part
    /// crosses a multiple of it. What is left at the end may be fewer.
    pub at_once: usize,
    /// The most parts on their way at a time, at least one: once this many
    /// are, the device is done with the oldest before the next is filled.
    pub turns: usize,
}

impl Cut {
    /// After how many frames a write may name their memory again: the
    /// device is done with what it held by the time it is filled anew.
    pub const fn frames(self) -> usize {
        self.at_once * self.turns
    }
}

/// A block device, shared.
pub type DeviceRef = KArc<dyn BlockDevice>;

/// Checks a request: whole logical blocks of `unit` sectors ([`Info::unit`])
/// within a device of `sectors` sectors, segments inside their pages, and
/// no more than `max` of them. Returns the request's length in sectors.
pub fn check(
    sectors: u64,
    unit: u64,
    max: usize,
    sector: u64,
    lengths: impl Iterator<Item = (usize, usize)>,
) -> Result<u64, Error> {
    let block = unit * SECTOR;
    let mut bytes = 0u64;
    let mut count = 0;
    for (offset, len) in lengths {
        count += 1;
        let inside = offset.checked_add(len).is_some_and(|end| end <= PAGE_SIZE);
        if len == 0
            || !inside
            || !(offset as u64).is_multiple_of(block)
            || !(len as u64).is_multiple_of(block)
        {
            return Err(Error::OutOfRange);
        }
        bytes += len as u64;
    }
    if count == 0 || count > max || !sector.is_multiple_of(unit) {
        return Err(Error::OutOfRange);
    }
    let length = bytes / SECTOR;
    match sector.checked_add(length) {
        Some(end) if end <= sectors => Ok(length),
        _ => Err(Error::OutOfRange),
    }
}

/// Checks a request to or from lent memory ([`BlockDevice::read_frames`]),
/// as [`check`] does pages: each frame (physical address, length) whole
/// logical blocks inside its page, and no more than [`MAX_FRAMES`] of
/// them. Returns the request's length in sectors.
pub fn check_frames(
    sectors: u64,
    unit: u64,
    sector: u64,
    frames: &[(u64, u32)],
) -> Result<u64, Error> {
    let lengths =
        frames.iter().map(|&(phys, len)| ((phys % PAGE_SIZE as u64) as usize, len as usize));
    check(sectors, unit, MAX_FRAMES, sector, lengths)
}

/// Checks a discard of `count` sectors from `sector` on a device of
/// `sectors` sectors in logical blocks of `unit`: at least one block, all
/// on the device, and whole blocks.
pub fn check_discard(sectors: u64, unit: u64, sector: u64, count: u64) -> Result<(), Error> {
    match sector.checked_add(count) {
        Some(end)
            if count > 0
                && end <= sectors
                && sector.is_multiple_of(unit)
                && count.is_multiple_of(unit) =>
        {
            Ok(())
        }
        _ => Err(Error::OutOfRange),
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// A request [`check`] accepts lies wholly on the device, in whole
    /// logical blocks, each segment inside its page, and its length is
    /// what the segments add up to.
    #[kani::proof]
    #[kani::unwind(4)]
    fn accepted_requests_fit() {
        let sectors: u64 = kani::any();
        let sector: u64 = kani::any();
        let unit: u64 = kani::any_where(|&unit: &u64| unit == 1 || unit == 8);
        let segments: [(usize, usize); 2] = kani::any();
        let count: usize = kani::any_where(|&c: &usize| c <= 2);
        if let Ok(len) = check(sectors, unit, 2, sector, segments[..count].iter().copied()) {
            assert!(sector.checked_add(len).is_some_and(|end| end <= sectors));
            assert!(sector % unit == 0 && len % unit == 0);
            let block = (unit * SECTOR) as usize;
            let mut bytes = 0u64;
            for &(offset, segment) in &segments[..count] {
                assert!(segment > 0 && offset + segment <= PAGE_SIZE);
                assert!(offset % block == 0 && segment % block == 0);
                bytes += segment as u64;
            }
            assert_eq!(bytes / SECTOR, len);
        }
    }

    /// A discard [`check_discard`] accepts covers whole logical blocks,
    /// all of them on the device.
    #[kani::proof]
    fn accepted_discards_fit() {
        let (sectors, sector, count): (u64, u64, u64) = kani::any();
        let unit: u64 = kani::any_where(|&unit: &u64| unit == 1 || unit == 8);
        if check_discard(sectors, unit, sector, count).is_ok() {
            assert!(count > 0 && sector < sectors && sectors - sector >= count);
            assert!(sector % unit == 0 && count % unit == 0);
        }
    }

    /// A partition [`partition::fit`] keeps is on the disk, after its
    /// first sector, not empty, and no bigger than the table says.
    #[kani::proof]
    fn partitions_fit() {
        let (first, sectors, disk): (u64, u64, u64) = kani::any();
        if let Some((kept, truncated)) = partition::fit(first, sectors, disk) {
            assert!(partition::within(first, kept, disk));
            assert!(kept <= sectors && truncated == (kept < sectors));
        }
    }
}

/// Part of a device as a device of its own: a partition.
pub struct Slice {
    device: DeviceRef,
    first: u64,
    /// Its length, which only grows ([`BlockDevice::grow`]).
    sectors: core::sync::atomic::AtomicU64,
    /// The sectors of the device's logical blocks.
    unit: u64,
    /// Whether it left its disk's table ([`BlockDevice::retire`]).
    retired: core::sync::atomic::AtomicBool,
}

impl Slice {
    /// The `sectors` sectors from `first` of `device`. `None` if they
    /// are not all on it, or not whole logical blocks of it.
    pub fn new(device: DeviceRef, first: u64, sectors: u64) -> Option<Slice> {
        let end = first.checked_add(sectors)?;
        let info = device.info();
        let unit = info.unit();
        let whole = first.is_multiple_of(unit) && sectors.is_multiple_of(unit);
        (sectors > 0 && end <= info.sectors && whole).then_some(Slice {
            device,
            first,
            sectors: core::sync::atomic::AtomicU64::new(sectors),
            unit,
            retired: core::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Its length now.
    fn sectors(&self) -> u64 {
        self.sectors.load(core::sync::atomic::Ordering::Acquire)
    }

    /// [`Error::Io`] once it is retired.
    fn live(&self) -> Result<(), Error> {
        if self.retired.load(core::sync::atomic::Ordering::Acquire) {
            Err(Error::Io)
        } else {
            Ok(())
        }
    }
}

impl BlockDevice for Slice {
    fn info(&self) -> Info {
        Info { sectors: self.sectors(), ..self.device.info() }
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        self.live()?;
        let lengths = segments.iter().map(|s| (s.offset, s.len));
        check(self.sectors(), self.unit, usize::MAX, sector, lengths)?;
        self.device.read(self.first + sector, segments)
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.live()?;
        let lengths = segments.iter().map(|s| (s.offset, s.len));
        check(self.sectors(), self.unit, usize::MAX, sector, lengths)?;
        self.device.write(self.first + sector, segments)
    }

    fn flush(&self) -> Result<(), Error> {
        self.live()?;
        self.device.flush()
    }

    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.live()?;
        let lengths = segments.iter().map(|s| (s.offset, s.len));
        check(self.sectors(), self.unit, usize::MAX, sector, lengths)?;
        self.device.write_through(self.first + sector, segments)
    }

    fn write_all(&self, writes: &[Write<'_>]) -> Result<(), Error> {
        self.live()?;
        let mut moved = mem::vec();
        moved.try_reserve(writes.len()).map_err(|_| Error::NoMemory)?;
        for write in writes {
            let lengths = write.segments.iter().map(|s| (s.offset, s.len));
            check(self.sectors(), self.unit, usize::MAX, write.sector, lengths)?;
            // Room was made above.
            let _ =
                moved.push_within_capacity(Write { sector: self.first + write.sector, ..*write });
        }
        self.device.write_all(&moved)
    }

    fn read_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        self.live()?;
        check_frames(self.sectors(), self.unit, sector, frames)?;
        self.device.read_frames(self.first + sector, frames)
    }

    fn write_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        self.live()?;
        check_frames(self.sectors(), self.unit, sector, frames)?;
        self.device.write_frames(self.first + sector, frames)
    }

    fn write_filled(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
        cut: Cut,
        fill: &mut dyn FnMut(Range<usize>),
    ) -> Result<(), Error> {
        self.live()?;
        check_frames(self.sectors(), self.unit, sector, frames)?;
        self.device.write_filled(self.first + sector, frames, cut, fill)
    }

    fn discard(&self, sector: u64, count: u64) -> Result<(), Error> {
        self.live()?;
        check_discard(self.sectors(), self.unit, sector, count)?;
        self.device.discard(self.first + sector, count)
    }

    fn health(&self, page: &mut Page) -> Result<Health, Error> {
        self.live()?;
        self.device.health(page)
    }

    fn self_test(&self, test: SelfTest, page: &mut Page) -> Result<SelfTestState, Error> {
        self.live()?;
        self.device.self_test(test, page)
    }

    fn retire(&self) {
        self.retired.store(true, core::sync::atomic::Ordering::Release);
    }

    fn grow(&self, sectors: u64) -> bool {
        let info = self.device.info();
        let fits = self.first.checked_add(sectors).is_some_and(|end| end <= info.sectors);
        if !fits || !sectors.is_multiple_of(self.unit) || self.live().is_err() {
            return false;
        }
        // Only ever longer: a racing grow to less leaves the longer.
        let before = self.sectors.fetch_max(sectors, core::sync::atomic::Ordering::AcqRel);
        sectors > before
    }
}

/// A drive with no medium in it (ADR 0430): a card reader's empty slot,
/// or a stick ejected. It has no sectors, as an empty drive has none on
/// Linux, so every read and write fails with [`Error::Io`], as Linux's
/// fail with ENOMEDIUM; a flush has nothing to write and does nothing.
/// The drive's driver puts the device of a medium in its place, under the
/// same name, when one goes in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Empty;

impl Empty {
    /// What an empty drive is: no sectors, of 512 bytes.
    pub const INFO: Info = Info {
        sectors: 0,
        logical_block: SECTOR as u32,
        block_size: SECTOR as u32,
        read_only: false,
        max_segments: 1,
        discard_sectors: 0,
        rotational: true,
    };
}

impl BlockDevice for Empty {
    fn info(&self) -> Info {
        Empty::INFO
    }

    fn read(&self, _sector: u64, _segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        Err(Error::Io)
    }

    fn write(&self, _sector: u64, _segments: &[Segment<'_>]) -> Result<(), Error> {
        Err(Error::Io)
    }

    fn flush(&self) -> Result<(), Error> {
        Ok(())
    }

    fn read_frames(&self, _sector: u64, _frames: &[(u64, u32)]) -> Result<(), Error> {
        Err(Error::Io)
    }

    fn write_frames(&self, _sector: u64, _frames: &[(u64, u32)]) -> Result<(), Error> {
        Err(Error::Io)
    }

    fn discard(&self, _sector: u64, _count: u64) -> Result<(), Error> {
        Err(Error::Io)
    }
}

/// Reads sector `sector` of `device` into `out`, through a page: for
/// partition tables and superblocks. On a device with larger logical
/// blocks, the whole block that holds it is read.
pub fn read_sector(
    device: &dyn BlockDevice,
    sector: u64,
    out: &mut [u8; 512],
) -> Result<(), Error> {
    let unit = device.info().unit();
    let first = sector - sector % unit;
    let mut page = mem::CachePage::new()?;
    let len = (unit * SECTOR) as usize;
    device.read(first, &mut [SegmentMut { page: &mut page, offset: 0, len }])?;
    let at = ((sector - first) * SECTOR) as usize;
    out.copy_from_slice(&page.bytes()[at..at + 512]);
    Ok(())
}

/// The most pages of zeros one request of [`write_zeros`] writes.
const ZERO_PAGES: usize = 32;

/// Writes zeros over the `len` bytes of `device` from byte `at`, both whole
/// logical blocks: for the part of a file that its disk has no other way
/// to say is empty. Each request writes one page over and over, so that a
/// file grown by a gigabyte does not cost a request for each page of it.
///
/// # Errors
///
/// As [`BlockDevice::write`], with some of the zeros written.
pub fn write_zeros(device: &dyn BlockDevice, at: u64, len: u64) -> Result<(), Error> {
    let zeros = mem::CachePage::new()?;
    let most = device.info().max_segments.clamp(1, ZERO_PAGES);
    let mut done = 0;
    while done < len {
        let now = (len - done).min((most * PAGE_SIZE) as u64) as usize;
        let segments: [Segment<'_>; ZERO_PAGES] = core::array::from_fn(|i| Segment {
            page: &zeros,
            offset: 0,
            len: now.saturating_sub(i * PAGE_SIZE).min(PAGE_SIZE),
        });
        device.write((at + done) / SECTOR, &segments[..now.div_ceil(PAGE_SIZE)])?;
        done += now as u64;
    }
    Ok(())
}
