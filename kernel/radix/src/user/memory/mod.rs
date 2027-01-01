// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Address spaces and frames, and mapping one into the other.
//!
//! An address space keeps a list of regions: runs of pages, each mapping
//! part of one frame or ring. A frame remembers which address spaces map
//! it, so that when its last capability goes (and its memory returns to
//! the memory object it came from) it is unmapped from every one of them
//! first: a program never keeps a mapping of memory the kernel has handed
//! to someone else.
//!
//! A program never sees what a frame's memory held before: frames are
//! zeroed before anything maps them. Retyping records new frames under the
//! capability store's locks, and the thread that retyped them zeroes them
//! after letting go of them, in steps of [`ZERO_STEP`] pages, before its
//! call returns; a thread that maps one sooner zeroes what is left itself
//! ([`FrameObject::zero`]). Deleting a frame part-way waits for the step
//! under way and stops the rest, before its memory can go back. So a large
//! retype holds up no other change to the store.
//!
//! Since Phase 8 a region can also be anonymous memory (`anon`): pages the
//! kernel makes when a program first touches them, zeroed or filled from
//! a file, charged to the space's resource domain, and shared after a
//! fork until one side writes to them, or for good in a shared mapping,
//! whose pages every space that maps it finds in one [`SharedPages`].
//! A device can reach a program's anonymous memory in place, for a read
//! or write of a disk the program asked for ([`SpaceObject::lend`]): the
//! pages are pinned while it does, and a fork waits for it to finish.
//! `futex` keeps the threads that wait on words of memory: a word of a
//! space's own memory by the space and its address, a word of memory
//! spaces share by what they share and its place in it
//! ([`SpaceObject::futex_key`]).
//!
//! A page of a space's private anonymous memory that only it maps can be
//! swapped out when memory runs short (ADR 0152, [`swap_out`]): its entry
//! then holds a swap slot, and the next fault at it reads it back. Every
//! space is in a list of weak handles, which the swap thread goes
//! through in turn.
//!
//! A page of a program's file that cannot change is in memory once, for
//! every space that maps it where it may not be written (ADR 0563,
//! [`program`]).
//!
//! When a resource domain's memory nodes change, the `migrate` thread
//! moves the pages of its spaces' private anonymous memory to them
//! (ADR 0942, [`migrate`]).
//!
//! A shared mapping of a file shows the pages of the file's cache
//! (ADR 1420, `file`): they are not the space's, and the cache changes
//! their entries itself.
//!
//! A checkpoint (ADR 0955, [`checkpoint`]) reads a frozen space's regions
//! and writes its pages to a file, and a restore makes a new space from
//! them. While a space notes the pages written ([`track_writes`]), each
//! entry of its private memory marks its page written the first time it
//! is written, so that a checkpoint taken while the programs run
//! (a pre-dump) writes again only those pages.
//!
//! [`track_writes`]: SpaceObject::track_writes
//!
//! Lock order: the capability store, then a frame's zeroing step, then its
//! list of address spaces, then an address space's regions, then a shared
//! mapping's pages, a file's kept pages or a file's cache and its list of
//! windows (then the architecture's page-table lock, then the frame
//! allocator's).

mod anon;
pub mod checkpoint;
mod file;
pub mod futex;
pub mod migrate;
mod program;
mod usage;

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_abi::address_space::{ANONYMOUS_TOP, PAGE_SIZE};
use radix_abi::capability::Rights as AbiRights;
use radix_abi::errors::Kernel;
use radix_cap::CapError;
use radix_hal::{MAX_CPUS, MapPageError, PageEdit, Smp, UserAccess, UserMode};
use radix_ipc::range::user_pages;
use radix_mm::{FRAMES, Flags, HEAP, Kmalloc, Owner};
use radix_sync::{Mutex, Once};

use anon::AROUND;
pub use anon::{
    Anon, Fault, FileSource, Lack, Placement, Remap, Room, RoomRef, SharedPages, SharedRef,
    unshare_page,
};
pub use file::{FileMap, SharedFile, SharedFileRef};
pub use program::{ProgramPages, ProgramRef};

use super::device::DevicePages;
use super::ring::RingRef;
use super::{Result, error, vdso};
use crate::Arch;
use crate::domains::DomainRef;
use crate::percpu::{PerCpu, Slot};

/// An address space, shared.
pub type SpaceRef = Arc<SpaceObject, Kmalloc>;
/// A frame, shared.
pub type FrameRef = Arc<FrameObject, Kmalloc>;
/// What [`SpaceObject::each_running_file`] is told of a part of a file
/// mapped to run: its start, its end, where its start is in its file, and
/// the file's path where it is known.
pub type RunningFile<'a> = dyn FnMut(u64, u64, u64, Option<&crate::fs::Opened>) + 'a;

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// The pages `map_vdso` maps below the vDSO: the clock offsets page and the
/// clock page.
const VDSO_BELOW: u64 = 2;

/// What a region maps. It is not `Clone`: what a second region needs of a
/// file's view depends on where that region is ([`Backing::piece`],
/// [`Backing::at`]).
pub enum Backing {
    /// Pages of a frame.
    Frame(FrameRef),
    /// A ring's shared pages.
    Ring(RingRef),
    /// Anonymous memory, made page by page as it is touched (Phase 8).
    Anon(Anon),
    /// A file's pages in memory, mapped shared (ADR 1420).
    File(FileMap),
    /// A card's registers, memory it reaches, or its network link, which
    /// its driver program maps (ADR 0198): never shared with a child, and
    /// taken away when the card's capability goes.
    Device(DevicePages),
}

impl Backing {
    /// The same, for a piece of its region where the region is.
    fn piece(&self) -> Backing {
        match self {
            Backing::Frame(frame) => Backing::Frame(frame.clone()),
            Backing::Ring(ring) => Backing::Ring(ring.clone()),
            Backing::Anon(anon) => Backing::Anon(anon.clone()),
            Backing::File(map) => Backing::File(map.piece()),
            Backing::Device(pages) => Backing::Device(pages.clone()),
        }
    }

    /// The same, for a region at another place, `start` in `space`, of
    /// `pages` pages from page `offset` of what it maps.
    fn at(&self, space: &SpaceObject, start: u64, offset: u64, pages: u64) -> Result<Backing> {
        match self {
            Backing::File(map) => map.another(space, start, offset, pages).map(Backing::File),
            _ => Ok(self.piece()),
        }
    }

    /// The physical address of page `page` of what it maps: a frame's or a
    /// ring's, which are mapped whole. Anonymous memory has none of its
    /// own, and a file's cache gives its own out (`map` never takes
    /// either).
    fn phys(&self, page: u64) -> Option<u64> {
        match self {
            Backing::Frame(frame) => Some(frame.phys + page * PAGE_SIZE),
            Backing::Ring(ring) => Some(ring.phys(page as usize)),
            Backing::Device(pages) => Some(pages.phys(page)),
            Backing::Anon(_) | Backing::File(_) => None,
        }
    }

    /// Whether the two map the same thing; for a card, any of its parts.
    fn same(&self, other: &Backing) -> bool {
        match (self, other) {
            (Backing::Frame(a), Backing::Frame(b)) => Arc::ptr_eq(a, b),
            (Backing::Ring(a), Backing::Ring(b)) => Arc::ptr_eq(a, b),
            (Backing::Device(a), Backing::Device(b)) => a.same_device(b),
            _ => false,
        }
    }
}

/// A run of mapped pages.
struct Region {
    /// The first page's address.
    start: u64,
    /// How many pages.
    pages: u64,
    /// What they map, from page `offset` of it (for anonymous memory, of
    /// the file it is filled from, or of a shared mapping's pages).
    backing: Backing,
    offset: u64,
}

impl Region {
    fn end(&self) -> u64 {
        self.start + self.pages * PAGE_SIZE
    }

    /// The pages kept of the file its anonymous memory is filled from, if
    /// the file's are kept (ADR 0563), and the first and end of the file's
    /// pages it spans.
    fn kept(&self) -> Option<(&ProgramRef, u64, u64)> {
        let Backing::Anon(Anon { file: Some(file), .. }) = &self.backing else { return None };
        let first = (file.base / PAGE_SIZE).saturating_add(self.offset);
        Some((file.kept.as_ref()?, first, first.saturating_add(self.pages)))
    }

    /// Frees the pages kept of its file that it spans and no space maps
    /// any more, once its own pages are let go of.
    fn trim_kept(&self) {
        if let Some((pages, first, end)) = self.kept() {
            pages.trim(first, end);
        }
    }

    /// Frees the page kept of its file at its page `page`, if no space
    /// maps it any more: once this space let go of it for a copy of its
    /// own, or because its memory went bad. So the kept page does not
    /// stay, charged to no one, beside the copy.
    fn trim_kept_page(&self, page: u64) {
        if let Some((pages, first, _)) = self.kept() {
            let index = first.saturating_add((page - self.start) / PAGE_SIZE);
            pages.trim(index, index.saturating_add(1));
        }
    }
}

/// The index of the first of `regions` that ends after `at`. The list is
/// sorted by address and its regions are disjoint, so a range from `at`
/// can only meet regions from this one on: a binary search, which keeps
/// a fault or an `mmap` cheap in a program with many regions.
fn first_after(regions: &[Region], at: u64) -> usize {
    regions.partition_point(|r| r.end() <= at)
}

/// Whether `region` is one of the pages `map_vdso` maps below the vDSO
/// whose code starts at `vdso` (0 for none): the clock page or the clock
/// offsets page.
fn below_vdso(region: &Region, vdso: u64) -> bool {
    matches!(region.backing, Backing::Frame(_))
        && vdso != 0
        && region.start >= vdso.saturating_sub(VDSO_BELOW * PAGE_SIZE)
        && region.end() <= vdso
}

/// Whether each byte of the `pages` pages from page `first` of what a region
/// maps has an offset there, which names a futex in it.
fn has_offsets(first: u64, pages: u64) -> bool {
    first.checked_add(pages).and_then(|end| end.checked_mul(PAGE_SIZE)).is_some()
}

/// Whether any of `regions` meets the range from `start` to `end`.
fn overlaps(regions: &[Region], start: u64, end: u64) -> bool {
    regions.get(first_after(regions, start)).is_some_and(|r| r.start < end)
}

/// The most regions a space holds: as many as fit in the largest
/// allocation the kernel heap makes, a block of 2^MAX_ORDER pages.
const MOST_REGIONS: usize = (radix_mm::PAGE_SIZE << radix_mm::MAX_ORDER) / size_of::<Region>();

/// Makes room in `regions` for one more region. Room doubles as a list
/// grows, but a doubled list may be more than one allocation can hold
/// while a smaller one still fits: then the list grows by a quarter, or
/// by what is left up to [`MOST_REGIONS`]. So how many regions a space
/// can map does not hang on where its doublings happen to fall.
fn reserve_region(regions: &mut Vec<Region, Kmalloc>) -> Result<()> {
    if regions.try_reserve(1).is_ok() {
        return Ok(());
    }
    let len = regions.len();
    let more = (len / 4).min(MOST_REGIONS.saturating_sub(len)).max(1);
    regions.try_reserve_exact(more).map_err(|_| error(Kernel::NoMemory))
}

/// Puts `region`, which meets none of them, in its place among
/// `regions`, which must have room for it.
fn insert(regions: &mut Vec<Region, Kmalloc>, region: Region) {
    let at = first_after(regions, region.start);
    // The caller reserved the room; the list stays sorted by address.
    let _ = regions.push_within_capacity(region);
    regions[at..].rotate_right(1);
}

/// An address space object.
pub struct SpaceObject {
    arch: <Arch as UserMode>::Space,
    regions: Mutex<Vec<Region, Kmalloc>>,
    /// The domain its anonymous memory and its page tables are charged
    /// to: its process's.
    domain: Option<DomainRef>,
    /// Whether its process is that domain's server, and so charged as
    /// [`Domain::charge_for`](crate::domains::Domain::charge_for) says.
    server: AtomicBool,
    /// How many pages of anonymous memory it maps, each charged once.
    anon_pages: AtomicU64,
    /// How many of its page tables are charged ([`SpaceObject::charge`]):
    /// changed with the regions locked.
    charged_tables: AtomicU64,
    /// How many entries point at files' pages, which the files' caches
    /// count down too as they take pages away: made with its first window
    /// of a file ([`FileMap`]).
    file_entries: Once<Arc<AtomicU64, Kmalloc>>,
    /// Page faults resolved in it, and how many of those read a file
    /// (minor and major faults, `/processes`).
    faults: AtomicU64,
    file_faults: AtomicU64,
    /// Where anonymous memory the kernel places goes: the highest free
    /// range below this, a random distance below ANONYMOUS_TOP.
    anon_top: u64,
    /// Whether it has ever mapped memory another space may map too (a
    /// frame other than the kernel's own, a ring or a shared mapping):
    /// until then a futex word is named by the space alone, with no look
    /// at its regions.
    may_share: AtomicBool,
    /// How many lendings of its memory to devices are under way
    /// ([`SpaceObject::lend`]), which a fork waits for, with the top bit
    /// set while one does.
    lending: AtomicU64,
    /// How many of its pages of anonymous memory are swapped out: counted
    /// in `anon_pages` and charged still.
    swapped: AtomicU64,
    /// Where the swap thread goes on looking for pages to swap out.
    swap_cursor: AtomicU64,
    /// Whether a thread was made to run in it: until then the kernel
    /// writes its new pages by their frames ([`SpaceObject::write_new`]),
    /// so none is swapped out.
    running: AtomicBool,
    /// Where its vDSO's code starts, for `/processes/<n>/maps`; 0 for
    /// none.
    vdso: AtomicU64,
    /// One more than the entries of the vDSO table a checkpointed program
    /// had, when another build of the vDSO was mapped for it (ADR 0955):
    /// 0 while its vDSO is this build's own.
    vdso_moved: AtomicU32,
    /// An address in its first thread's stack, for `/processes/<n>/maps`;
    /// 0 for none known.
    stack: AtomicU64,
    /// How many of its pages of anonymous memory the last walk that moved
    /// them to its domain's memory nodes left on others ([`migrate`]).
    unmoved: AtomicU64,
    /// Whether it notes which pages of its private memory are written
    /// ([`SpaceObject::track_writes`]): while it does, such a page's
    /// entry gives write access only once the page is marked written, so
    /// that the first write after a mark is cleared faults and marks it.
    /// Changed with the regions locked.
    tracking: AtomicBool,
    /// Whether nothing in it may become executable any more
    /// ([`SpaceObject::deny_new_code`]). Set and read with the regions
    /// locked, and never cleared.
    no_new_code: AtomicBool,
}

/// A region as `/processes/<n>/maps` shows it ([`SpaceObject::each_mapping`]).
pub struct Mapping<'a> {
    /// Its first byte's address.
    pub start: u64,
    /// The address past its last byte.
    pub end: u64,
    /// What the program may do with it; none (`PROT_NONE`) keeps it out of
    /// reach.
    pub access: Option<UserAccess>,
    /// Whether other spaces may map its pages too (`MAP_SHARED`, a frame,
    /// a ring).
    pub shared: bool,
    /// Where it starts in the file it maps, in bytes.
    pub offset: u64,
    /// The number of the file's node, 0 for no file.
    pub node: u64,
    /// The path of the file it maps, where the mapping keeps it.
    pub name: Option<&'a crate::fs::Opened>,
    /// What the kernel put there.
    pub place: Place,
}

/// What the kernel put in a region, for its name in `/processes/<n>/maps`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The vDSO's code.
    Vdso,
    /// The clock page or the clock offsets page below it, Linux's `[vvar]`.
    Vvar,
    /// The first thread's stack.
    Stack,
    /// Anything else.
    Other,
}

/// Every address space, for the swap thread: dropped handles are let go
/// of as spaces are added.
static SPACES: Mutex<Option<Vec<Weak<SpaceObject, Kmalloc>, Kmalloc>>> = Mutex::new(None);

/// Where the swap thread goes on in [`SPACES`].
static NEXT_SPACE: AtomicUsize = AtomicUsize::new(0);

/// Page faults resolved in any space, counted by the CPU that resolved
/// them, for the benchmarks ([`faults_resolved`]).
static FAULTS: PerCpu<AtomicU64> = PerCpu::new([const { Slot::new(AtomicU64::new(0)) }; MAX_CPUS]);

/// The page faults resolved in every space since boot, minor and major.
pub fn faults_resolved() -> u64 {
    let cpus = Arch::cpu_count().min(MAX_CPUS);
    (0..cpus).map(|cpu| FAULTS.get(cpu).load(Ordering::Relaxed)).sum()
}

/// The space at or after place `at` of [`SPACES`] that is still there,
/// and the place after it.
fn space_at(at: usize) -> Option<(SpaceRef, usize)> {
    let spaces = SPACES.lock();
    let spaces = spaces.as_ref()?;
    let len = spaces.len();
    (0..len).find_map(|step| {
        let place = (at + step) % len;
        spaces[place].upgrade().map(|space| (space, place + 1))
    })
}

/// Swaps out up to `want` pages of the spaces' anonymous memory, going on
/// from where the last call stopped, for the swap thread: through every
/// space twice at most, since the first look at a page may only find it
/// used since the one before. Returns how many went.
pub fn swap_out(want: u64) -> u64 {
    let count = SPACES.lock().as_ref().map_or(0, Vec::len);
    let mut done = 0;
    for _ in 0..2 * count {
        let Some((space, next)) = space_at(NEXT_SPACE.load(Ordering::Relaxed)) else { break };
        let Some(went) = space.swap_out(want - done) else {
            // No room left; this space goes on from where it stopped.
            return done;
        };
        NEXT_SPACE.store(next, Ordering::Relaxed);
        done += went;
        if done >= want {
            break;
        }
    }
    done
}

/// Brings back every page swapped out to area `area`, for swapoff(8).
pub fn swap_in_all(area: u64) -> core::result::Result<(), Fault> {
    let count = SPACES.lock().as_ref().map_or(0, Vec::len);
    for at in 0..count {
        let space = SPACES.lock().as_ref().and_then(|spaces| spaces.get(at)?.upgrade());
        if let Some(space) = space {
            space.swap_in_area(area)?;
        }
    }
    Ok(())
}

/// Unmaps from every space the pages of `pages`, a memory file's, from
/// page `from` on: the file was cut short ([`SharedPages::cut`], which
/// let go of them and ends the pages there first, so that no fault maps
/// one again and no fork gives a child one). The spaces' list is held
/// throughout, so a space made meanwhile, which maps none of them, waits;
/// a space that maps nothing shared is passed over.
pub fn unmap_past(pages: &SharedRef, from: u64) {
    let spaces = SPACES.lock();
    let Some(spaces) = spaces.as_ref() else { return };
    for space in spaces.iter().filter_map(Weak::upgrade) {
        if !space.may_share.load(Ordering::Acquire) {
            continue;
        }
        let regions = space.regions.lock();
        for region in regions.iter() {
            let Backing::Anon(anon) = &region.backing else { continue };
            let Some(shared) = &anon.shared else { continue };
            if !Arc::ptr_eq(shared, pages) || region.offset + region.pages <= from {
                continue;
            }
            let first = from.saturating_sub(region.offset);
            space.release_range(region.start + first * PAGE_SIZE, region.end());
        }
    }
}

/// Whether any space maps `pages`, a memory file's, shared in a way that
/// is or may be made writable: a region whose file was opened for writing
/// (not [`Anon::read_only`]), whatever its access now, as Linux counts a
/// shared mapping that may write. The file adds the seal write only if
/// none does.
///
/// It is walked as [`unmap_past`] walks, with the spaces' list held, and
/// each space's regions locked in turn. The mapping path
/// ([`SpaceObject::map_anonymous_at`]) reads the file's seals with its
/// space's regions locked, so the seal must be set, provisionally, before
/// this looks: a mapping made before the look is in its space's regions
/// when that space is locked here, and one made after reads the seal and
/// is refused or made read-only for good.
pub fn has_writable_mapping(pages: &SharedRef) -> bool {
    let spaces = SPACES.lock();
    let Some(spaces) = spaces.as_ref() else { return false };
    for space in spaces.iter().filter_map(Weak::upgrade) {
        if !space.may_share.load(Ordering::Acquire) {
            continue;
        }
        let regions = space.regions.lock();
        let writable = regions.iter().any(|region| match &region.backing {
            Backing::Anon(anon) => {
                !anon.read_only
                    && anon.shared.as_ref().is_some_and(|shared| Arc::ptr_eq(shared, pages))
            }
            _ => false,
        });
        if writable {
            return true;
        }
    }
    false
}

/// Pages a step of zeroing a new frame clears: 256 KiB, a few tens of
/// microseconds, which is as long as deleting the frame may wait for it.
pub const ZERO_STEP: u64 = 64;

/// A frame object: 2^order pages of RAM a memory object was retyped into.
pub struct FrameObject {
    phys: u64,
    pages: u64,
    /// Whether its pages are its own, which the kernel allocated for it:
    /// they go back to the frame allocator with the last reference to it
    /// ([`FrameObject::owned`]).
    owned: bool,
    /// Whether the kernel filled it and no capability names it
    /// ([`FrameObject::kept`]), so that no program writes it.
    kept: bool,
    /// Set when its last capability is gone; nothing maps it after.
    closed: AtomicBool,
    /// How many of its pages, from the first, are zero: all of them before
    /// anything maps it.
    zeroed: AtomicU64,
    /// Held while a step of zeroing runs, so that closing waits for the
    /// step under way and no step starts after it.
    zeroing: Mutex<()>,
    /// The address spaces that map it, or did.
    spaces: Mutex<Vec<Weak<SpaceObject, Kmalloc>, Kmalloc>>,
}

impl SpaceObject {
    /// A new, empty address space, whose anonymous memory is charged to
    /// `domain`.
    pub fn new(domain: Option<DomainRef>) -> Option<SpaceRef> {
        let arch = Arch::new_space()?;
        let space = SpaceObject {
            arch,
            regions: Mutex::new(Vec::new_in(kmalloc())),
            domain,
            server: AtomicBool::new(false),
            anon_pages: AtomicU64::new(0),
            charged_tables: AtomicU64::new(0),
            file_entries: Once::new(),
            faults: AtomicU64::new(0),
            file_faults: AtomicU64::new(0),
            anon_top: anon::random_top(),
            may_share: AtomicBool::new(false),
            lending: AtomicU64::new(0),
            swapped: AtomicU64::new(0),
            swap_cursor: AtomicU64::new(0),
            running: AtomicBool::new(false),
            vdso: AtomicU64::new(0),
            vdso_moved: AtomicU32::new(0),
            stack: AtomicU64::new(0),
            unmoved: AtomicU64::new(0),
            tracking: AtomicBool::new(false),
            no_new_code: AtomicBool::new(false),
        };
        let space = Arc::try_new_in(space, kmalloc()).ok()?;
        let mut spaces = SPACES.lock();
        let spaces = spaces.get_or_insert_with(|| Vec::new_in(kmalloc()));
        spaces.retain(|space| space.strong_count() > 0);
        // A space the list has no room for is never swapped out.
        if spaces.try_reserve(1).is_ok() {
            let _ = spaces.push_within_capacity(Arc::downgrade(&space));
        }
        Some(space)
    }

    /// Has its anonymous memory charged as its domain's server's from here
    /// on.
    pub fn set_serves(&self) {
        self.server.store(true, Ordering::Relaxed);
    }

    /// Notes that a thread runs in it from now on, after which its pages
    /// may be swapped out.
    pub fn set_running(&self) {
        self.running.store(true, Ordering::Release);
    }

    /// How many pages of anonymous memory it maps.
    pub fn anon_pages(&self) -> u64 {
        self.anon_pages.load(Ordering::Relaxed)
    }

    /// How many pages its page tables take.
    pub fn page_tables(&self) -> u64 {
        Arch::page_tables(&self.arch)
    }

    /// How many pages it maps in all, and how many of them are in memory:
    /// its anonymous pages made so far, the files' pages in its page
    /// tables, and every page of the frames and rings it maps
    /// (`/processes`'s virtual and resident memory).
    pub fn sizes(&self) -> (u64, u64) {
        let regions = self.regions.lock();
        let mut mapped = 0;
        let mut resident = self.anon_pages().saturating_sub(self.swapped.load(Ordering::Relaxed));
        resident += self.file_pages();
        for region in regions.iter() {
            mapped += region.pages;
            if !matches!(region.backing, Backing::Anon(_) | Backing::File(_)) {
                resident += region.pages;
            }
        }
        (mapped, resident)
    }

    /// The page faults resolved in it that found or made a page without
    /// reading a file, and those that read one (minor and major).
    pub fn faults(&self) -> (u64, u64) {
        let major = self.file_faults.load(Ordering::Relaxed);
        (self.faults.load(Ordering::Relaxed).saturating_sub(major), major)
    }

    /// The architecture's side, which thread contexts load.
    pub fn arch(&self) -> &<Arch as UserMode>::Space {
        &self.arch
    }

    /// Maps `pages` pages of `backing`, from its page `offset`, at
    /// `start`, with `access`. The range must be free.
    pub fn map(
        &self,
        start: u64,
        pages: u64,
        backing: &Backing,
        offset: u64,
        access: UserAccess,
    ) -> Result<()> {
        let mut regions = self.regions.lock();
        self.map_in(&mut regions, start, pages, backing, offset, access)
    }

    /// Maps as [`map`](Self::map) does, at `start`, or, with `start` 0,
    /// where the kernel chooses, as it places anonymous memory given no
    /// hint; returns where it went.
    pub fn map_placed(
        &self,
        start: u64,
        pages: u64,
        backing: &Backing,
        offset: u64,
        access: UserAccess,
    ) -> Result<u64> {
        let mut regions = self.regions.lock();
        let start = match start {
            0 => Self::free_range(&regions, pages, self.anon_top)
                .or_else(|| Self::free_range(&regions, pages, ANONYMOUS_TOP))
                .ok_or(error(Kernel::NoMemory))?,
            start => start,
        };
        self.map_in(&mut regions, start, pages, backing, offset, access)?;
        Ok(start)
    }

    /// Maps the clock offsets page, `offsets`'s one page (ADR 0956), and
    /// the clock page, `clock`'s one page, read-only, and the vDSO,
    /// `image`'s pages, read and execute, each right above the one before
    /// (ADR 0616), where the kernel places anonymous memory given no hint,
    /// or with the vDSO at `at` (already_mapped if anything is there, busy
    /// on a space a thread was made to run in); returns where the vDSO
    /// went. For a space nothing runs in yet, whose end takes away the
    /// pages below the vDSO if the vDSO cannot be mapped.
    pub fn map_vdso(
        &self,
        offsets: &FrameRef,
        clock: &FrameRef,
        image: &FrameRef,
        at: Option<u64>,
    ) -> Result<u64> {
        let pages = image.pages + VDSO_BELOW;
        let mut regions = self.regions.lock();
        let start = match at {
            // Where a checkpointed program had it (ADR 0955), on a space
            // no thread was made to run in.
            Some(at) => {
                if self.running.load(Ordering::Acquire) {
                    return Err(error(Kernel::Busy));
                }
                let start = at
                    .checked_sub(VDSO_BELOW * PAGE_SIZE)
                    .ok_or(Kernel::InvalidArgument.status(0))?;
                let end = user_pages(start, pages).ok_or(Kernel::InvalidArgument.status(0))?;
                if overlaps(&regions, start, end) {
                    return Err(error(Kernel::AlreadyMapped));
                }
                start
            }
            None => Self::free_range(&regions, pages, self.anon_top)
                .or_else(|| Self::free_range(&regions, pages, ANONYMOUS_TOP))
                .ok_or(error(Kernel::NoMemory))?,
        };
        // The kernel's own frames, which no capability names, so no space
        // writes them: a futex word in them is named by the space alone
        // (`shared_futex_key`), and mapping them leaves `may_share` as it
        // was, so that a program's futexes go on being named without a
        // look at its regions.
        let read = UserAccess::Read;
        self.map_kept_in(&mut regions, start, 1, &Backing::Frame(offsets.clone()), 0, read)?;
        let clock_at = start + PAGE_SIZE;
        self.map_kept_in(&mut regions, clock_at, 1, &Backing::Frame(clock.clone()), 0, read)?;
        let code = clock_at + PAGE_SIZE;
        let run = UserAccess::ReadExecute;
        let image_backing = Backing::Frame(image.clone());
        self.map_kept_in(&mut regions, code, image.pages, &image_backing, 0, run)?;
        self.vdso.store(code, Ordering::Relaxed);
        Ok(code)
    }

    /// Has the clock offsets page below its vDSO map `offsets` instead
    /// (ADR 0956), as its process joined a number space whose clocks are
    /// that far from the machine's; nothing if it has no vDSO, or the page
    /// there is no longer the vDSO's own, or is `offsets` already. Only
    /// before its process runs, when no thread can read the old page.
    ///
    /// # Errors
    ///
    /// no_memory if the page cannot be mapped.
    pub fn set_clock_offsets(&self, offsets: &FrameRef) -> Result<()> {
        let mut regions = self.regions.lock();
        let code = self.vdso.load(Ordering::Relaxed);
        let Some(at) = code.checked_sub(VDSO_BELOW * PAGE_SIZE).filter(|_| code != 0) else {
            return Ok(());
        };
        let mapped =
            regions.get(first_after(&regions, at)).and_then(|region| match &region.backing {
                Backing::Frame(frame) if region.start == at && region.pages == 1 => Some(frame),
                _ => None,
            });
        if mapped.is_none_or(|frame| Arc::ptr_eq(frame, offsets) || !vdso::is_offsets_page(frame)) {
            return Ok(());
        }
        self.cut(&mut regions, at, at + PAGE_SIZE)?;
        self.map_kept_in(&mut regions, at, 1, &Backing::Frame(offsets.clone()), 0, UserAccess::Read)
    }

    /// Where its vDSO's code starts, 0 if it has none.
    pub fn vdso_code(&self) -> u64 {
        self.vdso.load(Ordering::Relaxed)
    }

    /// Notes that its vDSO is another build than the one a restored
    /// program had, whose table had `entries` entries.
    pub fn set_vdso_moved(&self, entries: u32) {
        self.vdso_moved.store(entries.saturating_add(1), Ordering::Relaxed);
    }

    /// The entries of the table of the vDSO a restored program had, if
    /// its vDSO is another build now.
    pub fn vdso_moved(&self) -> Option<u32> {
        self.vdso_moved.load(Ordering::Relaxed).checked_sub(1)
    }

    /// Notes that its first thread's stack holds `address`, for
    /// `/processes/<n>/maps`.
    pub fn set_stack(&self, address: u64) {
        self.stack.store(address, Ordering::Relaxed);
    }

    /// Has nothing in it become executable from here on, however it is
    /// asked, for a process that confined itself without `keep_code`
    /// (ADR 1400). The regions stay locked from the look at them to the
    /// change, so a mapping made meanwhile is seen or is refused.
    ///
    /// # Errors
    ///
    /// busy, and nothing changes, while what is executable could still be
    /// written: a page that is writable too; shared memory or a memory
    /// file that is not sealed against writes, or a file mapped shared,
    /// which another mapping, a descriptor or another process may write; a
    /// frame that is not the
    /// kernel's own; or a page that a device still fills
    /// ([`lend`](Self::lend)), whose access may have changed since.
    pub fn deny_new_code(&self) -> Result<()> {
        let regions = self.regions.lock();
        if self.is_lent() {
            return Err(error(Kernel::Busy));
        }
        let written = regions.iter().any(|region| {
            let (access, sealed) = match &region.backing {
                Backing::Anon(anon) => {
                    // A private mapping of a memory file still takes the
                    // pages that it has not touched from there.
                    let file = || crate::fs::shm::pages_of(&anon.file.as_ref()?.node);
                    let sealed = match anon.shared.clone().or_else(file) {
                        Some(pages) => pages.never_change(),
                        None => anon.segment.is_none(),
                    };
                    (anon.access, sealed)
                }
                Backing::File(map) => (map.access, false),
                backing => {
                    let kernels = matches!(backing, Backing::Frame(frame) if frame.kept);
                    (Arch::query_page(&self.arch, region.start).map(|(_, access)| access), kernels)
                }
            };
            access.is_some_and(|access| access.executes() && (access.writes() || !sealed))
        });
        if written {
            return Err(error(Kernel::Busy));
        }
        self.no_new_code.store(true, Ordering::Release);
        Ok(())
    }

    /// Whether [`deny_new_code`](Self::deny_new_code) was called.
    pub fn denies_new_code(&self) -> bool {
        self.no_new_code.load(Ordering::Acquire)
    }

    /// Fails with not_permitted if `access` would make memory of it
    /// executable and it takes no new code. With the regions locked.
    fn check_new_code(&self, access: Option<UserAccess>) -> Result<()> {
        if self.denies_new_code() && access.is_some_and(UserAccess::executes) {
            return Err(error(Kernel::NotPermitted));
        }
        Ok(())
    }

    /// Calls `each` with each of its regions, lowest first, as
    /// `/processes/<n>/maps` shows them (Linux's `/proc/<n>/maps`). The
    /// regions stay locked meanwhile: `each` only writes text.
    pub fn each_mapping(&self, each: &mut dyn FnMut(&Mapping<'_>)) {
        let vdso = self.vdso.load(Ordering::Relaxed);
        let stack = self.stack.load(Ordering::Relaxed);
        let regions = self.regions.lock();
        for region in regions.iter() {
            // Where its first page is in the file it maps, that file's
            // number, and its path.
            let (access, shared, (base, node, name)) = match &region.backing {
                Backing::Anon(anon) => {
                    let file = anon.file.as_ref().map_or((0, 0, None), |file| {
                        (file.base, file.node.stat().id, file.name.as_deref())
                    });
                    (anon.access, anon.shared.is_some(), file)
                }
                Backing::File(map) => {
                    let file = map.file();
                    (map.access, true, (0, file.number, file.name.as_deref()))
                }
                // A frame, a ring or a card's pages are mapped whole, with
                // the access the page tables give.
                _ => {
                    let access = Arch::query_page(&self.arch, region.start).map(|(_, a)| a);
                    (access, true, (0, 0, None))
                }
            };
            let place = if vdso != 0 && region.start == vdso {
                Place::Vdso
            } else if below_vdso(region, vdso) {
                Place::Vvar
            } else if stack != 0 && region.start <= stack && stack < region.end() {
                Place::Stack
            } else {
                Place::Other
            };
            each(&Mapping {
                start: region.start,
                end: region.end(),
                access,
                shared,
                offset: base.saturating_add(region.offset.saturating_mul(PAGE_SIZE)),
                node,
                name,
                place,
            });
        }
    }

    /// [`map`](Self::map), with the regions locked.
    fn map_in(
        &self,
        regions: &mut Vec<Region, Kmalloc>,
        start: u64,
        pages: u64,
        backing: &Backing,
        offset: u64,
        access: UserAccess,
    ) -> Result<()> {
        self.map_kept_in(regions, start, pages, backing, offset, access)?;
        self.may_share.store(true, Ordering::Release);
        Ok(())
    }

    /// [`map_in`](Self::map_in), but leaving `may_share` as it was: for
    /// the kernel's own frames alone.
    fn map_kept_in(
        &self,
        regions: &mut Vec<Region, Kmalloc>,
        start: u64,
        pages: u64,
        backing: &Backing,
        offset: u64,
        access: UserAccess,
    ) -> Result<()> {
        let end = user_pages(start, pages).ok_or(error(Kernel::InvalidArgument))?;
        self.check_new_code(Some(access))?;
        if overlaps(regions, start, end) {
            return Err(error(Kernel::AlreadyMapped));
        }
        reserve_region(regions)?;
        let failed = |err| {
            error(match err {
                MapPageError::AlreadyMapped => Kernel::AlreadyMapped,
                MapPageError::NoMemory => Kernel::NoMemory,
            })
        };
        if let Backing::Frame(frame) = backing {
            // A frame's pages follow one another, so they may go in large
            // pages (ADR 0121).
            let phys = frame.phys + offset * PAGE_SIZE;
            Arch::map_pages(&self.arch, start, phys, pages, access).map_err(failed)?;
        } else if let Backing::Device(device) = backing
            && let Some(phys) = device.contiguous()
        {
            // A card's memory follows one another too.
            let phys = phys + offset * PAGE_SIZE;
            Arch::map_pages(&self.arch, start, phys, pages, access).map_err(failed)?;
        } else {
            let uncached = matches!(backing, Backing::Device(device) if device.uncached());
            for page in 0..pages {
                let virt = start + page * PAGE_SIZE;
                let phys = backing.phys(offset + page).ok_or(error(Kernel::InvalidArgument))?;
                let mapped = if uncached {
                    Arch::map_device_page(&self.arch, virt, phys)
                } else {
                    Arch::map_page(&self.arch, virt, phys, access)
                };
                if let Err(err) = mapped {
                    for done in 0..page {
                        Arch::unmap_page(&self.arch, start + done * PAGE_SIZE);
                    }
                    return Err(failed(err));
                }
            }
        }
        if let Err(full) = self.charge(0) {
            self.unmap_range(start, end);
            self.free_tables();
            return Err(full);
        }
        insert(regions, Region { start, pages, backing: backing.piece(), offset });
        Ok(())
    }

    /// Unmaps `pages` pages from `start`, every one of which must be
    /// mapped; regions the range cuts through keep their other parts.
    pub fn unmap(&self, start: u64, pages: u64) -> Result<()> {
        let end = user_pages(start, pages).ok_or(error(Kernel::InvalidArgument))?;
        let mut regions = self.regions.lock();
        // Every page must be covered: the regions are sorted and disjoint.
        let mut covered = start;
        for region in &regions[first_after(&regions, start)..] {
            if covered >= end || region.start > covered {
                break;
            }
            covered = region.end();
        }
        if covered < end {
            return Err(error(Kernel::NotMapped));
        }
        self.cut(&mut regions, start, end)
    }

    /// Splits the region that `at` falls inside, if one does, in two at
    /// `at` (a page boundary).
    fn split_at(regions: &mut Vec<Region, Kmalloc>, at: u64) -> Result<()> {
        let index = first_after(regions, at);
        if regions.get(index).is_none_or(|r| r.start >= at) {
            return Ok(());
        }
        reserve_region(regions)?;
        let region = &mut regions[index];
        let before = (at - region.start) / PAGE_SIZE;
        let tail = Region {
            start: at,
            pages: region.pages - before,
            backing: region.backing.piece(),
            offset: region.offset + before,
        };
        region.pages = before;
        // Room was reserved above; the list stays sorted.
        let _ = regions.push_within_capacity(tail);
        let last = regions.len() - 1;
        regions[index + 1..=last].rotate_right(1);
        Ok(())
    }

    /// Unmaps whatever is mapped from `start` to `end`, with the regions
    /// locked: the regions inside go, those the range cuts through are
    /// split first.
    fn cut(&self, regions: &mut Vec<Region, Kmalloc>, start: u64, end: u64) -> Result<()> {
        Self::split_at(regions, start)?;
        Self::split_at(regions, end)?;
        // A large page of a frame's that lies across either end becomes a
        // page table first, once those made before are charged: a program
        // whose domain is full gets one more, and not one with each try.
        for at in [start, end] {
            if Arch::is_large_across(&self.arch, at) {
                self.charge(0)?;
                Arch::split_pages(&self.arch, at).map_err(|_| error(Kernel::NoMemory))?;
            }
        }
        // After the splits, the regions the range meets lie wholly inside.
        let first = first_after(regions, start);
        let last = first + regions[first..].partition_point(|r| r.start < end);
        for region in &regions[first..last] {
            self.clear_region(region);
        }
        regions[first..].rotate_left(last - first);
        regions.truncate(regions.len() - (last - first));
        Ok(())
    }

    /// Takes away a region's pages: a frame's, a ring's or a file's are
    /// unmapped, anonymous memory's given back.
    fn clear_region(&self, region: &Region) {
        match region.backing {
            Backing::Anon(_) => {
                self.release_range(region.start, region.end());
                region.trim_kept();
            }
            Backing::File(_) => self.unmap_file(region.start, region.end()),
            Backing::Frame(_) | Backing::Ring(_) | Backing::Device(_) => {
                self.unmap_range(region.start, region.end());
            }
        }
    }

    /// Unmaps a frame's or ring's pages from `start` to `end`, in one walk
    /// of the page tables, large pages and all: their frames are not the
    /// space's to give back. A page alone is no large page's, and goes
    /// without the walk.
    fn unmap_range(&self, start: u64, end: u64) {
        if end - start == PAGE_SIZE {
            Arch::unmap_page(&self.arch, start);
        } else {
            Arch::edit_pages(&self.arch, start, end, &mut |_, _, _| PageEdit::Clear, &mut |_| {});
        }
    }

    /// Takes away everything mapped in it, and its page tables, once its
    /// process has let go of it (by ending, or by running a new program in
    /// another space): its memory is free when the process ends, as Linux
    /// frees a process's, not when the last of its threads is reaped, and
    /// it goes back to the CPU the process ended on. Its parent, told of
    /// the end, then writes its own pages without copying those the two
    /// shared since `fork`. Whoever still holds a capability to it holds an
    /// empty space.
    pub fn empty(&self) {
        let regions = {
            let mut regions = self.regions.lock();
            if let (Some(first), Some(last)) = (regions.first(), regions.last()) {
                self.release_all(first.start, last.end());
            }
            self.free_tables();
            core::mem::replace(&mut *regions, Vec::new_in(kmalloc()))
        };
        // What the regions held goes with the lock let go: the pages of
        // programs' files that only this space mapped too.
        for region in &regions {
            region.trim_kept();
        }
        drop(regions);
    }

    /// Detaches the System V segment attached at `address` (ADR 0490):
    /// unmaps the regions of that attachment, those of the segment that
    /// lie where it put them, as Linux's `shmdt` does, though `mprotect`
    /// split them or `munmap` took some away. Returns the segment;
    /// invalid_argument if none was attached there.
    pub fn detach(&self, address: u64) -> Result<crate::fs::shm::SegmentRef> {
        let mut regions = self.regions.lock();
        let first = first_after(&regions, address);
        let segment = match regions.get(first) {
            Some(Region { start, offset: 0, backing: Backing::Anon(anon), .. })
                if *start == address =>
            {
                anon.segment.as_ref().map(|attached| attached.segment().clone())
            }
            _ => None,
        }
        .ok_or(error(Kernel::InvalidArgument))?;
        let end = address.saturating_add(segment.pages().saturating_mul(PAGE_SIZE));
        let mut at = first;
        while let Some(region) = regions.get(at).filter(|region| region.start < end) {
            let attached = matches!(&region.backing, Backing::Anon(anon)
                if anon.segment.as_ref().is_some_and(|a| a.is(&segment))
                    && region.start - address == region.offset * PAGE_SIZE);
            if attached {
                self.clear_region(region);
                // The attachment it held goes with it.
                regions.remove(at);
            } else {
                at += 1;
            }
        }
        Ok(segment)
    }

    /// Unmaps every region that maps `backing`.
    pub fn unmap_backing(&self, backing: &Backing) {
        let mut regions = self.regions.lock();
        regions.retain(|region| {
            if !region.backing.same(backing) {
                return true;
            }
            self.unmap_range(region.start, region.end());
            false
        });
    }

    /// The parts of files mapped to run, lowest first, for a crash record
    /// (ADR 0530): calls `each` with each [`RunningFile`]. The regions stay
    /// locked meanwhile: `each` only copies.
    pub fn each_running_file(&self, each: &mut RunningFile<'_>) {
        let regions = self.regions.lock();
        for region in regions.iter() {
            let (access, base, name) = match &region.backing {
                Backing::Anon(Anon { access, file: Some(file), .. }) => {
                    (*access, file.base, file.name.as_deref())
                }
                Backing::File(map) => (map.access, 0, map.file().name.as_deref()),
                _ => continue,
            };
            if access != Some(UserAccess::ReadExecute) {
                continue;
            }
            let offset = base.saturating_add(region.offset.saturating_mul(PAGE_SIZE));
            each(region.start, region.end(), offset, name);
        }
    }

    /// The end of the region `address` is in, if one is mapped there.
    pub fn region_end(&self, address: u64) -> Option<u64> {
        let regions = self.regions.lock();
        let region = regions.get(first_after(&regions, address))?;
        (region.start <= address).then(|| region.end())
    }

    /// Whether `address` is mapped, and with which rights.
    pub fn query(&self, address: u64) -> (bool, AbiRights) {
        let page = address & !(PAGE_SIZE - 1);
        match Arch::query_page(&self.arch, page) {
            None => (false, AbiRights(0)),
            Some((_, access)) => (true, rights_of(access)),
        }
    }

    /// What names the futex word at `address`: in memory only this space
    /// maps, the space and the address; in a shared mapping, a frame or a
    /// ring, which other spaces may map anywhere, what is mapped and the
    /// word's place in it, held so that the name stays its own while a
    /// thread waits on it. A space that never mapped such memory names
    /// its words without looking at its regions.
    #[inline]
    pub fn futex_key(&self, address: u64) -> futex::Key {
        // Acquire: a word of memory mapped by another thread is reached
        // through an address that thread gave this one after its mapping
        // was made, which set the flag.
        if self.may_share.load(Ordering::Acquire) {
            self.shared_futex_key(address)
        } else {
            self.own_futex_key(address)
        }
    }

    fn own_futex_key(&self, address: u64) -> futex::Key {
        futex::Key { owner: core::ptr::from_ref(self) as usize, offset: address, hold: None }
    }

    #[inline(never)]
    fn shared_futex_key(&self, address: u64) -> futex::Key {
        let page = address & !(PAGE_SIZE - 1);
        let regions = self.regions.lock();
        let Some(region) = regions.get(first_after(&regions, page)).filter(|r| r.start <= page)
        else {
            return self.own_futex_key(address);
        };
        let (owner, hold) = match &region.backing {
            Backing::Anon(anon) => match &anon.shared {
                Some(pages) => (Arc::as_ptr(pages) as usize, futex::Held::Pages(pages.clone())),
                None => return self.own_futex_key(address),
            },
            // The clock pages and the vDSO are named as `map_vdso` leaves
            // them, whatever else the space maps.
            Backing::Frame(frame) if vdso::is_kept(frame) => {
                return self.own_futex_key(address);
            }
            Backing::Frame(frame) => {
                (Arc::as_ptr(frame) as usize, futex::Held::Frame(frame.clone()))
            }
            Backing::Ring(ring) => (Arc::as_ptr(ring) as usize, futex::Held::Ring(ring.clone())),
            Backing::File(map) => match map.futex_owner() {
                Some(cache) => (cache, futex::Held::File(map.file().clone())),
                None => return self.own_futex_key(address),
            },
            // A card's memory is the driver's alone: no other space maps it.
            Backing::Device(_) => return self.own_futex_key(address),
        };
        let index = region.offset + (page - region.start) / PAGE_SIZE;
        futex::Key { owner, offset: index * PAGE_SIZE + address % PAGE_SIZE, hold: Some(hold) }
    }
}

impl Drop for SpaceObject {
    fn drop(&mut self) {
        // Unmap first, so nothing the regions held stays mapped while it
        // goes; the tables themselves go with the last handle.
        let regions = core::mem::replace(self.regions.get_mut(), Vec::new_in(kmalloc()));
        for region in &regions {
            self.clear_region(region);
        }
        if let Some(domain) = &self.domain {
            domain.uncharge(*self.charged_tables.get_mut());
        }
    }
}

impl FrameObject {
    /// A frame for the `pages` pages from `phys`, which are not zeroed yet:
    /// [`FrameObject::zero`] does that, and nothing maps the frame before.
    pub fn new(phys: u64, pages: u64) -> Option<FrameRef> {
        FrameObject::made(phys, pages, false, false)
    }

    /// The frame that [`new`](Self::new), [`kept`](Self::kept) and
    /// [`owned`](Self::owned) give: a kept one is not zeroed.
    fn made(phys: u64, pages: u64, kept: bool, owned: bool) -> Option<FrameRef> {
        let frame = FrameObject {
            phys,
            pages,
            owned,
            kept,
            closed: AtomicBool::new(false),
            zeroed: AtomicU64::new(if kept { pages } else { 0 }),
            zeroing: Mutex::new(()),
            spaces: Mutex::new(Vec::new_in(kmalloc())),
        };
        Arc::try_new_in(frame, kmalloc()).ok()
    }

    /// A frame for the `pages` pages from `phys` that the kernel filled
    /// and keeps for good: the clock page and the vDSO (ADR 0616), which
    /// every program maps. It is never zeroed, and never closed, as no
    /// capability names it.
    pub fn kept(phys: u64, pages: u64) -> Option<FrameRef> {
        FrameObject::made(phys, pages, true, false)
    }

    /// A frame for the page at `phys`, which the kernel allocated from the
    /// frame allocator and filled, for programs to read: a number space's
    /// clock offsets page (ADR 0956). As a kept frame, it is never zeroed
    /// or closed; its page goes back to the allocator when the last
    /// reference to it goes, which is after the last space that mapped it
    /// let go of its region. `None` if there is no memory for the object,
    /// and then the page has gone back already.
    pub fn owned(phys: u64) -> Option<FrameRef> {
        FrameObject::made(phys, 1, true, true)
    }

    /// Whether its page is the kernel's own ([`FrameObject::owned`]).
    pub fn is_owned(&self) -> bool {
        self.owned
    }

    /// Zeroes the pages not zeroed yet, a step of [`ZERO_STEP`] pages at a
    /// time, unless the frame closes first. Returns whether every page is
    /// zero. Never called with any of the capability store's locks held:
    /// closing holds them and waits for the step under way.
    pub fn zero(&self) -> bool {
        loop {
            if self.zeroed.load(Ordering::Acquire) == self.pages {
                return true;
            }
            let _step = self.zeroing.lock();
            if self.closed.load(Ordering::Acquire) {
                return false;
            }
            // Another thread may have taken a step while this one waited.
            let done = self.zeroed.load(Ordering::Relaxed);
            let pages = (self.pages - done).min(ZERO_STEP);
            Arch::zero_frames(self.phys + done * PAGE_SIZE, pages);
            self.zeroed.store(done + pages, Ordering::Release);
        }
    }

    /// Copies `bytes` into the frame from byte `offset`, zeroing it first:
    /// for the kernel's loader, which fills frames before mapping them.
    pub fn write(&self, offset: u64, bytes: &[u8]) -> Result<()> {
        let end = offset.checked_add(bytes.len() as u64).ok_or(error(Kernel::OutOfRange))?;
        if end > self.pages * PAGE_SIZE {
            return Err(error(Kernel::OutOfRange));
        }
        if !self.zero() {
            return Err(error(Kernel::EmptySlot));
        }
        Arch::write_frames(self.phys + offset, bytes);
        Ok(())
    }

    /// How many pages it has.
    pub fn pages(&self) -> u64 {
        self.pages
    }

    /// Maps `pages` of its pages from page `offset` into `space` at
    /// `start`.
    pub fn map_into(
        frame: &FrameRef,
        space: &SpaceRef,
        start: u64,
        offset: u64,
        pages: u64,
        access: UserAccess,
    ) -> Result<()> {
        if offset.checked_add(pages).is_none_or(|end| end > frame.pages) {
            return Err(error(Kernel::OutOfRange));
        }
        // Its old contents are never mapped.
        if !frame.zero() {
            return Err(error(Kernel::EmptySlot));
        }
        // Held across the mapping, so that `close` waits for it and then
        // finds the space in the list.
        let mut spaces = frame.spaces.lock();
        if frame.closed.load(Ordering::Acquire) {
            return Err(error(Kernel::EmptySlot));
        }
        if !spaces.iter().any(|weak| core::ptr::eq(weak.as_ptr(), Arc::as_ptr(space))) {
            spaces.retain(|weak| weak.strong_count() > 0);
            spaces.try_reserve(1).map_err(|_| error(Kernel::NoMemory))?;
            let _ = spaces.push_within_capacity(Arc::downgrade(space));
        }
        space.map(start, pages, &Backing::Frame(frame.clone()), offset, access)
    }

    /// Its last capability is gone: stops zeroing it, then unmaps it from
    /// every address space. Called with the capability store's locks held,
    /// before its memory can go back to be retyped again.
    pub fn close(frame: &FrameRef) {
        // A step of zeroing under way ends first, and none starts after:
        // nothing writes to the memory once it has gone back.
        {
            let _step = frame.zeroing.lock();
            frame.closed.store(true, Ordering::Release);
        }
        let spaces = {
            // A mapping under way when the frame closed has added its
            // space to the list by the time this lock is taken.
            let mut spaces = frame.spaces.lock();
            core::mem::replace(&mut *spaces, Vec::new_in(kmalloc()))
        };
        let backing = Backing::Frame(frame.clone());
        for space in spaces.iter().filter_map(Weak::upgrade) {
            space.unmap_backing(&backing);
        }
    }
}

impl Drop for FrameObject {
    fn drop(&mut self) {
        if self.owned {
            // A page the allocator gave and nothing else holds: freeing it
            // fails only for a page it never gave.
            let _ = FRAMES.free(self.phys, 0, Owner::Kernel);
        }
    }
}

/// The access a set of rights asks for: read is needed, write and execute
/// never together.
pub fn access_of(rights: AbiRights) -> Option<UserAccess> {
    let (read, write, execute) = (
        rights.contains(AbiRights::READ),
        rights.contains(AbiRights::WRITE),
        rights.contains(AbiRights::EXECUTE),
    );
    if !read
        || rights.bits() & !(AbiRights::READ.0 | AbiRights::WRITE.0 | AbiRights::EXECUTE.0) != 0
    {
        return None;
    }
    match (write, execute) {
        (false, false) => Some(UserAccess::Read),
        (true, false) => Some(UserAccess::ReadWrite),
        (false, true) => Some(UserAccess::ReadExecute),
        (true, true) => None,
    }
}

/// The rights a mapping's access amounts to.
pub fn rights_of(access: UserAccess) -> AbiRights {
    match access {
        UserAccess::Read => AbiRights::READ,
        UserAccess::ReadWrite => AbiRights::READ.union(AbiRights::WRITE),
        UserAccess::ReadExecute => AbiRights::READ.union(AbiRights::EXECUTE),
        UserAccess::ReadWriteExecute => {
            AbiRights::READ.union(AbiRights::WRITE).union(AbiRights::EXECUTE)
        }
    }
}

/// The store's rights for the ABI's.
pub fn cap_rights(rights: AbiRights) -> radix_cap::Rights {
    // The two sets are the same bits (decoding refuses any other), so the
    // cast keeps every right.
    const { assert!(AbiRights::ALL.bits() == radix_cap::Rights::ALL.bits() as u64) };
    radix_cap::Rights::from_bits_truncate(rights.bits() as u16)
}

/// Makes the frame object for a frame the store is retyping, from its
/// extent's first page frame and pages, and records it in `kept`, the
/// store's place for it. Called before its capability is placed
/// (`Tree::retype`'s `record`, with the tree's and the spaces' locks
/// held), so the object is recorded before any capability to it can be
/// used; it is zeroed later ([`FrameObject::zero`]), and returned for
/// that.
pub fn frame_made(
    kept: &mut Option<super::objects::Recorded>,
    base: u64,
    pages: u64,
) -> core::result::Result<FrameRef, CapError> {
    let frame = FrameObject::new(base * PAGE_SIZE, pages).ok_or(CapError::NoMemory)?;
    let mut object = Some(super::objects::Object::Frame(frame.clone()));
    super::objects::record(kept, &mut object, None)?;
    Ok(frame)
}
