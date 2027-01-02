// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files whose reads and write-backs find memory short, and have pages of
//! their own go ([`crate::set_room`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::vec::Vec;

use radix_block::mem::SHORT;

use crate::cache::{Backing, FileCache, WRITE_RUN};
use crate::{Error, Result, Slice, SliceMut, Wanted};

const PAGE: u64 = 4096;

/// A machine's memory, as the files of one test find it.
trait Machine {
    /// Whether a read is to have room made.
    fn is_due(&self) -> bool {
        false
    }

    /// Makes room for a read.
    fn make_room(&self) {}

    /// Whether memory is short.
    fn is_short(&self) -> bool {
        false
    }
}

std::thread_local! {
    /// The machine of the test that this thread runs: the tests of one
    /// process share what [`crate::set_room`] was given.
    static MACHINE: RefCell<Option<Rc<dyn Machine>>> = const { RefCell::new(None) };
    /// Whether this thread is noted to hold what reclaim needs.
    static HOLDS: Cell<bool> = const { Cell::new(false) };
}

/// Has files ask the [`MACHINE`] of their thread.
fn set_room() {
    crate::set_room(crate::Room {
        due: || MACHINE.with_borrow(|it| it.as_ref().is_some_and(|it| it.is_due())),
        make: || MACHINE.with_borrow(Clone::clone).unwrap().make_room(),
        is_short: || MACHINE.with_borrow(|it| it.as_ref().is_some_and(|it| it.is_short())),
        set_holding: |holds| HOLDS.replace(holds),
    });
}

/// Has the files of this thread find their memory in `machine`.
fn run_on(machine: Rc<dyn Machine>) {
    set_room();
    MACHINE.set(Some(machine));
}

/// Reclaim comes for every clean page of `cache`; returns how many went, or
/// `None` if the cache was held.
fn reclaim(cache: &FileCache, backing: &dyn Backing) -> Option<usize> {
    let mut wanted = Wanted::new(usize::MAX);
    cache.shrink(&mut wanted, backing);
    assert_eq!(HOLDS.get(), wanted.passed_over());
    (!wanted.passed_over()).then(|| wanted.dropped())
}

/// A file whose reader finds memory short.
struct Crowded {
    cache: FileCache,
    /// The pages read since room was last made.
    read: Cell<usize>,
    /// How many of them memory takes.
    most: usize,
    /// How many times room was made.
    made: Cell<usize>,
    /// The page that reclaim comes at the reading of.
    wanted_at: Cell<Option<u64>>,
    /// Whether memory is short.
    short: Cell<bool>,
}

impl Crowded {
    /// A file of `pages` pages, page `i` of which holds the byte `i`
    /// throughout, read on this thread while memory takes `most` of them.
    fn new(pages: u64, most: usize) -> Rc<Crowded> {
        let cache = FileCache::new(pages * PAGE, 0);
        let it = Rc::new(Crowded {
            cache,
            read: Cell::new(0),
            most,
            made: Cell::new(0),
            wanted_at: Cell::new(None),
            short: Cell::new(false),
        });
        run_on(it.clone());
        it
    }

    /// Reads the whole file with one call, and checks it.
    fn read_all(&self) {
        let mut out = std::vec![0xaau8; self.cache.size() as usize];
        assert_eq!(self.cache.read(0, &mut SliceMut(&mut out[..]), self), Ok(out.len()));
        assert!(out.iter().enumerate().all(|(at, &byte)| byte == (at / 4096) as u8));
    }
}

impl Machine for Crowded {
    fn is_due(&self) -> bool {
        self.read.get() >= self.most
    }

    fn make_room(&self) {
        self.made.set(self.made.get() + 1);
        let went = reclaim(&self.cache, self);
        assert_eq!(went, Some(self.read.take()), "the reader does not hold its cache");
    }

    fn is_short(&self) -> bool {
        self.short.get()
    }
}

impl Backing for Crowded {
    fn persistent(&self) -> bool {
        true
    }

    fn read_page(&self, index: u64, page: &mut radix_block::Page, len: usize) -> Result<()> {
        assert!(HOLDS.get());
        self.read.set(self.read.get() + 1);
        if self.wanted_at.get() == Some(index) {
            assert_eq!(reclaim(&self.cache, self), None, "the reader holds its cache");
        }
        page.bytes_mut()[..len].fill(index as u8);
        Ok(())
    }

    fn reserve(&self, _: u64) -> Result<()> {
        assert!(HOLDS.get());
        Ok(())
    }

    fn truncate(&self, _: u64) -> Result<()> {
        assert!(HOLDS.get());
        Ok(())
    }
}

#[test]
fn a_read_of_a_file_larger_than_memory_lets_the_files_own_pages_go() {
    let file = Crowded::new(64, 8);
    file.read_all();
    assert_eq!(file.made.get(), 7, "each 8 pages but the last made room for the next");
    assert_eq!(file.cache.pages(), 8);
}

#[test]
fn a_read_goes_on_a_page_at_a_time_when_no_room_is_to_be_had() {
    let file = Crowded::new(16, 0);
    file.read_all();
    assert_eq!(file.made.get(), 16);
}

#[test]
fn a_cache_gives_up_its_own_pages_when_none_is_free() {
    let file = Crowded::new(600, usize::MAX);
    file.read_all();
    assert_eq!(file.cache.pages(), 600);
    // Written over, a few of them, they are all the file has of its new
    // bytes.
    let new = [9; 3 * PAGE as usize];
    assert_eq!(file.cache.write(500 * PAGE, &Slice(&new), &*file), Ok(new.len()));
    file.cache.set_size(700 * PAGE, &*file).unwrap();
    SHORT.set(true);
    let mut out = [0; 4];
    // The clean pages go 256 at a time, and no dirty one.
    for (at, left) in [(600, 345), (601, 90), (602, 4)] {
        file.cache.read(at * PAGE, &mut SliceMut(&mut out[..]), &*file).unwrap();
        assert_eq!(file.cache.pages(), left, "after page {at}");
    }
    SHORT.set(false);
    assert_eq!(file.cache.dirty_pages(), 3);
    file.cache.read(501 * PAGE, &mut SliceMut(&mut out[..]), &*file).unwrap();
    assert_eq!(out, [9; 4]);
}

#[test]
fn a_read_has_the_pages_go_that_reclaim_came_for() {
    for short in [true, false] {
        let file = Crowded::new(600, usize::MAX);
        let mut out = [0; 4];
        let mut read = |index: u64| {
            file.cache.read(index * PAGE, &mut SliceMut(&mut out[..]), &*file).unwrap();
        };
        // Not one after the other, so that nothing is read ahead.
        (0..50).for_each(|index| read(index * 7));
        let pages = file.cache.pages();
        file.short.set(short);
        file.wanted_at.set(Some(500));
        read(500);
        assert_eq!(file.cache.pages(), pages + 1, "the page that is read is not held up");
        file.wanted_at.set(None);
        read(550);
        // While memory is plentiful again, none need go.
        assert_eq!(file.cache.pages(), if short { 1 } else { pages + 2 });
        file.short.set(true);
        read(590);
        assert_eq!(file.cache.pages(), if short { 2 } else { 1 }, "they go once");
    }
}

/// A file that is written back while others want memory.
struct WrittenBack {
    cache: FileCache,
    /// Whether memory is short.
    short: bool,
    /// The writes to the disk that fail, by their number from 0 on.
    fail: &'static [usize],
    /// The write to the disk that reclaim comes at.
    wanted_at: Option<usize>,
    /// What the disk was given: the first page of each write, and how many.
    writes: RefCell<Vec<(u64, usize)>>,
}

const RUN: u64 = WRITE_RUN as u64;

impl WrittenBack {
    /// A file of `runs` runs of pages that are still to be written back, as
    /// `set` has it otherwise.
    fn new(runs: u64, set: impl FnOnce(&mut WrittenBack)) -> Rc<WrittenBack> {
        let mut it = WrittenBack {
            cache: FileCache::new(0, 0),
            short: true,
            fail: &[],
            wanted_at: None,
            writes: RefCell::default(),
        };
        set(&mut it);
        set_room();
        let data = std::vec![7; (runs * RUN * PAGE) as usize];
        assert_eq!(it.cache.write(0, &Slice(&data), &it), Ok(data.len()));
        let it = Rc::new(it);
        run_on(it.clone());
        it
    }
}

impl Machine for WrittenBack {
    fn is_short(&self) -> bool {
        self.short
    }
}

impl Backing for WrittenBack {
    fn persistent(&self) -> bool {
        true
    }

    fn write_pages(&self, index: u64, pages: &[&radix_block::Page], _: usize) -> Result<()> {
        let mut writes = self.writes.borrow_mut();
        assert!(HOLDS.get());
        let write = writes.len();
        writes.push((index, pages.len()));
        if self.wanted_at == Some(write) {
            assert_eq!(reclaim(&self.cache, self), None, "the sync holds the cache");
        }
        if self.fail.contains(&write) { Err(Error::Io) } else { Ok(()) }
    }

    fn reserve(&self, _: u64) -> Result<()> {
        assert!(HOLDS.get());
        Ok(())
    }

    fn truncate(&self, _: u64) -> Result<()> {
        assert!(HOLDS.get());
        Ok(())
    }
}

#[test]
fn what_a_sync_wrote_can_go_before_it_ends() {
    for (short, left) in [(true, 2), (false, 4)] {
        let file = WrittenBack::new(4, |file| {
            file.short = short;
            file.wanted_at = Some(1);
        });
        assert_eq!(file.cache.sync(&*file), Ok(()));
        let runs: Vec<_> = (0..4).map(|run| (run * RUN, WRITE_RUN)).collect();
        assert_eq!(*file.writes.borrow(), runs);
        // The two runs on the disk by then went, and the two after them did
        // not: had they gone at the end, all four would have.
        assert_eq!(file.cache.pages(), left * WRITE_RUN);
    }
}

#[test]
fn a_run_that_memory_was_short_for_is_written_again() {
    let file = WrittenBack::new(3, |file| file.fail = &[0, 3]);
    assert_eq!(file.cache.sync(&*file), Ok(()));
    let first: Vec<_> = file.writes.borrow().iter().map(|&(first, _)| first).collect();
    assert_eq!(first, [0, 0, RUN, 2 * RUN, 2 * RUN]);
    assert!(!file.cache.is_dirty());
}

#[test]
fn a_disk_that_fails_is_asked_once_more_at_most() {
    // Memory is short, and the disk fails for another reason.
    let file = WrittenBack::new(3, |file| file.fail = &[0, 1, 2]);
    assert_eq!(file.cache.sync(&*file), Err(Error::Io));
    let first: Vec<_> = file.writes.borrow().iter().map(|&(first, _)| first).collect();
    assert_eq!(first, [0, 0, RUN, 2 * RUN]);
    assert_eq!(file.cache.dirty_pages(), 2 * WRITE_RUN);
    // Memory is not short, so that it was not for want of it.
    let file = WrittenBack::new(2, |file| {
        file.short = false;
        file.fail = &[0];
    });
    assert_eq!(file.cache.sync(&*file), Err(Error::Io));
    assert_eq!(*file.writes.borrow(), [(0, WRITE_RUN), (RUN, WRITE_RUN)]);
    assert_eq!(file.cache.dirty_pages(), WRITE_RUN);
}
