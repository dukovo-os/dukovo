// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file's pages in the page tables of programs (ADR 1420).
//!
//! A program that maps a file shared sees the pages of the file's cache
//! themselves, so what it stores is at once what every other mapping and
//! every `read` gives. Each run of addresses that shows the file is a
//! [`Window`], which the kernel keeps in the file's list ([`Windows`]) as
//! long as the addresses are mapped.
//!
//! The cache decides, under its lock, when an entry of a page table points
//! at a page of it, and what it allows:
//!
//! - An entry is made only by [`MapFile::map`], for a
//!   page the cache holds.
//! - One that can be written through is made only for a page marked dirty,
//!   of a file that its filesystem knows to write back (ADR 1421).
//! - Before a page is written to the disk, every window takes write access
//!   to it away, and no program gets it back before the write ends: the
//!   bytes that a filesystem makes a checksum of are the bytes that the
//!   disk gets.
//! - Before a page leaves the cache, every window takes its entry away.
//!
//! A window's walk returns once no CPU can use what it took away. So no
//! count of the entries is kept with a page: [`Slot::mapped`] and
//! [`Slot::writable`] say only that there may be some, which spares the
//! pages that no program mapped the walk.
//!
//! The model `kernel/fs/vfs/tla/Mapped.tla` checks these rules against a
//! program that stores at any moment, faults, and unmaps.

use core::ops::Range;

use radix_block::pagemap::PageMap;
use radix_block::{Reach, Wanted};
use radix_sync::{Mutex, MutexGuard};

use self::list::List;
pub use self::list::Place;
use super::{Backing, FileCache, PAGE, READ_RUN, Slot, State, load, load_run, page_len};
use crate::{Error, Holding, KArc, Result};

pub(crate) mod list;

/// The most pages of a file one read fault maps ([`Ask::around`]).
pub const AROUND: usize = 16;

/// The most pages reclaim takes from the windows in one walk.
const SHRINK_RUN: u64 = u64::BITS as u64;

/// The frame that the cache holds page `index` in, if a walk is about that
/// page. A window compares it with the frame its entry points at, and
/// passes over an entry that points at any other: its addresses may have
/// become something else's, while the rest of the window is still mapped.
pub type FrameOf<'a> = &'a dyn Fn(u64) -> Option<u64>;

/// A run of addresses of a program that shows a run of a file's pages.
///
/// The cache calls it with its own lock and the list's held, so it takes
/// no lock but the page tables', and no memory. The pages it is asked
/// about are some of those that it was added for, or grew to.
pub trait Window: Send + Sync {
    /// Takes write access from the entries of `pages` that point at their
    /// page's frame. No CPU can write through one once it returns.
    fn protect(&self, pages: Range<u64>, frame: FrameOf<'_>);

    /// Takes the entries of `pages` away that point at their page's frame.
    /// No CPU can use one once it returns.
    fn unmap(&self, pages: Range<u64>, frame: FrameOf<'_>);

    /// Which of `pages`, at most 64, a CPU used through it since the last
    /// time it was asked: bit `i` for the page `i` after the first.
    fn used(&self, pages: Range<u64>, frame: FrameOf<'_>) -> u64;
}

/// The windows that show a file.
pub struct Windows(Mutex<List>);

impl Windows {
    pub(super) fn new() -> Windows {
        Windows(Mutex::new(List::new()))
    }

    /// Adds `window`, which shows `pages` of the file, before its first
    /// entry is made; returns its place in the list.
    pub fn add(&self, window: KArc<dyn Window>, pages: Range<u64>) -> Result<Place> {
        // Memory may be waited for here: reclaim passes over a list that
        // is held.
        Ok(self.0.lock().add(window, pages)?)
    }

    /// Has the window at `place` show the file as far as page `end`, before
    /// it has an entry there; one that shows more already stays.
    pub fn grow(&self, place: Place, end: u64) {
        self.0.lock().grow(place, end);
    }

    /// Takes away the window at `place`, after its last entry went.
    pub fn remove(&self, place: Place) {
        let gone = self.0.lock().remove(place);
        // The last hold of its program's page tables may go with it, which
        // the list does not wait for.
        drop(gone);
    }

    /// Whether there are none, so that no page has an entry.
    fn is_empty(&self) -> bool {
        self.0.lock().is_empty()
    }
}

/// The page tables of the program that a fault is of.
pub trait Entries {
    /// Maps the pages that `found` has a bit for, to be read: bit `i` for
    /// page `first + i`, in the frame `frames[i]`. Returns the bits of
    /// those it mapped; one that has an entry already is left as it is.
    fn read(&mut self, first: u64, frames: &[u64], found: u64) -> u64;

    /// Maps page `index`, in the frame `phys`, to be written, in place of
    /// an entry of the same frame that it may have; `false` if there is no
    /// memory for a page table.
    fn write(&mut self, index: u64, phys: u64) -> bool;
}

/// What a fault asks of a file ([`MapFile`]).
pub struct Ask {
    /// The page of the file that the fault is at.
    pub index: u64,
    /// Whether it is a store.
    pub write: bool,
    /// For a load, the pages to map along if they are in memory: at most
    /// [`AROUND`], `index` among them.
    pub around: Range<u64>,
    /// Waits for the cache and the disk, though the caller holds its
    /// program's regions.
    pub wait: bool,
}

/// How a fault went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapped {
    /// The page is mapped. A page of a file on a disk that the fault made
    /// dirty is still to be told of ([`crate::dirtied`]), once no lock is
    /// held.
    Done {
        /// Whether there is such a page.
        dirtied: bool,
    },
    /// The cache is in use or the page is not in memory, and the caller
    /// would not wait: it lets go of its regions, calls
    /// [`MapFile::fetch`], and asks again.
    Later,
    /// The page is past the end of the file.
    Past,
    /// The page could not be read or made, or not be made writable.
    Failed(Error),
}

/// Room on the disk for one page to change, to be asked for before a fault
/// for a store locks anything: having it may take long. It is given back
/// when the page turned out not to need it, and that there is none matters
/// only if the page does: one that is dirty has its room.
pub struct Room<'n> {
    node: &'n dyn MapNode,
    asked: Asked,
}

/// What came of asking for a page's room.
#[derive(Clone, Copy)]
enum Asked {
    /// It is held.
    Held,
    /// There is none, as this says.
    Refused(Error),
    /// None is held: the file has no disk, or the room was used.
    Not,
}

impl Room<'_> {
    /// The room, for the page to keep until it is written back.
    fn take(&mut self, backing: &dyn Backing) -> Result<()> {
        match core::mem::replace(&mut self.asked, Asked::Not) {
            Asked::Held => Ok(()),
            Asked::Refused(err) => Err(err),
            Asked::Not => backing.reserve_pages(1),
        }
    }
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        if matches!(self.asked, Asked::Held) {
            self.node.backing(&mut |backing| backing.release_pages(1));
        }
    }
}

/// What a shared mapping needs of a file's node besides its cache.
pub trait MapNode {
    /// Calls `with` with where its data lives.
    fn backing(&self, with: &mut dyn FnMut(&dyn Backing));

    /// Whether its data may change, as a `write` begins. It may wait, and
    /// write other changes back: the caller holds no lock.
    fn may_change(&self) -> Result<()>;

    /// Notes that its data and times changed, as a `write` ends, so that
    /// the next sync of the filesystem writes it back; fails if there is no
    /// memory to note it, or if it may not change any more. The cache's
    /// lock is held, so it writes nothing back itself.
    fn pin(&self) -> Result<()>;
}

/// A file that programs can map shared, as its filesystem gives it
/// ([`crate::Node::map_file`]).
#[derive(Clone, Copy)]
pub struct MapFile<'n> {
    /// Its data in memory.
    pub cache: &'n FileCache,
    /// Its node.
    pub node: &'n dyn MapNode,
}

impl<'n> MapFile<'n> {
    /// Room for one page to change ([`Room`]). A file without a disk
    /// takes the room of a page as it makes it, so there is none to take.
    pub fn room(&self) -> Room<'n> {
        let mut asked = Asked::Not;
        self.node.backing(&mut |backing| {
            if backing.persistent() {
                asked = backing.reserve_pages(1).map_or_else(Asked::Refused, |()| Asked::Held);
            }
        });
        Room { node: self.node, asked }
    }

    /// Waits for whoever uses the cache, and reads page `index` into
    /// memory if it is not there, with those after it if the file is read
    /// in order; returns whether it read it. A page past the end is none.
    pub fn fetch(&self, index: u64) -> Result<bool> {
        let mut fetched = Ok(false);
        self.node.backing(&mut |backing| fetched = self.cache.fetch(index, backing));
        fetched
    }

    /// Maps the page that `ask` names into the page tables `to`; `room` is
    /// the page's if it is a store.
    pub fn map(&self, ask: &Ask, room: Option<&mut Room<'_>>, to: &mut dyn Entries) -> Mapped {
        let mut mapped = Mapped::Later;
        let mut room = room;
        self.node.backing(&mut |backing| {
            mapped = self.cache.map(ask, self.node, backing, room.as_deref_mut(), to);
        });
        mapped
    }
}

impl FileCache {
    /// The windows that show it.
    pub fn windows(&self) -> &Windows {
        &self.windows
    }

    /// [`MapFile`]'s `fetch`.
    fn fetch(&self, index: u64, backing: &dyn Backing) -> Result<bool> {
        let mut state = self.state.lock();
        if index >= state.size.div_ceil(PAGE) || state.pages.get(index).is_some() {
            return Ok(false);
        }
        let mut most = READ_RUN;
        load_run(self, &mut state, index, index, &mut most, backing)?;
        Ok(true)
    }

    /// [`MapFile`]'s `map`.
    fn map(
        &self,
        ask: &Ask,
        node: &dyn MapNode,
        backing: &dyn Backing,
        room: Option<&mut Room<'_>>,
        to: &mut dyn Entries,
    ) -> Mapped {
        let held = if ask.wait { Some(self.state.lock()) } else { self.state.try_lock() };
        let Some(mut state) = held else { return Mapped::Later };
        let _holding = Holding::note();
        if ask.index >= state.size.div_ceil(PAGE) {
            return Mapped::Past;
        }
        if state.pages.get(ask.index).is_none() {
            let made = if !backing.persistent() {
                make(self, &mut state, ask.index, backing)
            } else if ask.wait {
                let mut most = READ_RUN;
                load_run(self, &mut state, ask.index, ask.index, &mut most, backing).map(|_| ())
            } else {
                return Mapped::Later;
            };
            if let Err(err) = made {
                return Mapped::Failed(err);
            }
        }
        if !ask.write {
            return state.map_to_read(ask, to);
        }
        match state.map_to_write(ask.index, node, backing, room, to) {
            Ok(dirtied) => Mapped::Done { dirtied },
            Err(err) => Mapped::Failed(err),
        }
    }
}

/// Makes page `index`, a hole of a file without a disk, as a page of
/// zeros. Such a file's pages all count as dirty, and as having had their
/// room made, whoever makes them: a cut gives the room of the dirty ones
/// back.
fn make(cache: &FileCache, state: &mut State, index: u64, backing: &dyn Backing) -> Result<()> {
    backing.reserve_pages(1)?;
    match load(cache, state, index, backing, true, true) {
        Ok(Some(slot)) => slot.dirty = true,
        other => {
            backing.release_pages(1);
            return other.and(Err(Error::NoMemory));
        }
    }
    state.dirtied(1, backing);
    Ok(())
}

impl State {
    /// Maps the pages in memory of those that `ask` names around its page,
    /// which is in memory, to be read.
    fn map_to_read(&mut self, ask: &Ask, to: &mut dyn Entries) -> Mapped {
        let first = ask.around.start;
        let end = ask.around.end.min(self.size.div_ceil(PAGE));
        let mut frames = [0; AROUND];
        let mut found = 0;
        for (i, (index, frame)) in (first..end).zip(&mut frames).enumerate() {
            if let Some(slot) = self.pages.get(index) {
                *frame = slot.page.phys();
                found |= 1 << i;
            }
        }
        let around = usize::try_from(end.saturating_sub(first)).unwrap_or(AROUND).min(AROUND);
        let mapped = to.read(first, &frames[..around], found);
        for (i, index) in (first..end).take(around).enumerate() {
            if mapped & (1 << i) != 0
                && let Some(slot) = self.pages.get_mut(index)
            {
                slot.mapped = true;
            }
        }
        if ask.index.checked_sub(first).is_some_and(|i| i < AROUND as u64 && mapped & (1 << i) != 0)
        {
            Mapped::Done { dirtied: false }
        } else {
            Mapped::Failed(Error::NoMemory)
        }
    }

    /// Maps page `index`, which is in memory, to be written; returns
    /// whether that made it dirty.
    fn map_to_write(
        &mut self,
        index: u64,
        node: &dyn MapNode,
        backing: &dyn Backing,
        room: Option<&mut Room<'_>>,
        to: &mut dyn Entries,
    ) -> Result<bool> {
        let slot = self.pages.get_mut(index).ok_or(Error::NoMemory)?;
        let clean = !slot.dirty;
        if clean {
            match room {
                Some(room) => room.take(backing)?,
                None => backing.reserve_pages(1)?,
            }
        }
        // The file is one to write back, and the page is dirty, before the
        // program can store to it: a sync that begins after a store ended
        // writes what was stored.
        if let Err(err) = node.pin() {
            if clean {
                backing.release_pages(1);
            }
            return Err(err);
        }
        slot.dirty = true;
        let written = to.write(index, slot.page.phys());
        slot.mapped |= written;
        slot.writable |= written;
        if clean {
            self.dirtied(1, backing);
        }
        if !written {
            return Err(Error::NoMemory);
        }
        self.modified = crate::now();
        Ok(clean)
    }

    /// Takes the entries of `pages` away in every window of `windows`,
    /// before the caller, which holds the cache, drops the pages.
    pub(super) fn unmap(&self, pages: Range<u64>, windows: &Windows) {
        if windows.is_empty() {
            return;
        }
        let mut mapped: Option<Range<u64>> = None;
        self.pages.for_each_from(pages.start, |index, slot| {
            if index >= pages.end {
                return false;
            }
            if slot.mapped {
                mapped = Some(mapped.as_ref().map_or(index, |mapped| mapped.start)..index + 1);
            }
            true
        });
        if let Some(mapped) = mapped {
            windows.0.lock().walk(&mapped, |window, pages| {
                window.unmap(pages, &|index| frame(&self.pages, index));
            });
        }
    }

    /// Drops up to `pages` clean pages, those that programs have mapped
    /// last and those in use only if there are no others, as a reclaim
    /// would that finds this cache alone: for its holder.
    pub(super) fn give_back(&mut self, pages: usize, windows: &Windows) {
        let mut wanted = Wanted::new(pages);
        loop {
            shrink(self, windows, &mut wanted);
            if !wanted.reach_further() {
                break;
            }
        }
    }

    /// Drops up to `most` clean pages that `reach` takes, and returns how
    /// many went, and whether some were left because a program has them
    /// mapped.
    fn shrink(&mut self, most: usize, reach: Reach, windows: &List) -> (usize, bool) {
        if reach != Reach::Unmapped {
            return (self.shrink_mapped(most, reach, windows), true);
        }
        let shown = !windows.is_empty();
        let (mut dropped, mut left) = (0, false);
        self.pages.retain(
            |_, slot| {
                let mapped = shown && slot.mapped;
                let goes = dropped < most && !slot.dirty && !mapped;
                dropped += usize::from(goes);
                left |= mapped && !slot.dirty;
                !goes
            },
            drop,
        );
        (dropped, left)
    }

    /// [`State::shrink`] of pages that programs may have mapped.
    fn shrink_mapped(&mut self, most: usize, reach: Reach, windows: &List) -> usize {
        let mut dropped = 0;
        let mut at = 0;
        while dropped < most
            && let Some((first, slot)) = self.pages.next(at)
        {
            at = first + 1;
            if slot.dirty {
                continue;
            }
            let run = SHRINK_RUN.min((most - dropped) as u64);
            let clean = |index| self.pages.get(index).is_some_and(|slot| !slot.dirty);
            while at - first < run && clean(at) {
                at += 1;
            }
            let run = first..at;
            let mut used = 0;
            if reach == Reach::Unused {
                windows.walk(&run, |window, pages| {
                    let shift = pages.start - first;
                    used |= window.used(pages, &|index| frame(&self.pages, index)) << shift;
                });
            }
            let goes = |index: u64| used & (1 << (index - first)) == 0;
            if !run.clone().any(goes) {
                continue;
            }
            windows.walk(&run, |window, pages| {
                window.unmap(pages, &|index| frame(&self.pages, index).filter(|_| goes(index)));
            });
            for index in run.filter(|&index| goes(index)) {
                drop(self.pages.remove(index));
                dropped += 1;
            }
        }
        dropped
    }
}

/// The frame of page `index`, if it may have an entry in a window.
fn frame(pages: &PageMap<Slot>, index: u64) -> Option<u64> {
    pages.get(index).filter(|slot| slot.mapped).map(|slot| slot.page.phys())
}

/// Takes write access to `run`, dirty pages of a file of `size` bytes, from
/// every program, so that their bytes stay as they are while a backing
/// reads them, and zeroes what a program stored past the file's end: the
/// disk gets no byte of that, though it is written in whole sectors.
pub(super) fn hold_still(pages: &mut PageMap<Slot>, run: Range<u64>, size: u64, windows: &Windows) {
    windows.0.lock().walk(&run, |window, shown| {
        window.protect(shown, &|index| {
            pages.get(index).filter(|slot| slot.writable).map(|slot| slot.page.phys())
        });
    });
    for index in run {
        if let Some(slot) = pages.get_mut(index)
            && core::mem::take(&mut slot.writable)
        {
            slot.page.bytes_mut()[page_len(index, size)..].fill(0);
        }
    }
}

/// Drops clean pages of `state`, as many as are `wanted` and as `wanted`
/// reaches. Windows that somebody holds are passed over, as a cache is.
pub(super) fn shrink(state: &mut State, windows: &Windows, wanted: &mut Wanted) {
    if let Some(list) = wanted.hold(&windows.0) {
        let (dropped, mapped_left) = state.shrink(wanted.left(), wanted.reach(), &list);
        wanted.count(dropped);
        if mapped_left {
            wanted.leave_mapped();
        }
    }
}

/// Drops every clean page of `state`.
pub(super) fn forget(mut state: MutexGuard<'_, State>, windows: &Windows) {
    state.shrink_mapped(usize::MAX, Reach::Mapped, &windows.0.lock());
}
