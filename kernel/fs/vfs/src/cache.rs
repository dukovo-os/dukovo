// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page cache of a file's data.
//!
//! A [`FileCache`] holds a file's size and the pages of its data that are
//! in memory, indexed by page number in a radix tree
//! ([`radix_block::pagemap`]). Reads copy from the pages to the caller,
//! fetching missing pages from the disk first; writes copy from the
//! caller into the pages and mark them dirty, and [`FileCache::sync`]
//! writes dirty pages back. Each copy goes straight between the caller's
//! memory and the page (one copy, as Linux's `read` makes), and the disk
//! moves pages by DMA, so data is never copied twice.
//!
//! What lies below is the file's [`Backing`]: the filesystem's view of
//! where its data lives on the disk. tmpfs has no disk: its pages are the
//! only copy, a page never written is a hole that reads as zeros and
//! holds no memory, and nothing is written back. A disk filesystem reads
//! and writes pages through its backing, which also allocates space when
//! the file grows and frees it when it shrinks.
//!
//! When a file grows past its end, the bytes between the old end and the
//! new data must read as zeros, though the disk may hold anything there:
//! the cache zeroes them in the pages it holds and has the backing zero
//! the rest on the disk ([`Backing::zero`]). Appending, the common case,
//! leaves no gap, so it costs nothing.
//!
//! One lock guards a file's pages and size. It is held while the disk
//! works, so a file's I/O is one request at a time (enough for Phase 7).
//! Reclaim passes over a cache that is held, and leaves word of how many
//! pages it came for ([`FileCache::shrink`]): whoever holds the cache
//! drops them before the next request to the disk.
//!
//! The lock order is a file's cache, then its filesystem's own locks,
//! which the backing takes. A page fault on a program's mapping of a file
//! holds the address space's lock and reads the file, taking this one,
//! so a copy to or from a program's memory under this lock never waits
//! for a page to be made: it stops, the lock is let go while the pages
//! are made ([`Out::fault_in`]), and it goes on where it stopped, as
//! Linux's `generic_perform_write` does. Writes and size changes also
//! hold a second lock, which faults never take, for the whole call, so
//! that one stopped partway is still not split by another write or cut:
//! an `O_APPEND` write stays in one piece.
//!
//! Programs may have pages of the cache in their page tables
//! ([`windows`]). The lock decides what happens to such a page as well:
//! none is written back while a program can store to it, and none goes
//! while a program can see it.

#[cfg(any(test, feature = "host"))]
pub mod fake;
pub mod windows;

use core::sync::atomic::{AtomicUsize, Ordering};

use radix_block::mem::CachePage;
use radix_block::pagemap::PageMap;
use radix_block::{PAGE_SIZE, Page, Wanted};
use radix_sync::{Mutex, MutexGuard};

pub use self::windows::{
    AROUND, Ask, Entries, FrameOf, MapFile, MapNode, Mapped, Place, Room, Window, Windows,
};
use crate::{APPEND, Error, Holding, In, Out, Result, mem};

const PAGE: u64 = PAGE_SIZE as u64;

/// The pages of files on disks that wait in their page caches to be
/// written back, over every file ([`dirty_pages`]).
static DIRTY: AtomicUsize = AtomicUsize::new(0);

/// How many pages of files on disks wait in the page cache to be written
/// back, over every file: the part of [`crate::unwritten::pages`], which the
/// kernel holds writers to, that is the contents of files. Pages of
/// files with no disk, such as tmpfs's, are not counted: they have
/// nowhere to go.
pub fn dirty_pages() -> usize {
    DIRTY.load(Ordering::Relaxed)
}

/// The most pages [`FileCache::sync`] hands its backing in one write,
/// unless it asks for more ([`Backing::write_run_pages`]): 256 KiB, two of
/// the extents Btrfs compresses, which it compresses at once on two CPUs
/// (ADR 0134).
pub const WRITE_RUN: usize = 64;

/// The most pages [`FileCache::sync`] hands a backing that asks for more
/// than [`WRITE_RUN`]: 1 MiB, eight of Btrfs's compressed extents, which it
/// compresses two by two while the two before are written (ADR 0291).
pub const WRITE_RUN_MAX: usize = 256;

/// The fewest pages a read that misses asks its backing for beyond those
/// it copies, when it goes on from where the cached pages end or starts
/// at the file's start, at first: 128 KiB, Linux's default
/// `read_ahead_kb`. The kernel setting `disk.read_ahead_kib` changes it
/// ([`set_read_ahead`], ADR 0476).
pub const READ_AHEAD: usize = 32;

/// The read-ahead in pages: [`READ_AHEAD`] until it is set.
static READ_AHEAD_PAGES: AtomicUsize = AtomicUsize::new(READ_AHEAD);

/// The fewest pages a read that misses asks for beyond those it copies,
/// when it goes on from cached pages or starts the file.
pub fn read_ahead() -> usize {
    READ_AHEAD_PAGES.load(Ordering::Relaxed)
}

/// Sets the read-ahead to `pages`, at most [`READ_RUN`], for the reads
/// from then on.
pub fn set_read_ahead(pages: usize) {
    READ_AHEAD_PAGES.store(pages.min(READ_RUN), Ordering::Relaxed);
}

/// The most pages one read that misses asks its backing for: 1 MiB.
pub const READ_RUN: usize = 256;

/// The clean pages that whoever holds a cache has go from it at once when
/// no page is free: 1 MiB.
const GIVE_BACK: usize = 256;

/// The most of a program's memory made at once when a copy finds a page
/// missing: the pages it will copy next, so a large read into new memory
/// lets go of the lock once for each 64 KiB rather than for each page.
const FAULT_IN_MAX: usize = 16 * PAGE_SIZE;

/// Where a file's data lives below its cache.
pub trait Backing {
    /// Whether the data has a home on a disk. Without one (tmpfs), the
    /// cache's pages are the data: missing pages are holes, and pages are
    /// never written back or dropped.
    fn persistent(&self) -> bool;

    /// Reads the first `len` bytes of page `index` of the file into
    /// `page`, whose other bytes are zero.
    fn read_page(&self, _index: u64, _page: &mut Page, _len: usize) -> Result<()> {
        Ok(())
    }

    /// Reads page `index` as [`Backing::read_page`] does. A backing that
    /// reads more of the file on the way (Btrfs uncompresses a whole
    /// extent to read a page of it) offers those pages to `more`, by
    /// index, with their bytes; the cache keeps each one it lacks, so that
    /// the work is not done again for them, as Linux adds a compressed
    /// extent's other pages to its cache. `more` returns false once it
    /// takes no more.
    fn read_pages(
        &self,
        index: u64,
        page: &mut Page,
        len: usize,
        more: &mut dyn FnMut(u64, &[u8]) -> bool,
    ) -> Result<()> {
        let _ = more;
        self.read_page(index, page, len)
    }

    /// Reads the file's pages from `index` on into `pages`, one page each,
    /// in the file of `size` bytes, which the pages do not pass: as many
    /// as the backing reads at once (one extent's, one request to the
    /// disk). Returns how many it filled, at least one; their bytes past
    /// the file's end are zero. Pages past the run that it reads on the
    /// way go to `more`, as in [`Backing::read_pages`]. A run that fails
    /// is asked for again, shorter, as one page of it may be why. By
    /// default, the first page alone.
    fn read_run(
        &self,
        index: u64,
        pages: &mut [CachePage],
        size: u64,
        more: &mut dyn FnMut(u64, &[u8]) -> bool,
    ) -> Result<usize> {
        let Some(page) = pages.first_mut() else { return Err(Error::Io) };
        self.read_pages(index, page, page_len(index, size), more)?;
        Ok(1)
    }

    /// The most pages [`Backing::read_run`] fills at once: one, unless it
    /// does better. The page cache reads ahead only for a backing that
    /// reads more.
    fn run_pages(&self) -> usize {
        1
    }

    /// The most pages [`FileCache::sync`] hands [`Backing::write_pages`] at
    /// once: [`WRITE_RUN`], unless it does better with more, up to
    /// [`WRITE_RUN_MAX`].
    fn write_run_pages(&self) -> usize {
        WRITE_RUN
    }

    /// Writes the first `len` bytes of page `index` to the disk.
    fn write_page(&self, _index: u64, _page: &Page, _len: usize) -> Result<()> {
        Ok(())
    }

    /// Writes `pages`, the file's pages from `index` on, to the disk: all
    /// of each but the last, and the first `len` bytes of that. A backing
    /// that places each write anew (Btrfs, which copies on write) puts
    /// them in one extent; by default each is a [`Backing::write_page`].
    fn write_pages(&self, index: u64, pages: &[&Page], len: usize) -> Result<()> {
        let last = pages.len().saturating_sub(1);
        for (i, page) in pages.iter().enumerate() {
            let n = if i == last { len } else { PAGE_SIZE };
            self.write_page(index + i as u64, page, n)?;
        }
        Ok(())
    }

    /// Makes room for the file to be `size` bytes, before it grows.
    fn reserve(&self, size: u64) -> Result<()>;

    /// Makes room on the disk for `pages` clean pages about to change, as
    /// a filesystem that writes every change to a new place (Btrfs) must;
    /// by default there is nothing to do. Fails with [`Error::NoSpace`]
    /// when there is none, so that the write fails as on Linux, not the
    /// write-back after it. Without a disk, a page the cache holds has
    /// changed and is never written back, so this is called once for each
    /// page as the cache makes it, and [`Backing::release_pages`] as it
    /// goes: tmpfs charges its limit so.
    fn reserve_pages(&self, _pages: usize) -> Result<()> {
        Ok(())
    }

    /// Gives back the room [`Backing::reserve_pages`] made for `pages`
    /// pages, which were written back or dropped.
    fn release_pages(&self, _pages: usize) {}

    /// Sets the file's bytes from `from` to `to` (both multiples of the
    /// page size) to zero on the disk.
    fn zero(&self, _from: u64, _to: u64) -> Result<()> {
        Ok(())
    }

    /// The file is now `size` bytes: frees the room past it.
    fn truncate(&self, size: u64) -> Result<()>;

    /// The largest size the file may have.
    fn max_size(&self) -> u64 {
        u64::MAX / 2
    }
}

struct Slot {
    page: CachePage,
    dirty: bool,
    /// A program may have an entry for it. It may say so when none has one
    /// any more, never the reverse.
    mapped: bool,
    /// A program may be able to store to it, as `mapped` says it: only
    /// while it is dirty. Its bytes are then not looked at as a slice.
    writable: bool,
}

impl Slot {
    /// A page as the disk has it.
    fn clean(page: CachePage) -> Slot {
        Slot { page, dirty: false, mapped: false, writable: false }
    }
}

struct State {
    pages: PageMap<Slot>,
    size: u64,
    dirty: usize,
    /// The file's pages counted in [`dirty_pages`]: its dirty pages if
    /// it is on a disk, none if not.
    counted: usize,
    /// When the data last changed.
    modified: u64,
}

impl State {
    /// Notes `pages` made dirty, counting them in [`dirty_pages`] if the
    /// file is on a disk.
    fn dirtied(&mut self, pages: usize, backing: &dyn Backing) {
        self.dirty += pages;
        if backing.persistent() {
            self.counted += pages;
            DIRTY.fetch_add(pages, Ordering::Relaxed);
        }
    }

    /// Notes `pages` made clean, or gone while dirty.
    fn cleaned(&mut self, pages: usize) {
        self.dirty -= pages;
        uncount(&mut self.counted, pages);
    }

    /// Writes back the first dirty pages from page `from` on, up to `most`
    /// next to each other; returns the page after them, and how that went.
    /// `None` if none is dirty.
    fn write_run(
        &mut self,
        from: u64,
        most: usize,
        backing: &dyn Backing,
        windows: &Windows,
    ) -> Option<(u64, Result<()>)> {
        if self.dirty == 0 {
            return None;
        }
        let State { pages, size, .. } = self;
        let mut found = from;
        let first = loop {
            let (index, slot) = pages.next(found)?;
            found = index;
            if slot.dirty {
                break slot;
            }
            found += 1;
        };
        let mut n = 1;
        let mut writable = first.writable;
        while n < most
            && let Some(slot) = pages.get(found + n as u64).filter(|slot| slot.dirty)
        {
            writable |= slot.writable;
            n += 1;
        }
        // A run longer than the stack holds is listed on the heap, or cut
        // to what the stack holds where that would wait for memory.
        let mut long = None;
        if n > WRITE_RUN {
            long = mem::spare_vec(n).ok();
            if long.is_none() {
                n = WRITE_RUN;
            }
        }
        let run = found..found + n as u64;
        if writable {
            windows::hold_still(pages, run.clone(), *size, windows);
        }
        let Some(first) = pages.get(found) else { return Some((run.end, Ok(()))) };
        let page = |at: u64| pages.get(at).map_or(&*first.page, |slot| &*slot.page);
        let len = page_len(run.end - 1, *size);
        let written = match &mut long {
            Some(list) => run
                .clone()
                .try_for_each(|at| mem::push(list, page(at)).map_err(Error::from))
                .and_then(|()| backing.write_pages(found, list, len)),
            None => {
                let mut list = [&*first.page; WRITE_RUN];
                for (slot, at) in list.iter_mut().zip(run.clone()) {
                    *slot = page(at);
                }
                backing.write_pages(found, &list[..n], len)
            }
        };
        drop(long);
        if written.is_ok() {
            for at in run.clone() {
                if let Some(slot) = pages.get_mut(at) {
                    slot.dirty = false;
                }
            }
            self.cleaned(n);
            backing.release_pages(n);
        }
        Some((run.end, written))
    }
}

/// Takes up to `pages` of a file's `counted` pages out of
/// [`dirty_pages`].
fn uncount(counted: &mut usize, pages: usize) {
    let pages = pages.min(*counted);
    if pages > 0 {
        *counted -= pages;
        DIRTY.fetch_sub(pages, Ordering::Relaxed);
    }
}

/// A file's size and cached pages.
pub struct FileCache {
    state: Mutex<State>,
    /// Held by a write or size change for the whole call, while `state`
    /// may be let go to make a page of the caller's memory.
    writing: Mutex<()>,
    /// Where programs see its pages. Locked after `state`.
    windows: Windows,
    /// The pages that reclaim came for while `state` was held
    /// ([`FileCache::give_wanted`]).
    wanted: AtomicUsize,
}

impl Drop for FileCache {
    /// A cache that goes with pages still dirty, as a file's last link and
    /// handle go before its pages were written, takes them out of
    /// [`dirty_pages`].
    fn drop(&mut self) {
        let state = self.state.get_mut();
        uncount(&mut state.counted, state.dirty);
    }
}

/// How far a copy under the lock got.
enum Copied {
    /// All of it: the bytes read or written in all.
    All(usize),
    /// Up to a page of the caller's memory that is not there yet; this
    /// many bytes are left to copy.
    Missing(usize),
}

/// The bytes of page `index` inside a file of `size` bytes.
pub fn page_len(index: u64, size: u64) -> usize {
    size.saturating_sub(index * PAGE).min(PAGE) as usize
}

impl FileCache {
    /// The cache of a file of `size` bytes, changed at `modified`, with
    /// nothing in memory yet.
    pub fn new(size: u64, modified: u64) -> FileCache {
        FileCache {
            state: Mutex::new(State {
                pages: PageMap::new(),
                size,
                dirty: 0,
                counted: 0,
                modified,
            }),
            writing: Mutex::new(()),
            windows: Windows::new(),
            wanted: AtomicUsize::new(0),
        }
    }

    /// The file's size.
    pub fn size(&self) -> u64 {
        self.state.lock().size
    }

    /// When the file's data last changed.
    pub fn modified(&self) -> u64 {
        self.state.lock().modified
    }

    /// Says the file's data last changed at `modified` (`set_times`).
    pub fn set_modified(&self, modified: u64) {
        self.state.lock().modified = modified;
    }

    /// Runs `f` with the file's size and when its data last changed, which
    /// nothing changes meanwhile but `f`. A filesystem that keeps both in a
    /// record of its own writes them there so, and sets the time in both so:
    /// a write-back that had read the time before would else put it over the
    /// one that was set. `f` is called with the lock that [`Self::sync`]
    /// holds as it writes.
    pub fn with_modified<R>(&self, f: impl FnOnce(u64, &mut u64) -> R) -> R {
        let mut state = self.state.lock();
        let State { size, modified, .. } = &mut *state;
        f(*size, modified)
    }

    /// How many pages it holds.
    pub fn pages(&self) -> usize {
        self.state.lock().pages.len()
    }

    /// The file's size, when its data last changed, and how many pages it
    /// holds, read together under one lock, for `stat`.
    pub fn status(&self) -> (u64, u64, usize) {
        let state = self.state.lock();
        (state.size, state.modified, state.pages.len())
    }

    /// How many pages wait to be written back.
    pub fn dirty_pages(&self) -> usize {
        self.state.lock().dirty
    }

    /// [`Self::dirty_pages`], read without the lock, by the cache's owner
    /// as it goes: any lock may be held then.
    pub fn dirty_pages_mut(&mut self) -> usize {
        self.state.get_mut().dirty
    }

    /// The file's pages counted in [`dirty_pages`], for the tests.
    #[cfg(test)]
    pub(crate) fn counted_pages(&self) -> usize {
        self.state.lock().counted
    }

    /// The frame of page `index`, and whether it is dirty, for the tests.
    #[cfg(test)]
    pub(crate) fn frame_of(&self, index: u64) -> Option<(u64, bool)> {
        self.state.lock().pages.get(index).map(|slot| (slot.page.phys(), slot.dirty))
    }

    /// Whether some pages wait to be written back.
    pub fn is_dirty(&self) -> bool {
        self.state.lock().dirty > 0
    }

    /// Reads from `offset` into `out`; returns the bytes read.
    pub fn read(&self, offset: u64, out: &mut dyn Out, backing: &dyn Backing) -> Result<usize> {
        let mut done = 0;
        // A page is read after each wait for memory, however much others
        // take meanwhile.
        let mut may_wait = true;
        loop {
            match self.read_from(offset, out, backing, &mut done, &mut may_wait)? {
                Some(Copied::All(read)) => return Ok(read),
                Some(Copied::Missing(left)) => out.fault_in(done, left.min(FAULT_IN_MAX))?,
                // The cache is free, for its own pages to go: a file larger
                // than memory has no others.
                None => crate::make_room(),
            }
        }
    }

    /// [`FileCache::read`] under the lock, from `done` bytes on, which it
    /// counts up as it copies. It gives `None` at a page that is not in
    /// memory when memory is to be looked at first ([`crate::set_room`]),
    /// unless it did at the last one, which `may_wait` keeps.
    fn read_from(
        &self,
        offset: u64,
        out: &mut dyn Out,
        backing: &dyn Backing,
        done: &mut usize,
        may_wait: &mut bool,
    ) -> Result<Option<Copied>> {
        let mut state = self.state.lock();
        // A file cut while the lock was let go ends the read early.
        if offset >= state.size {
            return Ok(Some(Copied::All(*done)));
        }
        let len = (out.len() as u64).min(state.size - offset) as usize;
        let mut most = READ_RUN;
        while *done < len {
            let at = offset + *done as u64;
            let (index, within) = (at / PAGE, (at % PAGE) as usize);
            let n = (PAGE_SIZE - within).min(len - *done);
            // A page in memory, the common case, is looked up once.
            let copied = if let Some(slot) = state.pages.get(index) {
                if slot.writable {
                    put_shared(out, *done, &slot.page, within, n)?
                } else {
                    out.put_now(*done, &slot.page.bytes()[within..within + n])?
                }
            } else {
                if *may_wait && backing.persistent() && crate::wants_room() {
                    *may_wait = false;
                    return Ok(None);
                }
                *may_wait = true;
                let last = (offset + len as u64 - 1) / PAGE;
                match load_run(self, &mut state, index, last, &mut most, backing)? {
                    Some(slot) => out.put_now(*done, &slot.page.bytes()[within..within + n])?,
                    // A hole.
                    None => zero_now(out, *done, n)?,
                }
            };
            if !copied {
                return Ok(Some(Copied::Missing(len - *done)));
            }
            *done += n;
        }
        Ok(Some(Copied::All(len.max(*done))))
    }

    /// Writes `data` at `offset` ([`APPEND`]: at the end); returns the
    /// bytes written. A fault partway through keeps what was written. The
    /// pages of a file on a disk that it leaves dirty, clean before, are
    /// told of once it is done ([`crate::set_dirtied`]).
    ///
    /// It is made for each filesystem's backing, unlike the cache's other
    /// calls: a small write asks the backing its largest size and whether
    /// it is on a disk, which are then direct calls, and constants for
    /// tmpfs, rather than calls through a table, which cost a retpoline
    /// each on a CPU that needs them (ADR 1010).
    pub fn write<B: Backing>(&self, offset: u64, data: &dyn In, backing: &B) -> Result<usize> {
        let mut dirtied = 0;
        let written = self.write_counting(offset, data, backing, &mut dirtied);
        if backing.persistent() {
            crate::dirtied(dirtied);
        }
        written
    }

    /// [`FileCache::write`], counting in `dirtied` the pages it leaves
    /// dirty that were clean.
    fn write_counting<B: Backing>(
        &self,
        offset: u64,
        data: &dyn In,
        backing: &B,
        dirtied: &mut u64,
    ) -> Result<usize> {
        let _writing = self.writing.lock();
        let mut offset = offset;
        let len = data.len();
        let mut done = 0;
        loop {
            let (wrote, copied) = self.write_from(&mut offset, data, len, done, backing, dirtied);
            done += wrote;
            let made = match copied {
                Ok(Copied::All(total)) => return Ok(total),
                Ok(Copied::Missing(left)) => data.fault_in(done, left.min(FAULT_IN_MAX)),
                Err(err) => Err(err),
            };
            if let Err(err) = made {
                return if done == 0 { Err(err) } else { Ok(done) };
            }
        }
    }

    /// [`FileCache::write`] under the lock, of `data`, which is `len`
    /// bytes long, from `from` bytes on; returns the bytes it wrote, with
    /// how far it got or what failed, and counts in `dirtied` the pages it
    /// made dirty. `offset` is where `data` starts in the file, [`APPEND`]
    /// until the first call makes it the end.
    fn write_from<B: Backing>(
        &self,
        offset: &mut u64,
        data: &dyn In,
        len: usize,
        from: usize,
        backing: &B,
        dirtied: &mut u64,
    ) -> (usize, Result<Copied>) {
        let mut state = self.state.lock();
        let _holding = Holding::note();
        if *offset == APPEND {
            *offset = state.size;
        }
        if len == from {
            return (0, Ok(Copied::All(from)));
        }
        // As on Linux, a write that would pass the largest size the
        // filesystem allows writes what fits, and only one that starts
        // there fails.
        let max = backing.max_size();
        let start = match offset.checked_add(from as u64) {
            Some(start) if start < max => start,
            _ => return (0, Err(Error::TooBig)),
        };
        let len = (len - from).min(usize::try_from(max - start).unwrap_or(usize::MAX));
        let end = start + len as u64;
        if end > state.size {
            if let Err(err) = backing.reserve(end) {
                return (0, Err(err));
            }
            if start > state.size {
                let size = state.size;
                if let Err(err) = zero_gap(self, &mut state, size, start, backing) {
                    // The room just reserved goes back with the write.
                    let _ = backing.truncate(size);
                    return (0, Err(err));
                }
            }
        }
        let mut done = 0;
        let mut stopped = None;
        while done < len {
            let at = start + done as u64;
            let (index, within) = (at / PAGE, (at % PAGE) as usize);
            let n = (PAGE_SIZE - within).min(len - done);
            let size = state.size;
            // A page written whole need not be read first.
            let whole = within == 0 && (n == PAGE_SIZE || at + n as u64 >= size);
            // A page made here goes again if the write fails: one made to
            // be written whole holds none of the file's bytes, and without
            // a disk a missing page is a hole, which a page of zeros left
            // in its place would fill with memory the file was not charged.
            let made = (whole || !backing.persistent()) && state.pages.get(index).is_none();
            let slot = match load(self, &mut state, index, backing, true, !whole) {
                Ok(Some(slot)) => slot,
                Ok(None) => unreachable!("loading to write always makes a page"),
                Err(err) => {
                    stopped = Some(Err(err));
                    break;
                }
            };
            // Room on the disk comes before the page changes.
            let reserved = !slot.dirty;
            if reserved && let Err(err) = backing.reserve_pages(1) {
                if made {
                    drop(state.pages.remove(index));
                }
                stopped = Some(Err(err));
                break;
            }
            let copied = if slot.writable {
                get_shared(data, from + done, &mut slot.page, within, n)
            } else {
                data.get_now(from + done, &mut slot.page.bytes_mut()[within..within + n])
            };
            if !matches!(copied, Ok(true)) {
                if made {
                    // The page holds none of the file's bytes: it goes,
                    // and the file keeps its own.
                    drop(state.pages.remove(index));
                    backing.release_pages(1);
                } else {
                    // Some of the bytes may have been copied: those in
                    // the file go to the disk with the page, and those
                    // past its end are zeroed again, as all past it are.
                    let inside = size.saturating_sub(at).min(n as u64) as usize;
                    slot.page.zero(within + inside..within + n);
                    if inside > 0 && !core::mem::replace(&mut slot.dirty, true) {
                        state.dirtied(1, backing);
                        *dirtied += 1;
                    } else if reserved && !slot.dirty {
                        backing.release_pages(1);
                    }
                }
                stopped = Some(copied.map(|_| Copied::Missing(len - done)));
                break;
            }
            let was_dirty = core::mem::replace(&mut slot.dirty, true);
            if !was_dirty {
                state.dirtied(1, backing);
                *dirtied += 1;
            }
            done += n;
        }
        let new_end = start + done as u64;
        // A write that copied nothing leaves the file as it was, its
        // length too though it started past the end, as on Linux.
        if done > 0 {
            state.size = state.size.max(new_end);
            state.modified = crate::now();
        }
        // Room reserved past what was written is given back.
        if new_end < end && end > state.size {
            let size = state.size;
            let _ = backing.truncate(size);
        }
        (done, stopped.unwrap_or(Ok(Copied::All(from + done))))
    }

    /// Makes the file `size` bytes long: cut, or grown with zeros.
    pub fn set_size(&self, size: u64, backing: &dyn Backing) -> Result<()> {
        let _writing = self.writing.lock();
        let mut state = self.state.lock();
        let _holding = Holding::note();
        if size > backing.max_size() {
            return Err(Error::TooBig);
        }
        let old = state.size;
        if size > old {
            backing.reserve(size)?;
            zero_gap(self, &mut state, old, size, backing)?;
            state.size = size;
        } else if size < old {
            // Pages wholly past the end go, dirty or not; the part of the
            // last page past the end is zeroed, so growing later reads
            // zeros there.
            let first_gone = size.div_ceil(PAGE);
            state.unmap(first_gone..u64::MAX, &self.windows);
            let mut lost_dirty = 0;
            state.pages.retain(
                |index, slot| {
                    let keep = index < first_gone;
                    if !keep && slot.dirty {
                        lost_dirty += 1;
                    }
                    keep
                },
                drop,
            );
            state.cleaned(lost_dirty);
            backing.release_pages(lost_dirty);
            let within = (size % PAGE) as usize;
            if within != 0
                && let Some(slot) = state.pages.get_mut(size / PAGE)
            {
                slot.page.zero(within..PAGE_SIZE);
            }
            state.size = size;
            backing.truncate(size)?;
        }
        state.modified = crate::now();
        Ok(())
    }

    /// Holds off writes and size changes until the guard goes, while the
    /// file's bytes change on the disk beneath the cache (a clone). Two
    /// files held at once are held in one order, the second `second`.
    pub fn hold(&self, second: bool) -> MutexGuard<'_, ()> {
        self.writing.lock_nested(u8::from(second))
    }

    /// Grows the file to `size` bytes, its new bytes zeros, as
    /// [`set_size`](FileCache::set_size) does, for a caller that
    /// [holds](FileCache::hold) it.
    pub fn grow_held(&self, size: u64, backing: &dyn Backing) -> Result<()> {
        let mut state = self.state.lock();
        let _holding = Holding::note();
        let old = state.size;
        if size > old {
            if size > backing.max_size() {
                return Err(Error::TooBig);
            }
            backing.reserve(size)?;
            zero_gap(self, &mut state, old, size, backing)?;
            state.size = size;
        }
        Ok(())
    }

    /// Says the disk's bytes of the file from `from` to `to` changed
    /// beneath the cache, which the caller [held](FileCache::hold) after
    /// writing them back, and that the file is now at least `size` bytes
    /// long: the pages there go, to be read again.
    pub fn replaced(&self, from: u64, to: u64, size: u64, backing: &dyn Backing) {
        let mut state = self.state.lock();
        let (first, end) = (from / PAGE, to.div_ceil(PAGE));
        state.unmap(first..end, &self.windows);
        let mut lost_dirty = 0;
        state.pages.retain(
            |index, slot| {
                let keep = index < first || index >= end;
                if !keep && slot.dirty {
                    lost_dirty += 1;
                }
                keep
            },
            drop,
        );
        state.cleaned(lost_dirty);
        backing.release_pages(lost_dirty);
        state.size = state.size.max(size);
        state.modified = crate::now();
    }

    /// Writes every dirty page back, in runs of up to [`WRITE_RUN`] pages
    /// next to each other in the file, or as many as the backing asks for
    /// ([`Backing::write_run_pages`]) when there is memory to list them.
    /// Pages whose write failed stay dirty.
    ///
    /// The cache is held until the last run is on the disk, many seconds
    /// for a large file on a slow one. So that its clean pages are not out
    /// of reach all that time, reclaim is given those it came for between
    /// two runs.
    pub fn sync(&self, backing: &dyn Backing) -> Result<()> {
        if !backing.persistent() {
            return Ok(());
        }
        let most = backing.write_run_pages().clamp(1, WRITE_RUN_MAX);
        let mut state = self.state.lock();
        let _holding = Holding::note();
        let mut failed = None;
        let mut may_retry = true;
        let mut index = 0;
        loop {
            self.give_wanted(&mut state);
            let Some((next, written)) = state.write_run(index, most, backing, &self.windows) else {
                break;
            };
            match written {
                Ok(()) => {
                    index = next;
                    may_retry = true;
                }
                // Memory may be what the run lacked, whatever the error
                // says: a disk's driver that has none says that the disk
                // failed.
                Err(_) if may_retry && crate::is_memory_short() => {
                    may_retry = false;
                    state.give_back(GIVE_BACK, &self.windows);
                }
                Err(err) => {
                    failed = Some(err);
                    index = next;
                }
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Drops the clean pages that reclaim came for while the cache was held
    /// ([`FileCache::shrink`]), if memory is short still. Whoever holds the
    /// cache calls it before each request to the disk, which may take long,
    /// and may itself need the memory.
    fn give_wanted(&self, state: &mut State) {
        if self.wanted.load(Ordering::Relaxed) > 0 && crate::is_memory_short() {
            let pages = self.wanted.swap(0, Ordering::Relaxed);
            state.give_back(pages, &self.windows);
        }
    }

    /// Drops clean pages, which the disk has, as many as are `wanted`, and
    /// those that programs have mapped as far as it [reaches](Wanted::reach).
    /// Pages of a file without a disk are never dropped. A cache whose lock
    /// is held is passed over, as while it is written back or a writer that
    /// holds it waits for memory; its holder is left word of how many pages
    /// are wanted.
    pub fn shrink(&self, wanted: &mut Wanted, backing: &dyn Backing) {
        if !backing.persistent() || wanted.left() == 0 {
            return;
        }
        let held = wanted.hold(&self.state);
        let left = if held.is_some() { 0 } else { wanted.left() };
        self.wanted.store(left, Ordering::Relaxed);
        if let Some(mut state) = held {
            windows::shrink(&mut state, &self.windows, wanted);
        }
    }

    /// Drops every page that the disk has, for the next read to come from
    /// there. Unlike [`FileCache::shrink`] it waits for whoever has the
    /// cache.
    pub fn forget(&self, backing: &dyn Backing) {
        if backing.persistent() {
            windows::forget(self.state.lock(), &self.windows);
        }
    }
}

/// A zeroed page for `cache`, which the caller holds as `state`. When none
/// is free, clean pages of this very cache go first, which reclaim cannot
/// have while it is held: they may be all that could go, as of a file
/// larger than memory. Only then is memory waited for.
fn new_page(
    cache: &FileCache,
    state: &mut State,
    backing: &dyn Backing,
) -> core::result::Result<CachePage, mem::NoMemory> {
    if backing.persistent() {
        cache.give_wanted(state);
    }
    if let Ok(page) = CachePage::new_if_free() {
        return Ok(page);
    }
    if backing.persistent() {
        state.give_back(GIVE_BACK, &cache.windows);
    }
    // A page for the cache is not worth the reserve.
    let _lifted = Holding::lift();
    CachePage::new()
}

/// Page `index`, read from the backing if it is not in memory (unless
/// `fill` is false: the caller overwrites all of it). Without a disk, a
/// missing page is a hole: `None`, unless the caller is writing (`make`),
/// when a zeroed page is made.
fn load<'s>(
    cache: &FileCache,
    state: &'s mut State,
    index: u64,
    backing: &dyn Backing,
    make: bool,
    fill: bool,
) -> Result<Option<&'s mut Slot>> {
    if state.pages.get(index).is_none() {
        if !backing.persistent() && !make {
            return Ok(None);
        }
        let _holding = Holding::note();
        let mut page = new_page(cache, state, backing)?;
        let len = page_len(index, state.size);
        if backing.persistent() && fill && len > 0 {
            let (pages, size) = (&mut state.pages, state.size);
            let mut more = |at, bytes: &[u8]| keep(pages, size, index, at, bytes);
            backing.read_pages(index, &mut page, len, &mut more)?;
            radix_hw::device_wrote(page.bytes_mut());
        }
        state.pages.insert(index, Slot::clean(page)).map_err(|_| Error::NoMemory)?;
    }
    Ok(state.pages.get_mut(index))
}

/// Page `index`, which is not in memory, read from the backing for a read
/// that copies up to page `last`, with the pages after it that one read
/// of the backing gives: up to `last`, and more when the read starts the
/// file (three times what it asks for) or goes on from cached pages (as
/// many as are cached right before it), [`read_ahead`] at least, up to
/// `most_at_once` in all and no more than the backing reads at once, and
/// none that is in memory or past the end. Without a disk, or with one
/// read a page at a time, [`load`]'s.
///
/// A page that cannot be read takes the others of its run along. Shorter
/// runs are tried then, down to page `index` alone, and `most_at_once` says
/// so to the rest of the read: a disk may take seconds to give up on a bad
/// place, and is asked for it as few times as finding it takes.
fn load_run<'s>(
    cache: &FileCache,
    state: &'s mut State,
    index: u64,
    last: u64,
    most_at_once: &mut usize,
    backing: &dyn Backing,
) -> Result<Option<&'s mut Slot>> {
    let most = backing.run_pages().min(*most_at_once) as u64;
    if !backing.persistent() || most <= 1 || state.size <= index * PAGE {
        return load(cache, state, index, backing, false, true);
    }
    // A read from the start reads ahead three times what it asks for, and
    // one that goes on from cached pages as many as it goes on from: the
    // window doubles while a reader keeps on.
    let wanted = last + 1 - index;
    let behind =
        (1..=most.min(index)).take_while(|&n| state.pages.get(index - n).is_some()).count();
    let ahead = match (index, behind) {
        (0, _) => (3 * wanted).max(read_ahead() as u64),
        (_, 0) => 0,
        (_, behind) => (behind as u64).max(read_ahead() as u64),
    };
    let end_page = state.size.div_ceil(PAGE);
    let end = (last + 1).saturating_add(ahead).min(index + most).min(end_page);
    let _holding = Holding::note();
    // Only the page asked for is waited for: short of memory, the run is
    // shorter, and the read comes back for the rest of what it wants.
    let first = new_page(cache, state, backing)?;
    let mut pages =
        mem::spare_vec((end - index) as usize).or_else(|_| mem::vec_with_capacity(1))?;
    mem::push(&mut pages, first)?;
    for at in index + 1..end {
        if pages.len() == pages.capacity() || state.pages.get(at).is_some() {
            break;
        }
        let Ok(page) = CachePage::new_if_free() else { break };
        mem::push(&mut pages, page)?;
    }
    // Pages of the run are the backing's to fill, not to offer.
    let run = index..index + pages.len() as u64;
    let (map, size) = (&mut state.pages, state.size);
    let mut more = |at, bytes: &[u8]| run.contains(&at) || keep(map, size, index, at, bytes);
    let read = loop {
        match backing.read_run(index, &mut pages, size, &mut more) {
            Err(Error::Io) if pages.len() > 1 => {
                *most_at_once = pages.len().div_ceil(4);
                pages.truncate(*most_at_once);
                // The failed request may have filled some.
                for page in &mut pages {
                    page.bytes_mut().fill(0);
                }
            }
            read => break read?,
        }
    };
    for (at, mut page) in (index..).zip(pages.into_iter().take(read.max(1))) {
        radix_hw::device_wrote(page.bytes_mut());
        if state.pages.get(at).is_none() {
            state.pages.insert(at, Slot::clean(page)).map_err(|_| Error::NoMemory)?;
        }
    }
    Ok(state.pages.get_mut(index))
}

/// Keeps page `at` of a file of `size` bytes, which a backing read along
/// with page `index`, unless the cache holds it already or it is past the
/// end; returns whether the cache takes more.
fn keep(pages: &mut PageMap<Slot>, size: u64, index: u64, at: u64, bytes: &[u8]) -> bool {
    let len = page_len(at, size);
    if at == index || len == 0 || pages.get(at).is_some() {
        return true;
    }
    let Ok(mut page) = CachePage::new_if_free() else { return false };
    let n = len.min(bytes.len());
    page.bytes_mut()[..n].copy_from_slice(&bytes[..n]);
    pages.insert(at, Slot::clean(page)).is_ok()
}

/// The bytes copied at once between a page that a program can store to and
/// memory that cannot take them from its frame.
const STEP: usize = 256;

/// Copies `len` bytes of `page`, which a program may be changing, from its
/// byte `within` to `at` bytes from the start of `out`, as
/// [`Out::put_now`] copies.
fn put_shared(
    out: &mut dyn Out,
    at: usize,
    page: &Page,
    within: usize,
    len: usize,
) -> Result<bool> {
    if let Some(copied) = out.put_frames_now(at, page.phys() + within as u64, len) {
        return copied;
    }
    let mut buffer = [0; STEP];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(STEP);
        page.read(within + done, &mut buffer[..n]);
        if !out.put_now(at + done, &buffer[..n])? {
            return Ok(false);
        }
        done += n;
    }
    Ok(true)
}

/// Copies `len` bytes of `data` from `at` to the byte `within` of `page`,
/// which a program may be changing, as [`In::get_now`] copies.
fn get_shared(
    data: &dyn In,
    at: usize,
    page: &mut Page,
    within: usize,
    len: usize,
) -> Result<bool> {
    if let Some(copied) = data.get_frames_now(at, page.phys() + within as u64, len) {
        return copied;
    }
    let mut buffer = [0; STEP];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(STEP);
        if !data.get_now(at + done, &mut buffer[..n])? {
            return Ok(false);
        }
        page.write(within + done, &buffer[..n]);
        done += n;
    }
    Ok(true)
}

/// Zeroes `len` bytes of `out` from `at`, without waiting for a page, as
/// [`Out::put_now`] copies.
fn zero_now(out: &mut dyn Out, at: usize, len: usize) -> Result<bool> {
    let zeros = [0u8; 256];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(zeros.len());
        if !out.put_now(at + done, &zeros[..n])? {
            return Ok(false);
        }
        done += n;
    }
    Ok(true)
}

/// Makes the bytes from `from` to `to` read as zeros, as a file grows
/// over them: the part in the page of `from` is zeroed in the cache, and
/// whole pages after it on the disk (or, cached, in the cache).
fn zero_gap(
    cache: &FileCache,
    state: &mut State,
    from: u64,
    to: u64,
    backing: &dyn Backing,
) -> Result<()> {
    if to <= from {
        return Ok(());
    }
    // The page holding the old end: its bytes past the end are zero
    // already (reads zero them, `set_size` zeroes them on a cut), unless a
    // program that has it mapped stored there; on a disk with this page not
    // cached they may not be either.
    let first_whole = from.div_ceil(PAGE);
    let index = from / PAGE;
    let within = (from % PAGE) as usize;
    if within != 0 && !backing.persistent() {
        if let Some(slot) = state.pages.get_mut(index) {
            slot.page.zero(within..PAGE_SIZE);
        }
    } else if within != 0
        && let Some(slot) = load(cache, state, index, backing, true, true)?
    {
        // Those bytes are past the end, so zeroing them changes no byte of
        // the file even if there is no room to write it.
        slot.page.zero(within..PAGE_SIZE);
        if !slot.dirty {
            backing.reserve_pages(1)?;
            slot.dirty = true;
            state.dirtied(1, backing);
        }
    }
    if !backing.persistent() {
        // Holes read as zeros already.
        return Ok(());
    }
    // Up to the end of the page of `to`: what of it lies past `to` is past
    // the end of the file, and must read as zeros too when it grows.
    let last_whole = to.div_ceil(PAGE);
    if first_whole < last_whole {
        // Cached pages in the gap are zeroed in memory too. No program has
        // one: they are past the end.
        let mut index = first_whole;
        while let Some((found, _)) = state.pages.next(index) {
            if found >= last_whole {
                break;
            }
            if let Some(slot) = state.pages.get_mut(found) {
                slot.page.bytes_mut().fill(0);
            }
            index = found + 1;
        }
        backing.zero(first_whole * PAGE, last_whole * PAGE)?;
    }
    Ok(())
}
