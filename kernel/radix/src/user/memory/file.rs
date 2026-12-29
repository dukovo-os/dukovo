// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared mappings of files (`MAP_SHARED`, ADR 1420).
//!
//! A region that maps a file shared shows the pages of the file's cache
//! themselves, which every `read`, `write` and other mapping of the file
//! uses too. Its pages are the cache's, not the space's: they are charged
//! to no domain, never swapped out, and may be taken away at any time, to
//! come back with the next fault. The cache decides when an entry is made,
//! loses write access or goes ([`radix_vfs::cache::windows`]); this module
//! is the page tables' side of it.
//!
//! What the regions of one mapping share is a [`SharedFile`]: the file, and
//! leave to write it. Each run of addresses that shows it is a
//! [`FileWindow`] in the file's list, held by the regions that lie in it
//! ([`WindowHold`]): `munmap` and `mprotect` split a region into pieces that
//! share the window ([`FileMap::piece`]), while a region at another place or
//! in another space needs one of its own ([`FileMap::another`]). So a
//! [`FileMap`] cannot be cloned: whoever puts one somewhere says which of
//! the two it is.
//!
//! A page is writable in the page tables only once the cache has marked it
//! dirty, so the first store to a clean page faults, as does the first
//! after each write-back (ADR 1421). Such a fault does what a `write` does
//! first, which may wait for the disk, with no lock of the space held
//! ([`SpaceObject::resolve_file`]).

use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

use alloc::sync::Arc;

use radix_abi::address_space::PAGE_SIZE;
use radix_abi::errors::Kernel;
use radix_hal::{PageEdit, Scanned, UserAccess, UserMode};
use radix_mm::Kmalloc;
use radix_vfs::Error;
use radix_vfs::cache::{Ask, Entries, FrameOf, MapFile, Mapped, Place, Room, Window};
use radix_vfs::mount::Location;
use radix_vfs::writes::Writer;

use super::{
    AROUND, Backing, Fault, Placement, Region, SpaceObject, first_after, has_offsets, insert,
    kmalloc, reserve_region, user_pages,
};
use crate::Arch;
use crate::fs::{FileObject, MapName, writeback};
use crate::user::{Result, error};

/// How often a fault lets go of its space's regions to wait for the file's
/// cache or the disk before it waits with them locked: enough for any
/// writer or write-back to be done, and an end to it where memory is so
/// short that a page goes again before it is mapped.
const ROUNDS: u32 = 8;

/// The file a shared mapping shows, which its regions share with those of
/// the spaces forked from its own.
pub struct SharedFile {
    /// Where it is, which keeps its mount in use.
    at: Location,
    /// Whether the file was opened to write, so that the mapping may be
    /// made writable.
    may_write: bool,
    /// Its leave to write the file, if the filesystem counts writers: no
    /// program shares the file's pages as its code while a mapping may
    /// change them (ADR 0658).
    _writer: Option<Writer>,
    /// Whether it was opened through a capability with a user map, whose
    /// changes take the file's privileges away.
    through_map: bool,
    /// The number of its node.
    pub(super) number: u64,
    /// The path that it was opened by.
    pub(super) name: Option<MapName>,
}

/// A shared mapping's file, shared.
pub type SharedFileRef = Arc<SharedFile, Kmalloc>;

impl SharedFile {
    /// What a mapping of the open file `file` shows; `may_write` if its
    /// capability gives leave to write. `None` if its filesystem has no
    /// page cache that programs can map.
    pub fn of(file: &FileObject, may_write: bool) -> Result<Option<SharedFileRef>> {
        if file.at.node.map_file().is_none() {
            return Ok(None);
        }
        let shared = SharedFile {
            at: file.at.clone(),
            may_write,
            _writer: if may_write { file.another_writer() } else { None },
            through_map: file.name.map.is_some(),
            number: file.at.node.stat_kept().id,
            // With no memory for its path, it has none.
            name: Arc::try_new_in(file.opened, kmalloc()).ok(),
        };
        Arc::try_new_in(shared, kmalloc()).map(Some).map_err(|_| error(Kernel::NoMemory))
    }

    /// Whether it has no name left.
    pub(super) fn deleted(&self) -> bool {
        self.at.node.stat_kept().links == 0
    }

    /// Its pages in memory, which it had when it was mapped.
    fn pages(&self) -> Option<MapFile<'_>> {
        self.at.node.map_file()
    }

    /// What a `write` does before it changes the file, for a store to a
    /// page that is clean; returns room for the page to change, if there
    /// is. It may wait for the disk: the caller holds no lock of its space.
    fn before_store<'f>(&self, pages: MapFile<'f>) -> radix_vfs::Result<Room<'f>> {
        self.at.writable()?;
        self.at.contents_change(self.through_map)?;
        writeback::throttle();
        pages.node.may_change()?;
        Ok(pages.room())
    }
}

/// The addresses of one space that show a run of a file's pages. A part of
/// them may have become something else's, while the rest is still mapped:
/// an entry is this window's only if it points at the cache's frame for
/// its page.
struct FileWindow {
    /// The page tables, kept while the window is in the file's list.
    space: <Arch as UserMode>::Space,
    /// The address of page `first` of the file. How far it goes on from
    /// there the file's list knows.
    start: u64,
    first: u64,
    /// The space's count of entries that point at files' pages.
    entries: Arc<AtomicU64, Kmalloc>,
}

impl FileWindow {
    /// The addresses of `pages`, some of those it shows.
    fn addresses(&self, pages: &Range<u64>) -> Range<u64> {
        let at = |index: u64| self.start + (index - self.first) * PAGE_SIZE;
        at(pages.start)..at(pages.end)
    }

    /// Whether the entry at `virt`, which points at `phys`, is that of a
    /// page of the file which `frame` is about. A large page that starts
    /// before the window's first address is none.
    fn shows(&self, virt: u64, phys: u64, frame: FrameOf<'_>) -> bool {
        virt.checked_sub(self.start)
            .is_some_and(|at| frame(self.first + at / PAGE_SIZE) == Some(phys))
    }

    /// Does `edit` with each entry of `pages` that shows its page. No CPU
    /// uses what an entry was once it returns, as the walk shoots its
    /// changes down before it lets go of the page tables.
    fn edit(&self, pages: &Range<u64>, frame: FrameOf<'_>, edit: impl Fn(UserAccess) -> PageEdit) {
        let mut cleared = 0;
        let Range { start, end } = self.addresses(pages);
        Arch::edit_pages(
            &self.space,
            start,
            end,
            &mut |virt, phys, access| match access {
                Some(access) if self.shows(virt, phys, frame) => edit(access),
                _ => PageEdit::Keep,
            },
            &mut |_| cleared += 1,
        );
        self.entries.fetch_sub(cleared, Ordering::Relaxed);
    }
}

impl Window for FileWindow {
    fn protect(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        self.edit(&pages, frame, |access| {
            if access.writes() {
                PageEdit::Set(Some(access.without_write()))
            } else {
                PageEdit::Keep
            }
        });
    }

    fn unmap(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        self.edit(&pages, frame, |_| PageEdit::Clear);
    }

    fn used(&self, pages: Range<u64>, frame: FrameOf<'_>) -> u64 {
        let mut bits = 0;
        let Range { start, end } = self.addresses(&pages);
        Arch::scan(&self.space, start, end, true, &mut |virt, scanned| {
            if let Scanned::Frame { phys, used: true } = scanned
                && self.shows(virt, phys, frame)
            {
                bits |= 1 << ((virt - start) / PAGE_SIZE);
            }
            true
        });
        bits
    }
}

/// Keeps a window in its file's list while a region lies in it, and takes
/// it off the list with the last.
struct WindowHold {
    file: SharedFileRef,
    window: Arc<FileWindow, Kmalloc>,
    /// Its place in the list.
    place: Place,
}

impl Drop for WindowHold {
    fn drop(&mut self) {
        if let Some(pages) = self.file.pages() {
            pages.cache.windows().remove(self.place);
        }
    }
}

/// A region's view of a file: what it shows, and what the program may do
/// with it. Page `n` of the region is the file's page at the region's
/// offset plus `n`.
pub struct FileMap {
    hold: Arc<WindowHold, Kmalloc>,
    /// None (`PROT_NONE`) keeps its pages out of reach.
    pub(super) access: Option<UserAccess>,
}

impl FileMap {
    /// A view of the `pages` pages of `file` from `first`, at `start` in
    /// `space`, whose regions are locked, in a window of its own.
    fn new(
        file: SharedFileRef,
        space: &SpaceObject,
        start: u64,
        first: u64,
        pages: u64,
        access: Option<UserAccess>,
    ) -> Result<FileMap> {
        let no_memory = |_| error(Kernel::NoMemory);
        let window = FileWindow {
            space: space.arch.clone(),
            start,
            first,
            entries: space.count_file_entries()?,
        };
        let window = Arc::try_new_in(window, kmalloc()).map_err(no_memory)?;
        let cached = file.pages().ok_or(Kernel::NotSupported.status(0))?;
        let place = cached.cache.windows().add(window.clone(), first..first + pages);
        let place = place.map_err(|_| error(Kernel::NoMemory))?;
        // Takes the window off the list if there is no memory to share it.
        let hold = WindowHold { file, window, place };
        Ok(FileMap { hold: Arc::try_new_in(hold, kmalloc()).map_err(no_memory)?, access })
    }

    /// The same view, for a piece of its region where the region is.
    pub(super) fn piece(&self) -> FileMap {
        FileMap { hold: self.hold.clone(), access: self.access }
    }

    /// A view of `pages` pages of its file from `first` at another place,
    /// `start` in `space`, whose regions are locked.
    pub(super) fn another(
        &self,
        space: &SpaceObject,
        start: u64,
        first: u64,
        pages: u64,
    ) -> Result<FileMap> {
        FileMap::new(self.hold.file.clone(), space, start, first, pages, self.access)
    }

    /// Has its window show the file as far as page `end`, before its
    /// region, whose space's regions are locked, grows that far. Another
    /// piece of the window may lie further on already.
    pub(super) fn grow(&self, end: u64) {
        if let Some(pages) = self.hold.file.pages() {
            pages.cache.windows().grow(self.hold.place, end);
        }
    }

    /// The file it shows.
    pub(super) fn file(&self) -> &SharedFileRef {
        &self.hold.file
    }

    /// Whether the program may make it writable.
    pub(super) fn may_write(&self) -> bool {
        self.hold.file.may_write
    }

    /// What names a futex word in the file: its cache, which every view of
    /// the file shares.
    pub(super) fn futex_owner(&self) -> Option<usize> {
        self.hold.file.pages().map(|pages| core::ptr::from_ref(pages.cache) as usize)
    }
}

/// The page tables of the space a fault is in, where `region` shows the
/// file, with the space's regions locked.
struct RegionEntries<'a> {
    space: &'a SpaceObject,
    region: &'a Region,
    /// The region's view of the file.
    map: &'a FileMap,
    /// What the program may do there.
    access: UserAccess,
}

impl RegionEntries<'_> {
    /// The address of page `index` of the file, one the region shows.
    fn address(&self, index: u64) -> u64 {
        self.region.start + (index - self.region.offset) * PAGE_SIZE
    }

    /// The page of the file at `address`, one of the region's.
    fn index(&self, address: u64) -> u64 {
        self.region.offset + (address - self.region.start) / PAGE_SIZE
    }

    /// Has the cache map the page at `page`; `room` is the page's for a
    /// store. A load maps the pages around it too that are in memory,
    /// those of the aligned run of [`AROUND`] pages that holds it, within
    /// the region (ADR 0799).
    fn map(
        &mut self,
        pages: MapFile<'_>,
        page: u64,
        wait: bool,
        room: Option<&mut Room<'_>>,
    ) -> Mapped {
        // The cache's pages are charged to no one; the page tables made for
        // them are, by the fault that comes next.
        if self.space.charge(0).is_err() {
            return Mapped::Failed(Error::NoMemory);
        }
        let run = page & !(AROUND * PAGE_SIZE - 1);
        let start = run.max(self.region.start);
        let end = (run + AROUND * PAGE_SIZE).min(self.region.end());
        let around = self.index(start)..self.index(end - PAGE_SIZE) + 1;
        let ask = Ask { index: self.index(page), write: room.is_some(), around, wait };
        pages.map(&ask, room, self)
    }

    /// Counts `made` more entries of files' pages in the space.
    fn count(&self, made: u64) {
        self.map.hold.window.entries.fetch_add(made, Ordering::Relaxed);
    }
}

impl Entries for RegionEntries<'_> {
    fn read(&mut self, first: u64, frames: &[u64], found: u64) -> u64 {
        let access = self.access.without_write();
        let mapped = Arch::fill_pages(&self.space.arch, self.address(first), frames, found, access);
        self.count(mapped.count_ones().into());
        mapped
    }

    fn write(&mut self, index: u64, phys: u64) -> bool {
        let at = self.address(index);
        // Looked up here, as the cache could take the entry away until it
        // was locked.
        let there = Arch::query_page(&self.space.arch, at).is_some();
        // It replaces nothing but an entry of the same page without write
        // access, which another CPU may go on using until it faults.
        let written = Arch::set_entry(&self.space.arch, at, phys, Some(self.access), true).is_ok();
        self.count(u64::from(written && !there));
        written
    }
}

/// How a page of a file at a fault stands ([`SpaceObject::look`]).
enum Looked<'r> {
    /// The fault is over, as this says.
    Ends(Fault),
    /// The page has to be mapped, or mapped to be written.
    Maps(RegionEntries<'r>),
}

/// What a fault that failed with `err` is.
fn fault_of(err: Error) -> Fault {
    if err == Error::NoMemory { Fault::NoMemory } else { Fault::Io }
}

impl SpaceObject {
    /// Maps `pages` pages of `file` from its page `first`, shared, placed
    /// as `placement` says, and returns where they went. With no leave to
    /// write the file, `access` must not give any.
    pub fn map_shared_file(
        &self,
        file: SharedFileRef,
        first: u64,
        pages: u64,
        access: Option<UserAccess>,
        placement: Placement,
    ) -> Result<u64> {
        if !has_offsets(first, pages) {
            return Err(Kernel::InvalidArgument.status(5));
        }
        let mut regions = self.regions.lock();
        self.check_new_code(access)?;
        let start = self.place(&mut regions, pages, placement)?;
        reserve_region(&mut regions)?;
        let map = FileMap::new(file, self, start, first, pages, access)?;
        insert(&mut regions, Region { start, pages, backing: Backing::File(map), offset: first });
        // Before the address is known, so that a futex there is named by
        // the file.
        self.may_share.store(true, Ordering::Release);
        Ok(start)
    }

    /// How the page at `page` stands for an access: by a write or an
    /// instruction fetch or neither. `None` where no file is mapped shared.
    fn look<'r>(
        &'r self,
        regions: &'r [Region],
        page: u64,
        write: bool,
        execute: bool,
    ) -> Option<Looked<'r>> {
        let region = regions.get(first_after(regions, page)).filter(|r| r.start <= page)?;
        let Backing::File(map) = &region.backing else { return None };
        let Some(access) = map
            .access
            .filter(|access| (!write || access.writes()) && (!execute || access.executes()))
        else {
            return Some(Looked::Ends(Fault::Refused));
        };
        if Arch::query_page(&self.arch, page).is_some_and(|(_, now)| !write || now.writes()) {
            // Another thread mapped it meanwhile.
            return Some(Looked::Ends(Fault::Resolved));
        }
        Some(Looked::Maps(RegionEntries { space: self, region, map, access }))
    }

    /// Maps the page at `page`, where the space shows a file, for a load or
    /// a fetch, if the cache has it and nobody uses the cache:
    /// [`Fault::Later`] otherwise, and for a store, which
    /// [`resolve_file`](Self::resolve_file) makes ready first.
    pub(super) fn map_cached(
        &self,
        regions: &[Region],
        page: u64,
        write: bool,
        execute: bool,
    ) -> Fault {
        match self.look(regions, page, write, execute) {
            None => Fault::Refused,
            Some(Looked::Ends(fault)) => fault,
            Some(Looked::Maps(_)) if write => Fault::Later,
            Some(Looked::Maps(mut entries)) => {
                let Some(pages) = entries.map.file().pages() else { return Fault::Io };
                match entries.map(pages, page, false, None) {
                    Mapped::Done { .. } => Fault::Resolved,
                    Mapped::Later => Fault::Later,
                    Mapped::Past => Fault::Io,
                    Mapped::Failed(err) => fault_of(err),
                }
            }
        }
    }

    /// Resolves a fault at page `page`, where the space shows a file, that
    /// has to wait: for the page to be read, for whoever uses the file's
    /// cache, or for a store to be let into the file. It waits with the
    /// regions unlocked, so that the program's other threads go on, looks
    /// at them again after, and waits with them locked in the end only if
    /// the page was gone again each time.
    pub(super) fn resolve_file(&self, page: u64, write: bool, execute: bool) -> Fault {
        let (file, index) = {
            let regions = self.regions.lock();
            match self.look(&regions, page, write, execute) {
                // Something else is there by now: the access is tried again.
                None => return Fault::Resolved,
                Some(Looked::Ends(fault)) => return fault,
                Some(Looked::Maps(at)) => (at.map.file().clone(), at.index(page)),
            }
        };
        let Some(pages) = file.pages() else { return Fault::Io };
        let mut room = None;
        if write {
            match file.before_store(pages) {
                Ok(taken) => room = Some(taken),
                Err(err) => return fault_of(err),
            }
        }
        for round in 0..=ROUNDS {
            let mapped = {
                let regions = self.regions.lock();
                match self.look(&regions, page, write, execute) {
                    Some(Looked::Ends(fault)) => return fault,
                    Some(Looked::Maps(mut entries))
                        if Arc::ptr_eq(entries.map.file(), &file)
                            && entries.index(page) == index =>
                    {
                        entries.map(pages, page, round == ROUNDS, room.as_mut())
                    }
                    _ => return Fault::Resolved,
                }
            };
            match mapped {
                Mapped::Done { dirtied } => {
                    if dirtied {
                        // It may wait for the domain's share of the disk.
                        radix_vfs::dirtied(1);
                    }
                    return Fault::Resolved;
                }
                Mapped::Past => return Fault::Io,
                Mapped::Failed(err) => return fault_of(err),
                Mapped::Later => {
                    writeback::keep_memory_free();
                    match pages.fetch(index) {
                        Ok(true) => _ = self.file_faults.fetch_add(1, Ordering::Relaxed),
                        Ok(false) => {}
                        Err(err) => return fault_of(err),
                    }
                }
            }
        }
        // The last round waits and so never puts it off.
        Fault::Io
    }

    /// Has the files mapped shared in the `pages` pages from `start` written
    /// back, with all else that changed in them, for `msync`: with `wait`
    /// they are durable when it returns, and without it nothing is done, as
    /// their filesystems write them back in time. A page that nothing maps
    /// is not_mapped, once the files are written.
    pub fn sync(&self, start: u64, pages: u64, wait: bool) -> Result<()> {
        let end = user_pages(start, pages).ok_or(error(Kernel::NotMapped))?;
        let (mut at, mut is_mapped) = (start, true);
        let mut written: Option<SharedFileRef> = None;
        while at < end {
            let file = {
                let regions = self.regions.lock();
                let next = regions.get(first_after(&regions, at)).filter(|r| r.start < end);
                is_mapped &= next.is_some_and(|region| region.start <= at);
                let Some(region) = next else { break };
                at = region.end();
                match &region.backing {
                    Backing::File(map) if wait => Some(map.file().clone()),
                    _ => None,
                }
            };
            // Other threads fault and map meanwhile, however long the disk
            // takes. Mappings of one file mostly lie side by side.
            if let Some(file) = file
                && written.as_ref().is_none_or(|last| !Arc::ptr_eq(last, &file))
            {
                file.at.node.sync().map_err(crate::fs::status)?;
                written = Some(file);
            }
        }
        if is_mapped { Ok(()) } else { Err(error(Kernel::NotMapped)) }
    }

    /// Gives the pages of files from `start` to `end`, in a region that
    /// shows one, `access`: none takes their entries away. An entry gets no
    /// write access that it did not have: that comes with the next store, as
    /// the cache has to know of it.
    pub(super) fn protect_file(&self, start: u64, end: u64, access: Option<UserAccess>) {
        let Some(access) = access else { return self.unmap_file(start, end) };
        let mut decide = |_, _, old: Option<UserAccess>| {
            let writes = old.is_some_and(UserAccess::writes);
            PageEdit::Set(Some(if writes { access } else { access.without_write() }))
        };
        Arch::edit_pages(&self.arch, start, end, &mut decide, &mut |_| {});
    }

    /// Takes away the entries from `start` to `end`, in a region that shows
    /// a file: its pages stay in the cache.
    pub(super) fn unmap_file(&self, start: u64, end: u64) {
        let mut cleared = 0;
        // Never by `Arch::unmap_page`, which lets go of the page tables
        // before it shoots the entry down: a write-back that found no
        // entry meanwhile would take a page that a CPU still stores to for
        // one that nobody does.
        Arch::edit_pages(&self.arch, start, end, &mut |_, _, _| PageEdit::Clear, &mut |_| {
            cleared += 1;
        });
        self.uncount_file_entries(cleared);
    }

    /// The count of the space's entries that point at files' pages, made
    /// with its first window. Its regions are locked.
    fn count_file_entries(&self) -> Result<Arc<AtomicU64, Kmalloc>> {
        if let Some(entries) = self.file_entries.get() {
            return Ok(entries.clone());
        }
        let entries =
            Arc::try_new_in(AtomicU64::new(0), kmalloc()).map_err(|_| error(Kernel::NoMemory))?;
        let _ = self.file_entries.set(entries.clone());
        Ok(entries)
    }

    /// Counts `cleared` entries of files' pages less.
    pub(super) fn uncount_file_entries(&self, cleared: u64) {
        if let Some(entries) = self.file_entries.get() {
            entries.fetch_sub(cleared, Ordering::Relaxed);
        }
    }

    /// How many pages of files it has in its page tables.
    pub(super) fn file_pages(&self) -> u64 {
        self.file_entries.get().map_or(0, |entries| entries.load(Ordering::Relaxed))
    }
}
