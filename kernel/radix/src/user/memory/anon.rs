// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Anonymous memory (Phase 8, radix-address-space(2)): what POSIX's `mmap`
//! makes.
//!
//! An anonymous region is a run of addresses with an access and nothing
//! behind it yet. A page is made the first time the program touches it
//! ([`SpaceObject::resolve`], from the fault handler or from a copy of the
//! kernel's that faulted): a page from the frame allocator, owned by
//! `Owner::Anon`, zeroed or filled from the file the region maps
//! ([`FileSource`]), and charged to the space's resource domain. The page
//! allocator's record of the page counts the spaces that map it (its
//! share count): one, until a fork.
//!
//! A fork ([`SpaceObject::fork_into`]) gives the child's space an entry
//! for every page the parent's has, and counts it shared. A page of a
//! private region is then mapped read-only in both, whatever the region
//! allows, so the first write to it faults: a page shared by more than one
//! space is copied for the writer, which maps its copy writable and lets
//! go of the original; a page no other space maps any more is made
//! writable again in place. A page goes back to the allocator when the
//! last space that maps it lets go of it.
//!
//! A shared mapping (`MAP_SHARED`) keeps its pages in a [`SharedPages`],
//! which the regions of every space that maps it hold: a fault in any of
//! them maps the mapping's page, made by whichever space touched it first,
//! so a page first touched after a fork is the same page on both sides.
//! The mapping counts as one more sharer of each of its pages and keeps
//! them until the last region that maps it goes; they stay writable
//! wherever the region allows it, and every space sees every write.
//!
//! Every page a space maps is charged to its domain once, shared or not,
//! so a fork charges the child's domain for all the parent's pages up
//! front, and a domain's limit bounds what its programs can touch. So are
//! the page tables that map them, as they are made (ADR 1422).
//!
//! Entries for pages under `PROT_NONE` keep their page without access
//! (the architecture's held entries), so `mprotect` can take access away
//! and give it back without losing what the page holds.
//!
//! A whole page of a file that cannot change, in a region that may not be
//! written, is the page every space that maps it shares (ADR 0563,
//! [`super::program`]): the first space to touch it makes it, and keeps
//! it in the file's [`ProgramRef`] for the others, which counts as one
//! more of its sharers. So a page of a program's code is in memory once,
//! however many processes run the program.
//!
//! A page of a private region that only this space maps, lent to no
//! device, can be swapped out (ADR 0152, [`SpaceObject::swap_out`]): the
//! swap thread looks for pages no CPU used since its last look, writes
//! them to a swap area in runs, and has their entries hold their slots;
//! the next fault at one reads it back ([`SpaceObject::resolve`]). A
//! swapped-out page stays counted and charged, a fork shares its slot as
//! it shares a page, and unmapping it frees the slot.
//!
//! While a space notes which pages of its private memory are written
//! (ADR 0955, [`SpaceObject::track_writes`]), such a page is writable
//! only once its entry marks it written: every page made new is marked,
//! and a page that is not yet faults at its first write, which marks it
//! and makes it writable. A mark stays with its page wherever the page
//! goes: to a swap slot and back, to another frame, to a fork's child.

use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_abi::address_space::{ANONYMOUS_TOP, PAGE_SIZE, USER_START};
use radix_abi::errors::Kernel;
use radix_abi::file::Seals;
use radix_hal::{Holding, MapPageError, PageEdit, Scanned, UserAccess, UserMode};
use radix_mm::{FRAMES, Flags, Owner};
use radix_vfs::{NodeRef, Out};

use alloc::sync::Arc;
use alloc::vec::Vec;

use radix_mm::Kmalloc;
use radix_sync::Mutex;

use super::program::ProgramRef;
use super::{
    Backing, Region, SpaceObject, SpaceRef, first_after, has_offsets, insert, overlaps,
    reserve_region,
};
use crate::Arch;
use crate::domains::DomainRef;
use crate::sched::wait;
use crate::swap;
use crate::user::{Result, error};

/// The most the place of anonymous memory moves below ANONYMOUS_TOP, at
/// random for each space: 1 TiB.
const ANON_WINDOW: u64 = 1 << 40;

/// Where a space's anonymous memory starts from: a random page boundary
/// within [`ANON_WINDOW`] below ANONYMOUS_TOP (`crate::user::random::place`).
pub(super) fn random_top() -> u64 {
    ANONYMOUS_TOP - crate::user::random::place(ANON_WINDOW / PAGE_SIZE) * PAGE_SIZE
}

/// An anonymous region's mapping.
#[derive(Clone, Default)]
pub struct Anon {
    /// What the program may do with its pages; none (`PROT_NONE`) keeps
    /// them out of reach.
    pub access: Option<UserAccess>,
    /// The pages of a shared mapping (`MAP_SHARED`), which every space
    /// that maps it uses, rather than each side of a fork getting a copy
    /// when it writes; `None` for a private one.
    pub shared: Option<SharedRef>,
    /// The file its pages are filled from, if any.
    pub file: Option<FileSource>,
    /// Whether its access may never be made writable: a shared mapping of
    /// a memory file opened only to read, or of a segment attached to
    /// read (ADR 0490), as Linux refuses `mprotect` to make one writable.
    pub read_only: bool,
    /// The System V segment it attaches, if it does (ADR 0490): its count
    /// of attachments counts the regions that hold it.
    pub segment: Option<crate::fs::shm::Attachment>,
}

/// How many pages a fault maps at most, of those around its own that are
/// there already: an aligned run of 64 KiB, as Linux's
/// `fault_around_bytes` (ADR 0799).
pub(super) const AROUND: u64 = 16;

/// How many pages a chunk of a [`SharedPages`] or a
/// [`ProgramPages`](super::program::ProgramPages) holds the frames of.
pub(super) const CHUNK: u64 = 512;

/// The most page tables a space has that its domain is not charged for
/// ([`SpaceObject::charge`]): those that one page needs, one at each level
/// below the top.
const OWED_TABLES: u64 = 3;

/// A chunk's number, and the frames of its pages (0 for one not made).
pub(super) type Chunk = (u64, Vec<u64, Kmalloc>);

/// The pages a memory filesystem's files and segments may hold together,
/// and how many they hold (ADR 0490): what `df` shows of `/devices/shm`.
///
/// A room may lie within another, whose pages its own are too, and be a
/// resource domain's (ADR 0614): a container's memory filesystem then
/// holds no more than its size, than all memory files may together and
/// than the container's memory limit, whoever writes there, and however
/// long a file of it outlives the container.
pub struct Room {
    max: u64,
    used: AtomicU64,
    /// The room it is a part of.
    within: Option<RoomRef>,
    /// The domain its pages are charged to.
    domain: Option<DomainRef>,
}

/// A memory filesystem's room, shared by its files and segments.
pub type RoomRef = Arc<Room, Kmalloc>;

impl Room {
    /// Room for `max` pages, none used, of no other room's and no
    /// domain's.
    pub fn new(max: u64) -> Result<RoomRef> {
        Self::make(Room { max, used: AtomicU64::new(0), within: None, domain: None })
    }

    /// Room for `max` pages, or as many as `within` holds if that is
    /// fewer, each of which takes one of `within`'s and is charged to
    /// `domain`, if one is given.
    pub fn part(within: &RoomRef, max: u64, domain: Option<DomainRef>) -> Result<RoomRef> {
        Self::make(Room {
            max: max.min(within.max),
            used: AtomicU64::new(0),
            within: Some(within.clone()),
            domain,
        })
    }

    fn make(room: Room) -> Result<RoomRef> {
        Arc::try_new_in(room, super::kmalloc()).map_err(|_| error(Kernel::NoMemory))
    }

    /// The most pages it holds.
    pub fn max(&self) -> u64 {
        self.max
    }

    /// How many more pages it, and what it is a part of, have room for.
    pub fn free(&self) -> u64 {
        let own = self.max.saturating_sub(self.used.load(Ordering::Relaxed));
        self.within.as_ref().map_or(own, |outer| own.min(outer.free()))
    }

    /// Counts one more page in it, in what it is a part of and against its
    /// domain, if each has room for it; otherwise in none of them. It goes
    /// outwards as far as rooms are made within each other: a filesystem's
    /// files', its own and all memory files'.
    fn take(&self) -> bool {
        let counted = self.used.try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
            (used < self.max).then_some(used + 1)
        });
        if counted.is_err() {
            return false;
        }
        if self.within.as_ref().is_none_or(|outer| outer.take()) {
            if self.domain.as_ref().is_none_or(|domain| domain.charge(1).is_ok()) {
                return true;
            }
            if let Some(outer) = &self.within {
                outer.give_back(1);
            }
        }
        self.used.fetch_sub(1, Ordering::Relaxed);
        false
    }

    fn give_back(&self, pages: u64) {
        self.used.fetch_sub(pages, Ordering::Relaxed);
        if let Some(outer) = &self.within {
            outer.give_back(pages);
        }
        if let Some(domain) = &self.domain {
            domain.uncharge(pages);
        }
    }
}

/// Why [`SharedPages::make`] made no page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// The page is past the end of its file.
    Past,
    /// Its filesystem's room is full, or the domain a file's pages are
    /// charged to, its maker's or its filesystem's, has no room for
    /// another page.
    NoRoom,
    /// A mapping's domain has no room for another page, or memory ran
    /// out.
    NoMemory,
}

/// What the pages of a [`SharedPages`] are charged to while it holds
/// them, and so what refuses one more.
enum Charge {
    /// A shared mapping's: the domain of the space that made the mapping,
    /// if it has one. Only programs of that domain or one beneath it map
    /// its pages, so a page its limit refuses is memory run out for the
    /// thread that touched it ([`Lack::NoMemory`]).
    Mapping(Option<DomainRef>),
    /// A memory file's or a System V segment's (ADR 0490): its
    /// filesystem's room, or a memory file's own, and the domain either
    /// is of.
    Room(RoomRef),
    /// A memory file with no name's (ADR 0851): the domain of the program
    /// that made the file. The file is handed to programs of other
    /// domains, which map it too, so a page the limit refuses is a full
    /// file to whoever touched it, as a full room is ([`Lack::NoRoom`]):
    /// a fault there is SIGBUS, and never the end of a program whose own
    /// domain has room.
    Maker(DomainRef),
}

impl Charge {
    /// Counts one more page, or says what refused it.
    fn take(&self) -> core::result::Result<(), Lack> {
        match self {
            Charge::Mapping(None) => Ok(()),
            Charge::Mapping(Some(domain)) => domain.charge(1).map_err(|_| Lack::NoMemory),
            Charge::Room(room) => room.take().then_some(()).ok_or(Lack::NoRoom),
            Charge::Maker(domain) => domain.charge(1).map_err(|_| Lack::NoRoom),
        }
    }

    /// Gives back `pages` it counted.
    fn give_back(&self, pages: u64) {
        match self {
            Charge::Mapping(None) => {}
            Charge::Mapping(Some(domain)) | Charge::Maker(domain) => domain.uncharge(pages),
            Charge::Room(room) => room.give_back(pages),
        }
    }
}

/// A shared mapping's pages: page `n` is the one at the region's offset
/// plus `n`, wherever each space maps the region. It holds each page it
/// made as one of the page's sharers, so a page stays while the mapping
/// does, mapped in a space at the moment or not, and is charged meanwhile
/// to the domain of the space that made the mapping, as well as to each
/// space while it maps the page.
///
/// A memory file's or a System V segment's (ADR 0490) are charged to its
/// filesystem's [`Room`] instead, and a memory file with no name's
/// (ADR 0851) to the domain of the program that made the file
/// ([`Charge`]). Either's end where the file does: a fault on a page past
/// the end is SIGBUS, and cutting the file short lets go of the pages
/// past its new end ([`SharedPages::cut`]) and unmaps them from every
/// space ([`super::unmap_past`]).
pub struct SharedPages {
    /// Its pages' frames in chunks of [`CHUNK`], each made with the first
    /// of its pages and kept in order of its number.
    chunks: Mutex<Vec<Chunk, Kmalloc>>,
    /// What its pages are charged to.
    charge: Charge,
    /// How many pages it may have: [`u64::MAX`] for a mapping's, a file's
    /// size in pages for a memory file's. Changed with the chunks locked.
    end: AtomicU64,
    /// How many pages it has made and holds.
    made: AtomicU64,
    /// A memory file's seals, as [`Seals`] bits (radix-file(2)'s `seal`);
    /// none for any other pages. A mapping reads them with the space's
    /// regions locked, and the file changes them with its resize lock held
    /// ([`crate::fs::shm::seal`]).
    seals: AtomicU32,
    /// A number no other pages have had since the kernel started, which
    /// a checkpoint names them by (ADR 0955, [`SharedPages::serial`]).
    serial: u64,
}

/// The [`SharedPages::serial`] of the next pages made.
static SERIAL: AtomicU64 = AtomicU64::new(1);

pub type SharedRef = Arc<SharedPages, Kmalloc>;

impl SharedPages {
    /// A shared mapping's pages, none made yet, charged to `space`'s
    /// domain.
    pub fn new(space: &SpaceObject) -> Result<SharedRef> {
        Self::make_ref(Charge::Mapping(space.domain.clone()), u64::MAX)
    }

    /// A memory file's or segment's pages, none made yet, charged to
    /// `room`, `end` of them for now.
    pub fn in_room(room: RoomRef, end: u64) -> Result<SharedRef> {
        Self::make_ref(Charge::Room(room), end)
    }

    /// The pages of a memory file with no name (ADR 0851), none made yet
    /// and none allowed for now, charged to `maker`, the domain of the
    /// program that made the file.
    pub fn of_maker(maker: DomainRef) -> Result<SharedRef> {
        Self::make_ref(Charge::Maker(maker), 0)
    }

    fn make_ref(charge: Charge, end: u64) -> Result<SharedRef> {
        let pages = SharedPages {
            chunks: Mutex::new(Vec::new_in(super::kmalloc())),
            charge,
            end: AtomicU64::new(end),
            made: AtomicU64::new(0),
            seals: AtomicU32::new(0),
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        };
        Arc::try_new_in(pages, super::kmalloc()).map_err(|_| error(Kernel::NoMemory))
    }

    /// How many pages it may have.
    pub fn end(&self) -> u64 {
        self.end.load(Ordering::Acquire)
    }

    /// How many pages it holds.
    pub fn made(&self) -> u64 {
        self.made.load(Ordering::Relaxed)
    }

    /// The number that tells these pages from all others made since the
    /// kernel started: two regions with one map the same pages.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Whether these are a shared mapping's pages (`MAP_SHARED` anonymous
    /// memory), rather than a memory file's or a segment's.
    pub(super) fn of_mapping(&self) -> bool {
        matches!(self.charge, Charge::Mapping(_))
    }

    /// The seals of the memory file whose pages these are, with the write
    /// seal while it is on trial ([`try_write_seal`](Self::try_write_seal)).
    pub fn seals(&self) -> Seals {
        Seals(self.seals.load(Ordering::Acquire) & !WRITE_ON_TRIAL)
    }

    /// Gives the memory file the seals `seals`, which its caller has
    /// checked and serialised with the file's other changes.
    pub fn set_seals(&self, seals: Seals) {
        self.seals.store(seals.bits(), Ordering::Release);
    }

    /// Adds the write seal to the memory file's `seals` on trial, while its
    /// caller looks for mappings that may still write it: nothing can make
    /// a new one meanwhile. [`set_seals`](Self::set_seals) keeps the seal or
    /// takes it back.
    pub fn try_write_seal(&self, seals: Seals) {
        let bits = seals.union(Seals::WRITE).bits() | WRITE_ON_TRIAL;
        self.seals.store(bits, Ordering::Release);
    }

    /// Whether nobody can write them ever again: they are a memory file's
    /// with the write seal, and not on trial.
    pub(super) fn never_change(&self) -> bool {
        let seals = self.seals.load(Ordering::Acquire);
        seals & Seals::WRITE.bits() != 0 && seals & WRITE_ON_TRIAL == 0
    }

    /// Whether a shared mapping of the pages may not be written: the file
    /// is sealed with write or future_write.
    pub(super) fn deny_writing(&self) -> bool {
        self.seals().intersection(Seals::WRITE.union(Seals::FUTURE_WRITE)) != Seals::NONE
    }

    /// The frame of page `index`, zeroed and charged if it is new, counted
    /// as shared once more for the space about to map it.
    fn get(&self, index: u64) -> core::result::Result<u64, Fault> {
        self.make(index).map_err(|lack| match lack {
            // Linux's tmpfs: a fault past the end, or with the filesystem
            // full, is SIGBUS.
            Lack::Past | Lack::NoRoom => Fault::Io,
            Lack::NoMemory => Fault::NoMemory,
        })
    }

    /// The frame of page `index`, made zeroed and charged if it is new,
    /// counted as shared once more for the caller, which lets go of it
    /// with [`unshare_page`]: a space about to map it, or the kernel
    /// writing a memory file.
    pub fn make(&self, index: u64) -> core::result::Result<u64, Lack> {
        let mut chunks = self.chunks.lock();
        if index >= self.end.load(Ordering::Relaxed) {
            return Err(Lack::Past);
        }
        let number = index / CHUNK;
        let at = match chunks.binary_search_by_key(&number, |&(n, _)| n) {
            Ok(at) => at,
            Err(at) => {
                chunks.try_reserve(1).map_err(|_| Lack::NoMemory)?;
                let mut chunk = Vec::new_in(super::kmalloc());
                chunk.try_reserve_exact(CHUNK as usize).map_err(|_| Lack::NoMemory)?;
                // The room for both was reserved; the chunks stay in order.
                for _ in 0..CHUNK {
                    let _ = chunk.push_within_capacity(0);
                }
                let _ = chunks.push_within_capacity((number, chunk));
                chunks[at..].rotate_right(1);
                at
            }
        };
        let slot = &mut chunks[at].1[(index % CHUNK) as usize];
        if *slot != 0 {
            if let Some(info) = FRAMES.info(*slot) {
                info.share();
            }
            return Ok(*slot);
        }
        self.charge.take()?;
        let Ok(phys) = FRAMES.alloc(0, Flags { zero: true, ..Flags::MAY_SLEEP }, Owner::Anon)
        else {
            self.charge.give_back(1);
            return Err(Lack::NoMemory);
        };
        // Its own share, and the caller's.
        if let Some(info) = FRAMES.info(phys) {
            info.set_share_count(2);
        }
        *slot = phys;
        self.made.fetch_add(1, Ordering::Relaxed);
        Ok(phys)
    }

    /// The frame of page `index` if it has been made, counted as shared
    /// once more for the caller, which lets go of it with
    /// [`unshare_page`]: a read of a memory file, which reads a page not
    /// made as zeros without making it.
    pub fn peek(&self, index: u64) -> Option<u64> {
        let chunks = self.chunks.lock();
        if index >= self.end.load(Ordering::Relaxed) {
            return None;
        }
        let at = chunks.binary_search_by_key(&(index / CHUNK), |&(n, _)| n).ok()?;
        let phys = chunks[at].1[(index % CHUNK) as usize];
        if phys == 0 {
            return None;
        }
        FRAMES.info(phys)?.share();
        Some(phys)
    }

    /// [`peek`](Self::peek) at page `first + i` for each bit `i` of
    /// `pages`, with the chunks locked once: puts the frame of each that
    /// has been made in `frames[i]`, counted as shared once more for the
    /// caller, and returns the bits of those. How a fault maps the pages
    /// around it that are there already.
    pub(super) fn peek_run(&self, first: u64, pages: u64, frames: &mut [u64]) -> u64 {
        let chunks = self.chunks.lock();
        let end = self.end.load(Ordering::Relaxed);
        let mut found = 0;
        for (bit, frame) in frames.iter_mut().enumerate().filter(|&(bit, _)| pages & 1 << bit != 0)
        {
            let index = first + bit as u64;
            if index >= end {
                break;
            }
            let Ok(at) = chunks.binary_search_by_key(&(index / CHUNK), |&(n, _)| n) else {
                continue;
            };
            let phys = chunks[at].1[(index % CHUNK) as usize];
            if phys != 0
                && let Some(info) = FRAMES.info(phys)
            {
                info.share();
                *frame = phys;
                found |= 1 << bit;
            }
        }
        found
    }

    /// Lets it have `end` pages, more than it may now: a memory file grew.
    pub fn grow(&self, end: u64) {
        let _chunks = self.chunks.lock();
        if end > self.end.load(Ordering::Relaxed) {
            self.end.store(end, Ordering::Release);
        }
    }

    /// Cuts it to `end` pages: it lets go of those past them, and zeroes
    /// the last one from byte `tail` on (a file's new size within it), so
    /// that growing the file again shows zeros there, as Linux's tmpfs
    /// does. A space that maps a page past the new end keeps it until
    /// [`super::unmap_past`] unmaps it, which the caller does next; a
    /// fault there meanwhile is SIGBUS, and a fork gives the child none
    /// of them (`fork_into`).
    pub fn cut(&self, end: u64, tail: u64) {
        let mut chunks = self.chunks.lock();
        self.end.store(end, Ordering::Release);
        let mut freed = 0;
        for (number, chunk) in chunks.iter_mut() {
            for (i, slot) in chunk.iter_mut().enumerate() {
                let index = *number * CHUNK + i as u64;
                if *slot == 0 {
                    continue;
                }
                if index >= end {
                    unshare(*slot);
                    *slot = 0;
                    freed += 1;
                } else if !tail.is_multiple_of(PAGE_SIZE) && index + 1 == end {
                    zero_tail(*slot, tail % PAGE_SIZE);
                }
            }
        }
        chunks.retain(|(_, chunk)| chunk.iter().any(|&phys| phys != 0));
        drop(chunks);
        self.made.fetch_sub(freed, Ordering::Relaxed);
        self.charge.give_back(freed);
    }
}

impl Drop for SharedPages {
    fn drop(&mut self) {
        let mut made = 0;
        for (_, chunk) in self.chunks.get_mut().iter() {
            for &phys in chunk.iter().filter(|&&phys| phys != 0) {
                unshare(phys);
                made += 1;
            }
        }
        self.charge.give_back(made);
    }
}

/// Lets go of a page [`SharedPages::make`] or [`SharedPages::peek`] gave
/// the caller.
pub fn unshare_page(phys: u64) {
    unshare(phys);
}

/// The file an anonymous region's pages are filled from when they are
/// made: page `n` of the source (the region's offset plus the page's
/// place in it) holds the file's bytes from `base + n * PAGE_SIZE`, as far
/// as `size` bytes from `base` reach, and zeros past that.
#[derive(Clone)]
pub struct FileSource {
    /// The file.
    pub node: NodeRef,
    /// Where the source's first page starts in the file, a page boundary.
    pub base: u64,
    /// How many bytes from `base` come from the file.
    pub size: u64,
    /// The file's path: what a crash record names a mapping the program
    /// runs by (ADR 0530), and what a checkpoint's restore maps it again
    /// from (ADR 0952).
    pub name: Option<crate::fs::MapName>,
    /// The pages kept of the file for every space that maps it, if it
    /// cannot change (ADR 0563): [`ProgramPages::of`](super::program::ProgramPages::of).
    pub kept: Option<ProgramRef>,
}

impl FileSource {
    /// The pages kept of the file, and the number of the file's page that
    /// byte `from` of the source starts, if that page is shared there: a
    /// whole page of the file, which cannot change, in a region whose
    /// `access` lets no one write it.
    fn kept_page(&self, from: u64, access: UserAccess) -> Option<(&ProgramRef, u64)> {
        let pages = self.kept_for(access)?;
        let at = self.base.checked_add(from)?;
        (self.size.saturating_sub(from) >= PAGE_SIZE && at.is_multiple_of(PAGE_SIZE))
            .then_some((pages, at / PAGE_SIZE))
    }

    /// The pages kept of the file, if a region whose `access` lets no one
    /// write it may share them: the file cannot change.
    fn kept_for(&self, access: UserAccess) -> Option<&ProgramRef> {
        if access.writes() {
            return None;
        }
        self.kept.as_ref().filter(|pages| pages.usable(&self.node))
    }

    /// [`ProgramPages::take_run`](super::program::ProgramPages::take_run)
    /// for page `first + i` of the source, for each bit `i` of `pages`, in
    /// `kept`: only the pages the file fills whole are kept.
    fn take_kept_run(&self, kept: &ProgramRef, first: u64, pages: u64, frames: &mut [u64]) -> u64 {
        let whole = (self.size / PAGE_SIZE).saturating_sub(first);
        let pages = pages & if whole >= 64 { u64::MAX } else { (1 << whole) - 1 };
        kept.take_run(self.base / PAGE_SIZE + first, pages, frames)
    }
}

/// Where `map_anonymous` puts what it maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// At this address if it is free; anywhere otherwise (0: anywhere).
    Hint(u64),
    /// At this address, replacing what is there (`MAP_FIXED`).
    Fixed(u64),
    /// At this address, if nothing is there (`MAP_FIXED_NOREPLACE`).
    FixedNoReplace(u64),
}

/// How [`SpaceObject::remap`] may place a mapping it grows or moves
/// (ADR 0629), as Linux's `mremap` flags say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Remap {
    /// It may go elsewhere if it cannot grow where it is
    /// (`MREMAP_MAYMOVE`).
    pub may_move: bool,
    /// It goes here, whatever is mapped here going first
    /// (`MREMAP_FIXED`).
    pub to: Option<u64>,
    /// Its old place stays mapped as it was, empty (`MREMAP_DONTUNMAP`):
    /// a private mapping's alone.
    pub keep_old: bool,
    /// Where it goes if it moves, when that is free and `to` is not given.
    pub hint: u64,
}

/// What became of a fault on an address of a space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The page is there now, with the access the fault needed: the
    /// access can be tried again.
    Resolved,
    /// The access is not allowed there, or nothing is mapped: a real
    /// fault (SIGSEGV).
    Refused,
    /// The page could not be filled from its file (SIGBUS).
    Io,
    /// The page's memory went bad, and it was taken out (SIGBUS, with
    /// `BUS_MCEERR_AR`).
    Poisoned,
    /// The space's domain has no room for another page, or memory ran out.
    NoMemory,
    /// Memory ran short with the space's regions locked, and the fault did
    /// not wait for any to be reclaimed: [`SpaceObject::resolve`] lets go
    /// of them, so that the swap thread can swap this space's pages out
    /// too, and tries again. `resolve` never returns it.
    Short,
    /// The page is a file's, mapped shared, and it takes a wait with the
    /// regions let go of ([`SpaceObject::resolve_file`]). `resolve` never
    /// returns it.
    Later,
}

/// The access a page of a private region gets while `sharers` spaces map
/// it: read-only while it is shared, so that a write copies it first.
pub(super) fn private_access(access: UserAccess, sharers: u32) -> UserAccess {
    if sharers > 1 { access.without_write() } else { access }
}

/// A page of RAM as a buffer to read a file into.
pub(super) struct FrameOut {
    pub(super) phys: u64,
}

impl Out for FrameOut {
    fn len(&self) -> usize {
        PAGE_SIZE as usize
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<()> {
        if at.checked_add(bytes.len()).is_none_or(|end| end > PAGE_SIZE as usize) {
            return Err(radix_vfs::Error::BadAddress);
        }
        Arch::write_frames(self.phys + at as u64, bytes);
        Ok(())
    }
}

/// Gives back a page of anonymous memory one space lets go of: the last
/// space to do so frees it.
pub(super) fn unshare(phys: u64) {
    if let Some(info) = FRAMES.info(phys)
        && info.unshare() == 0
    {
        let _ = FRAMES.free(phys, 0, Owner::Anon);
    }
}

/// Lets go of a pin on a page of anonymous memory lent to a device, as
/// [`unshare`] lets go of a space's hold on it.
pub(super) fn unpin(phys: u64) {
    if let Some(info) = FRAMES.info(phys)
        && info.unpin() == 0
    {
        let _ = FRAMES.free(phys, 0, Owner::Anon);
    }
}

/// The most pages a lending lists on the stack ([`SpaceObject::lend`]).
const SHORT_LENDING: usize = 16;

/// The bit of a space's count of lendings ([`SpaceObject::lend`]) that a
/// fork waiting for them sets.
const FORK_WAITS: u64 = 1 << 63;

/// The bit of the seals of a memory file's pages that says that its write
/// seal may yet be taken back ([`SharedPages::try_write_seal`]).
const WRITE_ON_TRIAL: u32 = 1 << 31;

/// What [`SpaceObject::pin_pages`] did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pins {
    /// Pinned every page.
    All,
    /// A page is not there yet, or is read-only for a write into it: one a
    /// fault makes.
    NotReady,
    /// A page is not anonymous memory, or has as many pins as it holds.
    Refused,
}

impl SpaceObject {
    /// Charges `pages` more pages of anonymous memory to its domain, and
    /// the page tables made since the last charge (ADR 1422), with the
    /// regions locked. Where the domain has no room for them, the page
    /// tables that map nothing go first.
    ///
    /// A fault charges before it maps, and so leaves its own page tables
    /// ([`OWED_TABLES`] at most) to the next charge; whatever can make more
    /// at once charges for them before it is done.
    pub(super) fn charge(&self, pages: u64) -> Result<()> {
        if self.try_charge(pages) || self.free_tables() && self.try_charge(pages) {
            Ok(())
        } else {
            Err(error(Kernel::NoMemory))
        }
    }

    /// [`charge`](Self::charge), but only if its domain has the room as it
    /// is; whether it has.
    pub(super) fn try_charge(&self, pages: u64) -> bool {
        let tables = Arch::page_tables(&self.arch);
        let held = self.charged_tables.load(Ordering::Relaxed);
        // Tables that went since pay for some of it.
        let due = tables + pages;
        if let Some(domain) = &self.domain {
            if due > held {
                let server = self.server.load(Ordering::Relaxed);
                if domain.charge_for(due - held, server).is_err() {
                    return false;
                }
            } else if held > due {
                domain.uncharge(held - due);
            }
        }
        if tables != held {
            self.charged_tables.store(tables, Ordering::Relaxed);
        }
        self.anon_pages.fetch_add(pages, Ordering::Relaxed);
        true
    }

    /// Frees the page tables that map nothing, and gives back the charge
    /// for those that were charged, with the regions locked; whether there
    /// were any.
    pub(super) fn free_tables(&self) -> bool {
        let before = Arch::page_tables(&self.arch);
        Arch::free_page_tables(&self.arch);
        let left = Arch::page_tables(&self.arch);
        let held = self.charged_tables.load(Ordering::Relaxed);
        if left < held {
            self.charged_tables.store(left, Ordering::Relaxed);
            if let Some(domain) = &self.domain {
                domain.uncharge(held - left);
            }
        }
        left < before
    }

    /// Gives back the charge for `pages` pages it no longer maps.
    pub(super) fn uncharge(&self, pages: u64) {
        if let Some(domain) = &self.domain {
            domain.uncharge(pages);
        }
        self.anon_pages.fetch_sub(pages, Ordering::Relaxed);
    }

    /// `access` as a page of its private memory gets it when nothing
    /// writes it: without write access while the space notes written
    /// pages, so that the first write faults and marks the page.
    pub(super) fn given(&self, access: UserAccess) -> UserAccess {
        if self.tracking.load(Ordering::Relaxed) { access.without_write() } else { access }
    }

    /// Marks the page at `page` of its private memory written, if the
    /// space notes written pages: a fault made it new, or let a write in.
    /// Called with the regions locked.
    fn note_written(&self, page: u64) {
        if self.tracking.load(Ordering::Relaxed) {
            Arch::mark_written(&self.arch, page);
        }
    }

    /// Lets go of every page of anonymous memory from `start` to `end`.
    pub(super) fn release_range(&self, start: u64, end: u64) {
        // Slots first, so that the walk below finds the lines it empties.
        let mut released = self.release_swapped(start, end);
        Arch::edit_pages(&self.arch, start, end, &mut |_, _, _| PageEdit::Clear, &mut |phys| {
            unshare(phys);
            released += 1;
        });
        self.uncharge(released);
    }

    /// Lets go of the swap slots of the pages from `start` to `end` that
    /// are swapped out: how many there were.
    fn release_swapped(&self, start: u64, end: u64) -> u64 {
        if self.swapped.load(Ordering::Relaxed) == 0 {
            return 0;
        }
        let mut released = 0;
        Arch::clear_swapped(&self.arch, start, end, &mut |slot| {
            crate::swap::free(slot);
            released += 1;
        });
        self.swapped.fetch_sub(released, Ordering::Relaxed);
        released
    }

    /// Unmaps everything from `start` to `end`, whatever region it is in,
    /// in one walk of the page tables: how an ending space lets go of all
    /// it maps. Pages of anonymous memory are given back and uncharged.
    pub(super) fn release_all(&self, start: u64, end: u64) {
        let mut released = self.release_swapped(start, end);
        let mut files = 0;
        Arch::edit_pages(&self.arch, start, end, &mut |_, _, _| PageEdit::Clear, &mut |phys| {
            match FRAMES.info(phys).map(radix_mm::PageInfo::owner) {
                Some(Owner::Anon) => {
                    unshare(phys);
                    released += 1;
                }
                Some(Owner::PageCache) => files += 1,
                // A frame's or a ring's, which their objects keep.
                _ => {}
            }
        });
        self.uncharge(released);
        self.uncount_file_entries(files);
    }

    /// The highest free range of `pages` pages below `top`, if one fits.
    pub(super) fn free_range(regions: &[Region], pages: u64, top: u64) -> Option<u64> {
        let size = pages.checked_mul(PAGE_SIZE)?;
        let mut ceiling = top;
        // The regions are sorted: look at the gaps from the top down.
        for region in regions.iter().rev() {
            if region.end() <= ceiling && ceiling - region.end() >= size {
                return Some(ceiling - size);
            }
            ceiling = ceiling.min(region.start);
        }
        let floor = USER_START + PAGE_SIZE;
        (ceiling >= floor + size).then(|| ceiling - size)
    }

    /// Maps `pages` pages of anonymous memory `anon` describes, placed as
    /// `placement` says, and returns where they went.
    pub fn map_anonymous(&self, pages: u64, anon: Anon, placement: Placement) -> Result<u64> {
        self.map_anonymous_at(pages, anon, placement, 0)
    }

    /// Maps as [`map_anonymous`](Self::map_anonymous) does, from page
    /// `offset` of what `anon` maps: of a memory file's shared pages, for
    /// a mapping of it from that page on.
    pub fn map_anonymous_at(
        &self,
        pages: u64,
        mut anon: Anon,
        placement: Placement,
        offset: u64,
    ) -> Result<u64> {
        if !has_offsets(offset, pages) {
            return Err(Kernel::InvalidArgument.status(5));
        }
        let mut regions = self.regions.lock();
        self.check_new_code(anon.access)?;
        // Read with the regions locked, so that a seal that forbids writing
        // either is seen here, or finds this mapping when it looks for
        // writable ones (`has_writable_mapping`). As on Linux, a
        // writable shared mapping of such a file is refused, and a
        // read-only one can never be made writable.
        if let Some(shared) = &anon.shared
            && shared.deny_writing()
        {
            if anon.access.is_some_and(UserAccess::writes) {
                return Err(error(Kernel::NotPermitted));
            }
            anon.read_only = true;
        }
        let start = self.place(&mut regions, pages, placement)?;
        reserve_region(&mut regions)?;
        let shared = anon.shared.is_some();
        insert(&mut regions, Region { start, pages, backing: Backing::Anon(anon), offset });
        if shared {
            self.may_share.store(true, Ordering::Release);
        }
        Ok(start)
    }

    /// Where a new mapping of `pages` pages, one at least, goes among
    /// `regions`, as `placement` says; what a fixed place holds is
    /// unmapped.
    pub(super) fn place(
        &self,
        regions: &mut Vec<Region, Kmalloc>,
        pages: u64,
        placement: Placement,
    ) -> Result<u64> {
        if pages == 0 {
            return Err(Kernel::InvalidArgument.status(1));
        }
        match placement {
            Placement::Fixed(at) | Placement::FixedNoReplace(at) => {
                let end = radix_ipc::range::user_pages(at, pages)
                    .ok_or(Kernel::InvalidArgument.status(0))?;
                if overlaps(regions, at, end) {
                    if matches!(placement, Placement::FixedNoReplace(_)) {
                        return Err(error(Kernel::AlreadyMapped));
                    }
                    self.cut(regions, at, end)?;
                }
                Ok(at)
            }
            Placement::Hint(hint) => {
                let hinted = (hint != 0 && hint.is_multiple_of(PAGE_SIZE))
                    .then(|| radix_ipc::range::user_pages(hint, pages))
                    .flatten()
                    .is_some_and(|end| !overlaps(regions, hint, end));
                if hinted {
                    return Ok(hint);
                }
                Self::free_range(regions, pages, self.anon_top)
                    .or_else(|| Self::free_range(regions, pages, ANONYMOUS_TOP))
                    .ok_or(error(Kernel::NoMemory))
            }
        }
    }

    /// Gives the memory from `start`, `pages` pages, `access`. Every page
    /// must be anonymous memory or a file's, mapped shared.
    pub fn protect(&self, start: u64, pages: u64, access: Option<UserAccess>) -> Result<()> {
        let end =
            radix_ipc::range::user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
        let mut regions = self.regions.lock();
        self.check_new_code(access)?;
        // All of it such memory, with no gap.
        let mut covered = start;
        let mut read_only = false;
        let mut sealed = false;
        let mut private = true;
        for region in &regions[first_after(&regions, start)..] {
            if covered >= end || region.start > covered {
                break;
            }
            match &region.backing {
                Backing::Anon(anon) => {
                    read_only |= anon.read_only;
                    private &=
                        anon.shared.is_none() && anon.file.is_none() && anon.segment.is_none();
                    // A mapping that is writable already stays so, whatever
                    // the seals the file got after it was made.
                    sealed |= !anon.access.is_some_and(UserAccess::writes)
                        && anon.shared.as_ref().is_some_and(|shared| shared.deny_writing());
                }
                Backing::File(map) => {
                    read_only |= !map.may_write();
                    private = false;
                }
                Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => break,
            }
            covered = region.end();
        }
        if covered < end {
            return Err(error(Kernel::NotMapped));
        }
        // Only private anonymous memory is ever writable and executable
        // (memory.jit, ADR 0624): never a file's pages or shared ones.
        if !private && access == Some(UserAccess::ReadWriteExecute) {
            return Err(error(Kernel::MissingRights));
        }
        // A shared mapping of a file or segment that may only be read stays
        // so, as Linux's mprotect refuses with EACCES.
        if read_only && access.is_some_and(UserAccess::writes) {
            return Err(error(Kernel::MissingRights));
        }
        // A read-only mapping made before a future_write seal cannot be
        // made writable after it, which Linux's `mprotect` allows.
        if sealed && access.is_some_and(UserAccess::writes) {
            return Err(error(Kernel::NotPermitted));
        }
        Self::split_at(&mut regions, start)?;
        Self::split_at(&mut regions, end)?;
        let first = first_after(&regions, start);
        for region in regions[first..].iter_mut().take_while(|r| r.start < end) {
            let (from, to) = (region.start, region.end());
            let anon = match &mut region.backing {
                Backing::Anon(anon) => anon,
                Backing::File(map) => {
                    map.access = access;
                    self.protect_file(from, to, access);
                    continue;
                }
                Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => continue,
            };
            anon.access = access;
            let shared = anon.shared.is_some();
            Arch::edit_pages(
                &self.arch,
                from,
                to,
                &mut |_, phys, _| {
                    let sharers = FRAMES.info(phys).map_or(1, radix_mm::PageInfo::share_count);
                    PageEdit::Set(
                        access.map(
                            |a| {
                                if shared { a } else { self.given(private_access(a, sharers)) }
                            },
                        ),
                    )
                },
                &mut |_| {},
            );
        }
        Ok(())
    }

    /// Unmaps whatever is mapped from `start`, `pages` pages: anonymous
    /// memory and frames alike, passing over what holds nothing.
    pub fn discard(&self, start: u64, pages: u64) -> Result<()> {
        let end =
            radix_ipc::range::user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
        let mut regions = self.regions.lock();
        self.cut(&mut regions, start, end)
    }

    /// Lets go of the pages of anonymous memory from `start`, `pages`
    /// pages, and keeps its regions, as radix-address-space(2)'s `forget`
    /// does: a page touched again is made again by
    /// [`resolve`](Self::resolve), or mapped again if it is a file's. The
    /// regions of frames, rings and devices are passed
    /// over; a page that no region maps fails the whole with not_mapped.
    pub fn forget(&self, start: u64, pages: u64) -> Result<()> {
        let end =
            radix_ipc::range::user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
        let regions = self.regions.lock();
        let first = first_after(&regions, start);
        let meets = || regions[first..].iter().take_while(|r| r.start < end);
        let mut covered = start;
        for region in meets() {
            if region.start > covered {
                break;
            }
            covered = region.end();
        }
        if covered < end {
            return Err(error(Kernel::NotMapped));
        }
        for region in meets() {
            let (from, to) = (region.start.max(start), region.end().min(end));
            match &region.backing {
                Backing::Anon(_) => self.release_range(from, to),
                Backing::File(_) => self.unmap_file(from, to),
                Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => {}
            }
        }
        Ok(())
    }

    /// Changes the mapping of the `pages` pages from `start` to `new_pages`
    /// pages, as Linux's `mremap` does (ADR 0629), and returns where it is
    /// now. Shrinking unmaps the tail, and needs only a region at `start`.
    /// Otherwise the pages must lie in one region of anonymous memory or of
    /// a file mapped shared (not_mapped if they do not); a frame's, a
    /// ring's or a card's cannot grow or move (wrong_kind). Growing extends
    /// the region
    /// where the pages after it are free, or moves it, as `how` allows
    /// (no_memory if it may not, or finds no room). A move takes the pages
    /// as they are, their frames, swap slots and access, by moving their
    /// entries: nothing is copied, and they stay charged to the space.
    /// `pages` 0 maps a shared mapping's pages a second time, from
    /// `start` on. Where no new code may be made
    /// ([`deny_new_code`](Self::deny_new_code)), what is executable is
    /// neither grown nor mapped twice, nor is its old place kept, which
    /// would fill again (not_permitted).
    pub fn remap(&self, start: u64, pages: u64, new_pages: u64, how: Remap) -> Result<u64> {
        let invalid = |at| Err(Kernel::InvalidArgument.status(at));
        if new_pages == 0 {
            return invalid(2);
        }
        if (how.to.is_some() || how.keep_old) && !how.may_move || how.keep_old && pages != new_pages
        {
            return invalid(3);
        }
        if radix_ipc::range::user_pages(start, pages.max(1)).is_none() {
            return invalid(0);
        }
        let end = start + pages * PAGE_SIZE;
        let mut regions = self.regions.lock();
        let index = first_after(&regions, start);
        let Some(region) = regions.get(index).filter(|r| r.start <= start) else {
            return Err(error(Kernel::NotMapped));
        };
        // Shrinking needs only a mapping at `start`, as Linux's: the tail
        // goes, whatever is mapped there, as `discard` takes it.
        if how.to.is_none() && !how.keep_old && new_pages <= pages {
            if new_pages < pages {
                self.cut(&mut regions, start + new_pages * PAGE_SIZE, end)?;
            }
            return Ok(start);
        }
        if end > region.end() {
            return Err(error(Kernel::NotMapped));
        }
        let (access, private) = match &region.backing {
            Backing::Anon(anon) => (anon.access, anon.shared.is_none() && anon.segment.is_none()),
            Backing::File(map) => (map.access, false),
            Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => {
                return Err(error(Kernel::WrongKind));
            }
        };
        if !has_offsets(region.offset + (start - region.start) / PAGE_SIZE, new_pages) {
            return invalid(2);
        }
        if pages == 0 || new_pages > pages || how.keep_old {
            self.check_new_code(access)?;
        }
        // A private mapping has no pages to map twice, and the old place
        // of a shared one would not be empty.
        if pages == 0 && private || how.keep_old && !private {
            return invalid(0);
        }
        // Where a fixed place is, which must not meet the old one.
        let fixed = match how.to {
            Some(to) => {
                let to_end = radix_ipc::range::user_pages(to, new_pages)
                    .ok_or(Kernel::InvalidArgument.status(4))?;
                if end > to && to_end > start {
                    return invalid(4);
                }
                Some((to, to_end))
            }
            None => None,
        };
        if pages == 0 {
            // Taken before the fixed place is cleared, which may hold it.
            let backing = region.backing.piece();
            let offset = region.offset + (start - region.start) / PAGE_SIZE;
            let to = match fixed {
                Some((to, to_end)) => {
                    self.cut(&mut regions, to, to_end)?;
                    to
                }
                None => self.room_for(&regions, new_pages, how)?,
            };
            reserve_region(&mut regions)?;
            let backing = backing.at(self, to, offset, new_pages)?;
            insert(&mut regions, Region { start: to, pages: new_pages, backing, offset });
            return Ok(to);
        }
        if let Some((to, to_end)) = fixed {
            self.cut(&mut regions, to, to_end)?;
            let kept = pages.min(new_pages);
            if kept < pages {
                self.cut(&mut regions, start + kept * PAGE_SIZE, end)?;
            }
            return self.move_region(&mut regions, start, kept, new_pages, to, how.keep_old);
        }
        // Grown where it is, if it ends its region and the pages after
        // that are free.
        if !how.keep_old
            && end == region.end()
            && let Some(grown) = radix_ipc::range::user_pages(start, new_pages)
            && !overlaps(&regions, end, grown)
        {
            let region = &mut regions[index];
            region.pages += new_pages - pages;
            if let Backing::File(map) = &region.backing {
                map.grow(region.offset + region.pages);
            }
            return Ok(start);
        }
        if !how.may_move {
            return Err(error(Kernel::NoMemory));
        }
        let to = self.room_for(&regions, new_pages, how)?;
        self.move_region(&mut regions, start, pages, new_pages, to, how.keep_old)
    }

    /// Where [`remap`](Self::remap) moves a mapping of `pages` pages that
    /// has no fixed place: at `how`'s hint if that is free, else as
    /// anonymous memory the kernel places goes.
    fn room_for(&self, regions: &[Region], pages: u64, how: Remap) -> Result<u64> {
        let hinted = radix_ipc::range::user_pages(how.hint, pages)
            .filter(|&end| !overlaps(regions, how.hint, end))
            .map(|_| how.hint);
        hinted
            .or_else(|| Self::free_range(regions, pages, self.anon_top))
            .or_else(|| Self::free_range(regions, pages, ANONYMOUS_TOP))
            .ok_or(error(Kernel::NoMemory))
    }

    /// Moves the `pages` pages from `start`, which lie in one region of
    /// anonymous memory or of a file, to `to`, where nothing is mapped, as
    /// a region of `new_pages` pages, for [`remap`](Self::remap); with
    /// `keep_old` their old place stays mapped, empty.
    fn move_region(
        &self,
        regions: &mut Vec<Region, Kmalloc>,
        start: u64,
        pages: u64,
        new_pages: u64,
        to: u64,
        keep_old: bool,
    ) -> Result<u64> {
        let end = start + pages * PAGE_SIZE;
        Self::split_at(regions, start)?;
        Self::split_at(regions, end)?;
        // The moved region takes the room its old one leaves; the old
        // place kept empty takes one more.
        reserve_region(regions)?;
        // After the splits, the pages are a region of their own.
        let index = first_after(regions, start);
        if matches!(regions[index].backing, Backing::File(_)) {
            // A file's window is of one place, and entries that moved from
            // it could be missed by a write-back that has passed the new
            // one: the pages are mapped there as they are touched.
            let Region { backing, offset, .. } = &regions[index];
            let backing = backing.at(self, to, *offset, new_pages)?;
            let old = core::mem::replace(&mut regions[index].backing, backing);
            self.unmap_file(start, end);
            drop(old);
        } else {
            self.prepare_move(start, to, pages)?;
            Arch::move_pages(&self.arch, start, to, pages);
        }
        let mut region = regions.remove(index);
        if keep_old {
            let old =
                Region { start, pages, backing: region.backing.piece(), offset: region.offset };
            insert(regions, old);
        }
        region.start = to;
        region.pages = new_pages;
        insert(regions, region);
        Ok(to)
    }

    /// Makes the page tables for a move of the `pages` pages from `start`
    /// to `to`, and charges for them.
    fn prepare_move(&self, start: u64, to: u64, pages: u64) -> Result<()> {
        let prepare = || {
            Arch::prepare_move(&self.arch, start, to, pages).map_err(|failed| {
                error(match failed {
                    MapPageError::NoMemory => Kernel::NoMemory,
                    MapPageError::AlreadyMapped => Kernel::AlreadyMapped,
                })
            })
        };
        let mut ready = prepare();
        if ready.is_ok() && !self.try_charge(0) {
            // With every other table that maps nothing go those made just
            // now.
            self.free_tables();
            ready = prepare();
            if ready.is_ok() && !self.try_charge(0) {
                ready = Err(error(Kernel::NoMemory));
            }
        }
        if ready.is_err() {
            self.free_tables();
        }
        ready
    }

    /// Maps page `page` of shared `region` with `access`: the mapping's
    /// page, made now if no space has touched it yet. The page is charged
    /// to the space.
    fn map_shared(
        &self,
        pages: &SharedPages,
        region: &Region,
        page: u64,
        access: UserAccess,
    ) -> Fault {
        if self.charge(1).is_err() {
            return Fault::NoMemory;
        }
        let phys = match pages.get(region.offset + (page - region.start) / PAGE_SIZE) {
            Ok(phys) => phys,
            Err(fault) => {
                self.uncharge(1);
                return fault;
            }
        };
        if Arch::set_entry(&self.arch, page, phys, Some(access), false).is_err() {
            // The mapping keeps its share.
            unshare(phys);
            self.uncharge(1);
            return Fault::NoMemory;
        }
        Fault::Resolved
    }

    /// Makes a new page for page `page` of `region`, filled as it says,
    /// to map with `access`; returns its frame. The page is charged to the
    /// space. A page of a file that cannot change, which the space may not
    /// write, is the one kept for it if one is, and is kept if it is new.
    fn new_page(
        &self,
        region: &Region,
        anon: &Anon,
        page: u64,
        access: UserAccess,
        wait: bool,
    ) -> core::result::Result<u64, Fault> {
        self.charge(1).map_err(|_| Fault::NoMemory)?;
        let from = (region.offset + (page - region.start) / PAGE_SIZE) * PAGE_SIZE;
        let kept = anon.file.as_ref().and_then(|file| file.kept_page(from, access));
        if let Some((pages, index)) = kept
            && let Some(phys) = pages.take(index)
        {
            return Ok(phys);
        }
        let flags = Flags { zero: anon.file.is_none(), ..Flags::MAY_SLEEP };
        // A zeroed page of a region of more than a run, whose page before
        // is there, is likely one of many a buffer has touched in order:
        // it takes the next frame of this CPU's run of contiguous ones, so
        // that the buffer lies in long stretches of memory, which devices
        // and hypervisors move faster. Smaller regions, which a program's
        // start fills, keep taking the frames freed last.
        let in_order = anon.file.is_none()
            && region.pages >= u64::from(radix_mm::RUN_FRAMES)
            && page > region.start
            && Arch::query_entry(&self.arch, page - PAGE_SIZE).is_some();
        let phys = match fault_frame(flags, in_order, wait) {
            Ok(phys) => phys,
            Err(fault) => {
                self.uncharge(1);
                return Err(fault);
            }
        };
        let mut filled = 0;
        if let Some(file) = &anon.file {
            if from < file.size {
                let want = (file.size - from).min(PAGE_SIZE) as usize;
                let mut out = FrameOut { phys };
                match file
                    .node
                    .read(file.base + from, &mut BoundedOut { inner: &mut out, len: want })
                {
                    Ok(read) => {
                        filled = read as u64;
                        self.file_faults.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(_) => {
                        let _ = FRAMES.free(phys, 0, Owner::Anon);
                        self.uncharge(1);
                        return Err(Fault::Io);
                    }
                }
            }
            zero_tail(phys, filled);
        }
        if let Some(info) = FRAMES.info(phys) {
            info.set_share_count(1);
        }
        Ok(match kept {
            Some((pages, index)) if filled == PAGE_SIZE => pages.keep(index, phys),
            _ => phys,
        })
    }

    /// Resolves a fault at `address` of this space, by a write or an
    /// instruction fetch or neither: makes the page if its region is
    /// anonymous memory that allows the access, or copies it if it is
    /// shared with another space and written to; or maps the page of the
    /// file that its region shows.
    pub fn resolve(&self, address: u64, write: bool, execute: bool) -> Fault {
        let page = address & !(PAGE_SIZE - 1);
        // With a swap area on, a fault that finds memory short does not
        // wait for it with the regions locked, where the swap thread would
        // pass this space over: it lets go of them, has the swap thread
        // make room, and tries again. The last try waits, as any
        // allocation does.
        let mut tries = if swap::on_any() { SHORT_TRIES } else { 0 };
        let fault = loop {
            let fault = {
                let regions = self.regions.lock();
                debug_assert!(
                    Arch::page_tables(&self.arch)
                        <= self.charged_tables.load(Ordering::Relaxed) + OWED_TABLES,
                    "more page tables than the next charge pays for"
                );
                self.resolve_page(&regions, page, write, execute, tries == 0)
            };
            match fault {
                Fault::Short => {
                    tries -= 1;
                    if !swap::reclaim(SHORT_WAIT_NS) {
                        tries = 0;
                    }
                }
                Fault::Later => break self.resolve_file(page, write, execute),
                fault => break fault,
            }
        };
        if fault == Fault::Resolved {
            self.count_fault();
        }
        fault
    }

    /// Counts a page made for this space.
    fn count_fault(&self) {
        self.faults.fetch_add(1, Ordering::Relaxed);
        // On the CPU the thread runs on now, which a move since only
        // shares a line with another for once.
        super::FAULTS.this().fetch_add(1, Ordering::Relaxed);
    }

    /// [`resolve`](Self::resolve), at page `page`, with the space's
    /// regions locked and given: [`Fault::Short`] if memory ran short and
    /// not `wait`, and [`Fault::Later`] for a file's page that is not ready.
    #[inline]
    fn resolve_page(
        &self,
        regions: &[Region],
        page: u64,
        write: bool,
        execute: bool,
        wait: bool,
    ) -> Fault {
        let Some(region) = regions.get(first_after(regions, page)).filter(|r| r.start <= page)
        else {
            return Fault::Refused;
        };
        let anon = match &region.backing {
            Backing::Anon(anon) => anon,
            Backing::File(_) => return self.map_cached(regions, page, write, execute),
            // A frame's or ring's page is mapped from the start, so it
            // faults for want of access, or while a large page of it was
            // split (`cut`, which holds the lock taken above): then it is
            // mapped again by now, and the access is tried again.
            Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => {
                return match Arch::query_page(&self.arch, page) {
                    Some((_, now)) if (!write || now.writes()) && (!execute || now.executes()) => {
                        Fault::Resolved
                    }
                    _ => Fault::Refused,
                };
            }
        };
        let Some(access) = anon.access else { return Fault::Refused };
        if (write && !access.writes()) || (execute && !access.executes()) {
            return Fault::Refused;
        }
        match Arch::query_entry(&self.arch, page) {
            Some((phys, Some(now))) => {
                if !write || now.writes() {
                    // Another thread made it meanwhile.
                    return Fault::Resolved;
                }
                let sharers = FRAMES.info(phys).map_or(1, radix_mm::PageInfo::share_count);
                // Only a fork of this space, which holds its regions' lock,
                // makes a page more shared: one space alone stays alone.
                if anon.shared.is_some() || sharers <= 1 {
                    return match Arch::set_entry(&self.arch, page, phys, Some(access), true) {
                        Ok(()) => {
                            if anon.shared.is_none() {
                                self.note_written(page);
                            }
                            Fault::Resolved
                        }
                        Err(_) => Fault::NoMemory,
                    };
                }
                // Copy on write: the copy is this space's, the original
                // stays with the others.
                let copy = match fault_frame(Flags::MAY_SLEEP, false, wait) {
                    Ok(copy) => copy,
                    Err(fault) => return fault,
                };
                Arch::copy_frame(copy, phys);
                if let Some(info) = FRAMES.info(copy) {
                    info.set_share_count(1);
                }
                if Arch::set_entry(&self.arch, page, copy, Some(access), false).is_err() {
                    let _ = FRAMES.free(copy, 0, Owner::Anon);
                    return Fault::NoMemory;
                }
                unshare(phys);
                region.trim_kept_page(page);
                self.note_written(page);
                Fault::Resolved
            }
            Some((phys, None)) => {
                // Held without access, from before its region allowed it.
                let sharers = FRAMES.info(phys).map_or(1, radix_mm::PageInfo::share_count);
                let now = if anon.shared.is_some() {
                    access
                } else {
                    self.given(private_access(access, sharers))
                };
                // Still shared, or not yet marked written while the space
                // notes written pages, a write faults again.
                match Arch::set_entry(&self.arch, page, phys, Some(now), true) {
                    Ok(()) => Fault::Resolved,
                    Err(_) => Fault::NoMemory,
                }
            }
            None => {
                if let Some(pages) = &anon.shared {
                    let fault = self.map_shared(pages, region, page, access);
                    if fault == Fault::Resolved && !write {
                        self.map_around(region, page, access, |first, wanted, frames| {
                            pages.peek_run(first, wanted, frames)
                        });
                    }
                    return fault;
                }
                if self.swapped.load(Ordering::Relaxed) > 0
                    && let Some(slot) = Arch::swapped(&self.arch, page)
                {
                    let now = if write { access } else { self.given(access) };
                    let fault = self.swap_in(page, slot, Some(now), wait);
                    if fault == Fault::Resolved && write {
                        self.note_written(page);
                    }
                    return fault;
                }
                let phys = match self.new_page(region, anon, page, access, wait) {
                    Ok(phys) => phys,
                    Err(fault) => return fault,
                };
                if Arch::set_entry(&self.arch, page, phys, Some(access), false).is_err() {
                    unshare(phys);
                    self.uncharge(1);
                    return Fault::NoMemory;
                }
                // New since the space's pages were last saved.
                self.note_written(page);
                if let Some(file) = &anon.file
                    && let Some(kept) = file.kept_for(access)
                {
                    self.map_around(region, page, access, |first, wanted, frames| {
                        file.take_kept_run(kept, first, wanted, frames)
                    });
                }
                Fault::Resolved
            }
        }
    }

    /// Maps the pages around `page` of `region`, which a fault that did
    /// not write just mapped, that are there already and that the space
    /// does not hold yet, with `access`: those of the aligned run of
    /// [`AROUND`] pages that holds it, within the region (ADR 0799). A
    /// program that reads a shared mapping or runs a program's code then
    /// takes a fault for every run of them rather than for every page, as
    /// on Linux. `find(first, pages, frames)` finds them, page `first + i`
    /// of the region's source for each bit `i` of `pages`, as
    /// [`SharedPages::peek_run`] does. Each page mapped is charged to the
    /// space; none is mapped if its domain has no room for them.
    fn map_around(
        &self,
        region: &Region,
        page: u64,
        access: UserAccess,
        find: impl FnOnce(u64, u64, &mut [u64]) -> u64,
    ) {
        let run = AROUND * PAGE_SIZE;
        let start = (page & !(run - 1)).max(region.start);
        let end = ((page & !(run - 1)) + run).min(region.end());
        // At most AROUND pages.
        let count = ((end - start) / PAGE_SIZE) as u32;
        let empty = Arch::empty_pages(&self.arch, start, count);
        if empty == 0 {
            return;
        }
        let mut frames = [0; AROUND as usize];
        let frames = &mut frames[..count as usize];
        let found = find(region.offset + (start - region.start) / PAGE_SIZE, empty, frames);
        if found == 0 {
            return;
        }
        let charged = self.try_charge(u64::from(found.count_ones()));
        let mapped =
            if charged { Arch::fill_pages(&self.arch, start, frames, found, access) } else { 0 };
        let left = found & !mapped;
        for (_, &phys) in frames.iter().enumerate().filter(|&(bit, _)| left & 1 << bit != 0) {
            unshare(phys);
        }
        if charged {
            self.uncharge(u64::from(left.count_ones()));
        }
    }

    /// Makes the pages for `len` bytes from `address` ready for reading,
    /// or writing if `write`, as faults on them would, passing over those
    /// that are: how a copy that could not wait for a page, under a lock
    /// that making one can take, gets them before it tries again. `false`
    /// if one cannot be made.
    pub fn fault_in(&self, address: u64, len: usize, write: bool) -> bool {
        let Some(end) = address.checked_add(len as u64) else { return false };
        let mut page = address & !(PAGE_SIZE - 1);
        while page < end {
            let ready = match Arch::query_entry(&self.arch, page) {
                Some((_, Some(access))) => !write || access.writes(),
                _ => false,
            };
            if !ready && self.resolve(page, write, false) != Fault::Resolved {
                return false;
            }
            page += PAGE_SIZE;
        }
        true
    }

    /// Lends the pages of `len` bytes from `address` to a device that
    /// reads them, or writes them if `write`: makes them as faults would,
    /// pins them ([`radix_mm::PageInfo::pin`]) and calls `with` with them
    /// (a physical address and length for each part of a page, in order),
    /// then lets go of them. A page the program unmaps meanwhile stays
    /// until then. A fork waits for every lending under way: it would make
    /// a page read-only in both spaces, and the first write to it would
    /// copy it, part-way through what the device writes. `None`, without
    /// calling `with`, if a page cannot be made or is not anonymous memory
    /// (a frame's, a ring's): the caller copies instead.
    pub fn lend<R>(
        &self,
        address: u64,
        len: usize,
        write: bool,
        with: impl FnOnce(&[(u64, u32)]) -> R,
    ) -> Option<R> {
        let end = address.checked_add(len as u64)?;
        if len == 0 {
            return None;
        }
        let pages = (end - (address & !(PAGE_SIZE - 1))).div_ceil(PAGE_SIZE) as usize;
        // A part for each page: on the stack for a short lending, as a
        // disk's 4 KiB and 64 KiB transfers are, so that it takes nothing
        // from the heap; on the heap for a longer one.
        let mut short = [(0, 0); SHORT_LENDING];
        let mut long = Vec::new_in(super::kmalloc());
        let frames = if pages <= SHORT_LENDING {
            &mut short[..pages]
        } else {
            long.try_reserve_exact(pages).ok()?;
            for _ in 0..pages {
                let _ = long.push_within_capacity((0, 0));
            }
            &mut long[..]
        };
        // Pages the program has touched are pinned in one walk of the page
        // tables; if one is not there yet, they are made as faults would
        // make them, with the regions unlocked, and pinned once more.
        match self.pin_pages(address, end, write, frames) {
            Pins::All => {}
            Pins::NotReady
                if self.fault_in(address, len, write)
                    && self.pin_pages(address, end, write, frames) == Pins::All => {}
            _ => return None,
        }
        let result = with(frames);
        for &(phys, _) in frames.iter() {
            unpin(phys & !(PAGE_SIZE - 1));
        }
        // The last lending to end wakes a fork that waits for it; with no
        // fork waiting, nothing is woken.
        if self.lending.fetch_sub(1, Ordering::AcqRel) == FORK_WAITS | 1 {
            wait::wake_all(self.lending_key());
        }
        Some(result)
    }

    /// Pins the pages of the bytes from `address` to `end`, as they are,
    /// into `frames`, a part for each page, and counts a lending, for
    /// [`SpaceObject::lend`]. A page that is not there, or is read-only
    /// for a `write`, or is not anonymous memory pins nothing.
    fn pin_pages(&self, address: u64, end: u64, write: bool, frames: &mut [(u64, u32)]) -> Pins {
        // With the regions locked no page of this space is made or let go
        // of, nor does a fork start.
        let _regions = self.regions.lock();
        // One walk of the page tables pins them in order; it stops at a
        // page that is not there (or is read-only for a `write`), or that
        // cannot be pinned.
        let (mut at, mut pinned) = (address, 0);
        let mut refused = false;
        Arch::frames(&self.arch, address, end, write, &mut |phys| {
            let Some(part) = frames.get_mut(pinned) else {
                refused = true;
                return false;
            };
            match FRAMES.info(phys) {
                Some(info) if info.owner() == Owner::Anon && info.pin() => {}
                _ => {
                    refused = true;
                    return false;
                }
            }
            let n = ((at & !(PAGE_SIZE - 1)) + PAGE_SIZE).min(end) - at;
            *part = (phys + at % PAGE_SIZE, n as u32);
            pinned += 1;
            at += n;
            at < end
        });
        if at < end {
            for &(phys, _) in &frames[..pinned] {
                unpin(phys & !(PAGE_SIZE - 1));
            }
            return if refused { Pins::Refused } else { Pins::NotReady };
        }
        self.lending.fetch_add(1, Ordering::AcqRel);
        Pins::All
    }

    /// Whether any of its pages is lent to a device now.
    pub(super) fn is_lent(&self) -> bool {
        self.lending.load(Ordering::Acquire) & !FORK_WAITS != 0
    }

    /// What a fork waits on for lendings to finish.
    fn lending_key(&self) -> usize {
        core::ptr::from_ref(&self.lending) as usize
    }

    /// Copies this space's bytes at `address` into `out`, as a load of a
    /// thread running in it would find them: for another program, which
    /// answers a call a program running here made (radix-linux-call(2),
    /// ADR 0618). A page at a time: its frame is read through the direct
    /// map with the space's page tables locked, so it stays mapped while
    /// it is read; a page that is not there yet is made as a fault would
    /// make it, and looked for once more. `false` if any byte is not
    /// readable memory of this space.
    pub fn read_other(&self, address: u64, out: &mut [u8]) -> bool {
        self.each_page_of(address, out.len(), false, |phys, done, n| {
            Arch::read_frames(phys, &mut out[done..done + n]);
        })
    }

    /// Copies `bytes` to this space at `address`, as a store of a thread
    /// running in it would, for another program as [`read_other`] reads:
    /// a page shared since a fork is copied first, as the store would
    /// copy it, and a page of a file mapped shared is made ready to be
    /// written, as the store would have it made: the cache knows of the
    /// change while the entry is writable. `false` if any byte is not
    /// writable memory of this space.
    ///
    /// [`read_other`]: SpaceObject::read_other
    pub fn write_other(&self, address: u64, bytes: &[u8]) -> bool {
        self.each_page_of(address, bytes.len(), true, |phys, done, n| {
            Arch::write_frames(phys, &bytes[done..done + n]);
        })
    }

    /// Calls `each` for each page's part of the `len` bytes at `address`,
    /// in order, with the part's physical address, its offset in the
    /// bytes and its length, with the page tables locked: for
    /// [`read_other`](SpaceObject::read_other) and
    /// [`write_other`](SpaceObject::write_other).
    fn each_page_of(
        &self,
        address: u64,
        len: usize,
        write: bool,
        mut each: impl FnMut(u64, usize, usize),
    ) -> bool {
        if !radix_ipc::range::user_bytes(address, len as u64) {
            return false;
        }
        let mut done = 0;
        while done < len {
            let at = address + done as u64;
            let n = ((PAGE_SIZE - at % PAGE_SIZE) as usize).min(len - done);
            let mut copied = None;
            // A page made by the fault may be swapped out again before
            // the next walk finds it, under pressure, or a file's written
            // back, which takes write access away.
            for _ in 0..COPY_TRIES {
                // A walk of one page, under the page tables' lock: the
                // frame cannot be unmapped, swapped out or freed until it
                // returns.
                Arch::frames(&self.arch, at, at + n as u64, write, &mut |phys| {
                    // Memory the frame allocator does not keep (a card's
                    // registers) is no program's to lend.
                    let usable = FRAMES.info(phys).is_some();
                    if usable {
                        each(phys + at % PAGE_SIZE, done, n);
                    }
                    copied = Some(usable);
                    false
                });
                match copied {
                    Some(true) => break,
                    Some(false) => return false,
                    None if !self.fault_in(at, n, write) => return false,
                    None => {}
                }
            }
            if copied != Some(true) {
                return false;
            }
            done += n;
        }
        true
    }

    /// Makes sure the page at `address` of private anonymous memory is
    /// there, as the program would find it, and this space's alone, and
    /// returns its frame, for the caller to write with the regions still
    /// locked: once they are let go of, the page may be unmapped, or moved
    /// to another frame. Only for a space no thread runs in yet, which
    /// writes no page meanwhile. A page of a program's file kept for every
    /// space that maps it (ADR 0563) is copied first, as a write would.
    pub(super) fn own_page(&self, regions: &[Region], address: u64) -> Result<u64> {
        let page = address & !(PAGE_SIZE - 1);
        let region = regions
            .get(first_after(regions, page))
            .filter(|region| region.start <= page)
            .filter(
                |region| matches!(&region.backing, Backing::Anon(anon) if anon.shared.is_none()),
            )
            .ok_or(error(Kernel::BadAddress))?;
        if Arch::query_entry(&self.arch, page).is_none() {
            match self.resolve_page(regions, page, false, false, true) {
                Fault::Resolved => self.count_fault(),
                Fault::Io | Fault::Poisoned => return Err(radix_abi::errors::File::Io.status(0)),
                Fault::NoMemory | Fault::Short => return Err(error(Kernel::NoMemory)),
                Fault::Refused | Fault::Later => return Err(error(Kernel::BadAddress)),
            }
        }
        let (phys, access) =
            Arch::query_entry(&self.arch, page).ok_or(error(Kernel::BadAddress))?;
        // The caller writes it, and a copy keeps the mark.
        self.note_written(page);
        if FRAMES.info(phys).is_none_or(|info| info.share_count() <= 1) {
            return Ok(phys);
        }
        let copy =
            fault_frame(Flags::MAY_SLEEP, false, true).map_err(|_| error(Kernel::NoMemory))?;
        Arch::copy_frame(copy, phys);
        if let Some(info) = FRAMES.info(copy) {
            info.set_share_count(1);
        }
        if Arch::set_entry(&self.arch, page, copy, access, false).is_err() {
            let _ = FRAMES.free(copy, 0, Owner::Anon);
            return Err(error(Kernel::NoMemory));
        }
        unshare(phys);
        region.trim_kept_page(page);
        Ok(copy)
    }

    /// Calls `write` with the frame of the page at `address` of private
    /// anonymous memory of this space, which no thread runs in yet, made
    /// as needed and the space's alone. The regions stay locked until it
    /// returns, so that the page keeps that frame (`own_page`): `write`
    /// neither sleeps nor keeps the address.
    pub fn write_new_page(&self, address: u64, write: impl FnOnce(u64)) -> Result<()> {
        let regions = self.regions.lock();
        write(self.own_page(&regions, address)?);
        Ok(())
    }

    /// Writes `bytes` at `address` of this space, which no thread runs in
    /// yet, making its pages as needed: how a new program's stack and
    /// relocations are written.
    pub fn write_new(&self, address: u64, bytes: &[u8]) -> Result<()> {
        let mut done = 0;
        while done < bytes.len() {
            let at = address + done as u64;
            let in_page = (PAGE_SIZE - at % PAGE_SIZE) as usize;
            let n = in_page.min(bytes.len() - done);
            self.write_new_page(at, |phys| {
                Arch::write_frames(phys + at % PAGE_SIZE, &bytes[done..done + n]);
            })?;
            done += n;
        }
        Ok(())
    }

    /// About how many pages [`fork_into`](Self::fork_into) takes for the
    /// child's tables: one for each 512 of this space's pages, and as
    /// many again for the levels above, the regions and the rest.
    pub fn fork_room(&self) -> u64 {
        self.anon_pages.load(Ordering::Relaxed) / 512 + 64
    }

    /// Gives `child`, a new space no thread runs in, what this one maps:
    /// its anonymous memory shared (private pages read-only in both until
    /// written), its frames mapped as they are, its files mapped shared
    /// with no entry yet; rings are left out. The child's domain is
    /// charged for every page of anonymous memory, and for the child's
    /// page tables.
    pub fn fork_into(&self, child: &SpaceRef) -> Result<()> {
        let mut frames = alloc::vec::Vec::new_in(super::kmalloc());
        {
            let regions = self.regions.lock();
            // No lending starts with the regions locked; those under way
            // finish without them.
            // Marked first, so that the last to end wakes it.
            self.lending.fetch_or(FORK_WAITS, Ordering::AcqRel);
            wait::wait_until(self.lending_key(), "fork", || {
                self.lending.load(Ordering::Acquire) == FORK_WAITS
            });
            self.lending.fetch_and(!FORK_WAITS, Ordering::AcqRel);
            let mut copied = child.regions.lock_nested(1);
            copied.try_reserve(regions.len()).map_err(|_| error(Kernel::NoMemory))?;
            frames.try_reserve(regions.len()).map_err(|_| error(Kernel::NoMemory))?;
            // The child maps what this space does, shared memory included.
            child.may_share.store(self.may_share.load(Ordering::Relaxed), Ordering::Release);
            child.vdso.store(self.vdso.load(Ordering::Relaxed), Ordering::Relaxed);
            child.no_new_code.store(self.denies_new_code(), Ordering::Release);
            // The child's program knows the same old vDSO table this one's
            // does, and a checkpoint of it names that table's entries.
            child.vdso_moved.store(self.vdso_moved.load(Ordering::Relaxed), Ordering::Relaxed);
            child.stack.store(self.stack.load(Ordering::Relaxed), Ordering::Relaxed);
            // The child notes written pages as this space does, and its
            // pages keep their marks.
            child.tracking.store(self.tracking.load(Ordering::Relaxed), Ordering::Relaxed);
            for region in regions.iter() {
                match &region.backing {
                    Backing::Anon(_) | Backing::File(_) => {}
                    // Room was reserved above.
                    Backing::Frame(frame) => {
                        let _ = frames.push_within_capacity(frame.clone());
                    }
                    Backing::Ring(_) | Backing::Device(_) => continue,
                }
                // In the child's list before its pages are, so that the
                // child's end lets go of whatever it got.
                let _ = copied.push_within_capacity(Region {
                    start: region.start,
                    pages: region.pages,
                    backing: region.backing.at(child, region.start, region.offset, region.pages)?,
                    offset: region.offset,
                });
            }
            // With the regions locked no page of this space is made or let
            // go of, so these are the pages the child gets.
            let total = self.anon_pages.load(Ordering::Relaxed);
            child.charge(total)?;
            // One walk over all of them, which finds each entry's region as
            // it goes (both are in address order): a walk for each region
            // went down the tables from the top again for every one.
            let (mut at, mut given, mut last) = (0, 0u64, None);
            let (start, end) = match (regions.first(), regions.last()) {
                (Some(first), Some(last)) => (first.start, last.end()),
                _ => (0, 0),
            };
            let result =
                Arch::copy_pages(&self.arch, &child.arch, start, end, &mut |virt, phys, access| {
                    // Only an entry of anonymous memory is counted.
                    last = None;
                    while regions.get(at).is_some_and(|region| region.end() <= virt) {
                        at += 1;
                    }
                    let region = regions.get(at).filter(|region| region.start <= virt);
                    let anon = match region.map(|region| &region.backing) {
                        Some(Backing::Anon(anon)) => anon,
                        Some(Backing::Frame(_)) => return (PageEdit::Keep, Some(access)),
                        // A file's pages are mapped as the child touches
                        // them: a write-back that passed the child's window
                        // already would miss entries copied after. Rings and
                        // cards are left out, as is whatever maps between
                        // the regions.
                        Some(Backing::File(_) | Backing::Ring(_) | Backing::Device(_)) | None => {
                            return (PageEdit::Keep, None);
                        }
                    };
                    // A memory file's page past its end, which a cut
                    // under way has not unmapped yet, is not the child's.
                    if let (Some(pages), Some(region)) = (&anon.shared, region) {
                        let index = region.offset + (virt - region.start) / PAGE_SIZE;
                        if index >= pages.end() {
                            return (PageEdit::Keep, None);
                        }
                    }
                    if let Some(info) = FRAMES.info(phys) {
                        info.share();
                    }
                    last = Some(phys);
                    given += 1;
                    // A private page both sides may write is read-only in
                    // both until one writes it, which copies it; one that
                    // also runs (memory.jit, ADR 0624) stays executable.
                    match access {
                        Some(now) if now.writes() && anon.shared.is_none() => {
                            let kept = Some(now.without_write());
                            (PageEdit::Set(kept), Some(kept))
                        }
                        access => (PageEdit::Keep, Some(access)),
                    }
                });
            if result.is_err() {
                // The entry the walk stopped at was counted, not given.
                if let Some(phys) = last {
                    unshare(phys);
                    given -= 1;
                }
                child.uncharge(total - given);
                return Err(error(Kernel::NoMemory));
            }
            if self.swapped.load(Ordering::Relaxed) > 0 {
                let swapped = self.fork_swapped(child, start, end);
                given += swapped.unwrap_or_else(|given| given);
                if swapped.is_err() {
                    child.uncharge(total - given);
                    return Err(error(Kernel::NoMemory));
                }
            }
            child.uncharge(total.saturating_sub(given));
            child.charge(0)?;
        }
        // Each frame unmaps itself from the child too when it goes. One
        // that went meanwhile did not see the child: it is unmapped here.
        for frame in frames {
            let mut spaces = frame.spaces.lock();
            if frame.closed.load(Ordering::Acquire) {
                drop(spaces);
                child.unmap_backing(&Backing::Frame(frame));
                continue;
            }
            spaces.retain(|weak| weak.strong_count() > 0);
            if spaces.try_reserve(1).is_err() {
                drop(spaces);
                child.unmap_backing(&Backing::Frame(frame));
                return Err(error(Kernel::NoMemory));
            }
            let _ = spaces.push_within_capacity(alloc::sync::Arc::downgrade(child));
        }
        Ok(())
    }
}

/// The pages [`SpaceObject::swap_out`] looks at in one go: where each is,
/// and its frame or slot.
type Found = [(u64, u64); swap::BATCH];

impl SpaceObject {
    /// Gives `child` the pages from `start` to `end` that are swapped out,
    /// sharing their slots and keeping their written marks, with this
    /// space's regions locked: how many, or how many before memory ran
    /// out.
    #[inline(never)]
    fn fork_swapped(
        &self,
        child: &SpaceObject,
        start: u64,
        end: u64,
    ) -> core::result::Result<u64, u64> {
        let mut given = 0;
        let mut at = start;
        while at < end {
            let mut found = [(0, 0, false); swap::BATCH];
            let (mut n, mut next) = (0, end);
            Arch::holdings(&self.arch, at, end, &mut |virt, holding| {
                if let Holding::Swapped { slot, written } = holding {
                    found[n] = (virt, slot, written);
                    n += 1;
                    if n == found.len() {
                        next = virt + PAGE_SIZE;
                        return false;
                    }
                }
                true
            });
            for &(virt, slot, written) in &found[..n] {
                if !swap::share(slot) {
                    return Err(given);
                }
                if Arch::set_swapped(&child.arch, virt, slot, written).is_err() {
                    swap::free(slot);
                    return Err(given);
                }
                child.swapped.fetch_add(1, Ordering::Relaxed);
                given += 1;
            }
            at = next;
        }
        Ok(given)
    }

    /// Takes the frame at `phys`, whose memory went bad (ADR 0168), out of
    /// the pages of this space's private anonymous memory that map it,
    /// which hold [`swap::POISONED`] instead and fault with
    /// [`Fault::Poisoned`] from then on: the first page of any region that
    /// mapped it, if one did. Other pages keep it (shared or file memory, or
    /// memory lent to a device), and meet it again on their next read.
    pub fn retire_frame(&self, phys: u64) -> Option<u64> {
        let regions = self.regions.lock();
        let mut first = None;
        for region in regions.iter() {
            let private = matches!(&region.backing, Backing::Anon(anon) if anon.shared.is_none());
            let mut at = region.start;
            while at < region.end() {
                let (found, n, next) =
                    self.find(at, region.end(), false, |scanned| match scanned {
                        Scanned::Frame { phys: frame, .. } if frame == phys => Some(frame),
                        _ => None,
                    });
                for &(virt, _) in &found[..n] {
                    first.get_or_insert(virt);
                    let anon = FRAMES
                        .info(phys)
                        .is_some_and(|info| info.owner() == Owner::Anon && info.pins() == 0);
                    if private && anon && Arch::retire_page(&self.arch, virt, phys, swap::POISONED)
                    {
                        unshare(phys);
                        region.trim_kept_page(virt);
                        self.swapped.fetch_add(1, Ordering::Relaxed);
                    }
                }
                at = next;
            }
        }
        first
    }

    /// Up to [`swap::BATCH`] pages from `start` to `end` that `pick` takes,
    /// forgetting their use if `forget`: where each is and what `pick`
    /// gave, how many, and where to look on.
    fn find(
        &self,
        start: u64,
        end: u64,
        forget: bool,
        mut pick: impl FnMut(Scanned) -> Option<u64>,
    ) -> (Found, usize, u64) {
        let mut found = [(0, 0); swap::BATCH];
        let (mut n, mut next) = (0, end);
        Arch::scan(&self.arch, start, end, forget, &mut |virt, scanned| {
            if let Some(value) = pick(scanned) {
                found[n] = (virt, value);
                n += 1;
                if n == found.len() {
                    next = virt + PAGE_SIZE;
                    return false;
                }
            }
            true
        });
        (found, n, next)
    }

    /// Swaps out up to `want` pages of its private anonymous memory that
    /// it alone maps, lent to no device, and unused since the last look,
    /// going on from where the last call stopped: how many went. A space
    /// whose regions are locked is passed over, as its owner may be
    /// waiting for memory with them locked, and so is one no thread has
    /// run in yet. `None` once no swap area has room.
    pub(super) fn swap_out(&self, want: u64) -> Option<u64> {
        if !self.running.load(Ordering::Acquire) {
            return Some(0);
        }
        let Some(regions) = self.regions.try_lock() else { return Some(0) };
        let from = self.swap_cursor.load(Ordering::Relaxed);
        let mut out = 0;
        for region in &regions[first_after(&regions, from)..] {
            let Backing::Anon(anon) = &region.backing else { continue };
            let Some(access) = anon.access.filter(|_| anon.shared.is_none()) else { continue };
            let mut at = region.start.max(from);
            while at < region.end() && out < want {
                let (found, n, next) = self.find(at, region.end(), true, |scanned| match scanned {
                    Scanned::Frame { phys, used: false } => FRAMES
                        .info(phys)
                        .filter(|info| {
                            info.owner() == Owner::Anon
                                && info.share_count() == 1
                                && info.pins() == 0
                        })
                        .map(|_| phys),
                    _ => None,
                });
                let Some(went) = self.swap_batch(&found[..n], access) else {
                    self.swap_cursor.store(at, Ordering::Relaxed);
                    return None;
                };
                out += went;
                at = next;
            }
            if out >= want {
                self.swap_cursor.store(at, Ordering::Relaxed);
                return Some(out);
            }
        }
        // Round to the start for the next call.
        self.swap_cursor.store(0, Ordering::Relaxed);
        Some(out)
    }

    /// Swaps out `pages` (where each is, and its frame), which the scan
    /// found unused, of a region whose pages have `access`: how many went,
    /// or `None` if no swap area has room. A page used since, or whose run
    /// could not be written, stays.
    #[inline(never)]
    fn swap_batch(&self, pages: &[(u64, u64)], access: UserAccess) -> Option<u64> {
        if pages.is_empty() {
            return Some(0);
        }
        let (first, got) = swap::take(pages.len())?;
        let mut taken = [false; swap::BATCH];
        for (i, &(virt, phys)) in pages[..got].iter().enumerate() {
            taken[i] = Arch::swap_out(&self.arch, virt, phys, first + i as u64);
            if !taken[i] {
                swap::free(first + i as u64);
            }
        }
        let mut out = 0;
        let mut i = 0;
        while i < got {
            if !taken[i] {
                i += 1;
                continue;
            }
            let mut frames = [0u64; swap::BATCH];
            let mut j = i;
            while j < got && taken[j] {
                frames[j - i] = pages[j].1;
                j += 1;
            }
            let written = swap::write(first + i as u64, &frames[..j - i]).is_ok();
            for (k, &(virt, phys)) in pages.iter().enumerate().take(j).skip(i) {
                if written {
                    unshare(phys);
                    out += 1;
                } else {
                    // Back as it was, with its written mark: its table is
                    // there, with the regions locked, so nothing need be
                    // made.
                    let _ =
                        Arch::set_entry(&self.arch, virt, phys, Some(self.given(access)), false);
                    swap::free(first + k as u64);
                }
            }
            i = j;
        }
        self.swapped.fetch_add(out, Ordering::Relaxed);
        Some(out)
    }

    /// Reads the page at `page` back from `slot`, with `access` (`None`:
    /// held without access), with the regions locked: [`Fault::Short`] if
    /// memory is short and not `wait`.
    pub(super) fn swap_in(
        &self,
        page: u64,
        slot: u64,
        access: Option<UserAccess>,
        wait: bool,
    ) -> Fault {
        if slot == swap::POISONED {
            return Fault::Poisoned;
        }
        let phys = match fault_frame(Flags::MAY_SLEEP, false, wait) {
            Ok(phys) => phys,
            Err(fault) => return fault,
        };
        if swap::read(slot, phys).is_err() {
            let _ = FRAMES.free(phys, 0, Owner::Anon);
            return Fault::Io;
        }
        if let Some(info) = FRAMES.info(phys) {
            info.set_share_count(1);
        }
        if Arch::set_entry(&self.arch, page, phys, access, false).is_err() {
            let _ = FRAMES.free(phys, 0, Owner::Anon);
            return Fault::NoMemory;
        }
        swap::free(slot);
        self.swapped.fetch_sub(1, Ordering::Relaxed);
        self.file_faults.fetch_add(1, Ordering::Relaxed);
        Fault::Resolved
    }

    /// Reads back every page swapped out to swap area `area`.
    pub(super) fn swap_in_area(&self, area: u64) -> core::result::Result<(), Fault> {
        if self.swapped.load(Ordering::Relaxed) == 0 {
            return Ok(());
        }
        let regions = self.regions.lock();
        for region in regions.iter() {
            let Backing::Anon(anon) = &region.backing else { continue };
            let mut at = region.start;
            while at < region.end() {
                let (found, n, next) =
                    self.find(at, region.end(), false, |scanned| match scanned {
                        Scanned::Swapped(slot) if slot >> 32 == area => Some(slot),
                        _ => None,
                    });
                for &(virt, slot) in &found[..n] {
                    match self.swap_in(virt, slot, anon.access.map(|a| self.given(a)), true) {
                        Fault::Resolved => {}
                        fault => return Err(fault),
                    }
                }
                at = next;
            }
        }
        Ok(())
    }
}

/// How many times a copy to or from another program has a page made ready
/// that was gone, or could not be written, when it looked: each time it has
/// to happen in the moment between, so an end to it is all this gives.
const COPY_TRIES: u32 = 16;

/// How many times a fault lets go of its space's regions for the swap
/// thread to make room ([`SpaceObject::resolve`]), and how long it waits
/// each time.
const SHORT_TRIES: u32 = 16;
const SHORT_WAIT_NS: u64 = 200_000_000;

/// A frame of anonymous memory for a fault, with `flags`, from the CPU's
/// run if `sequential`: if not `wait`, taken without reclaiming, and
/// [`Fault::Short`] if none is free then.
fn fault_frame(flags: Flags, sequential: bool, wait: bool) -> core::result::Result<u64, Fault> {
    let frame = match (wait, sequential) {
        (false, _) => FRAMES.alloc_unreclaimed(flags, Owner::Anon, sequential),
        (true, true) => FRAMES.alloc_sequential(flags, Owner::Anon),
        (true, false) => FRAMES.alloc(0, flags, Owner::Anon),
    };
    frame.map_err(|_| if wait { Fault::NoMemory } else { Fault::Short })
}

/// Zeroes a page of RAM from byte `from` to its end.
fn zero_tail(phys: u64, from: u64) {
    let zeros = [0u8; 512];
    let mut at = from;
    while at < PAGE_SIZE {
        let n = (PAGE_SIZE - at).min(zeros.len() as u64);
        Arch::write_frames(phys + at, &zeros[..n as usize]);
        at += n;
    }
}

/// An [`Out`] that takes at most `len` bytes of another.
struct BoundedOut<'a> {
    inner: &'a mut dyn Out,
    len: usize,
}

impl Out for BoundedOut<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn put(&mut self, at: usize, bytes: &[u8]) -> radix_vfs::Result<()> {
        if at.checked_add(bytes.len()).is_none_or(|end| end > self.len) {
            return Err(radix_vfs::Error::BadAddress);
        }
        self.inner.put(at, bytes)
    }
}
