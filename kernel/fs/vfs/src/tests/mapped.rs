// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file's pages in the page tables of programs, which are simulated with
//! what their CPUs keep of the tables, over a disk that looks at each page
//! it is given.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::vec::Vec;

use proptest::prelude::*;
use radix_hw::{fake_memory, fake_memory_write};

use super::FakeDisk;
use crate::cache::{AROUND, Ask, Backing, Entries, FileCache, FrameOf, MapFile, Mapped, Window};
use crate::{Error, KArc, Reach, Result, Slice, SliceMut, Wanted, mem};

const PAGE: u64 = 4096;

/// An entry of a program's page table, or what a CPU keeps of one.
#[derive(Clone, Copy, Debug)]
struct Entry {
    phys: u64,
    write: bool,
    used: bool,
}

/// A program's page table and its CPU's TLB, by the pages of the file.
#[derive(Default)]
struct Tables {
    entries: BTreeMap<u64, Entry>,
    tlb: BTreeMap<u64, Entry>,
}

/// A program that has pages of a file mapped.
struct Program {
    shows: Range<u64>,
    tables: StdMutex<Tables>,
    /// How many walks changed something, each a shootdown.
    changes: AtomicUsize,
}

impl Program {
    fn new(file: &File, shows: Range<u64>) -> Arc<Program> {
        let tables = StdMutex::default();
        let program = Arc::new(Program { shows, tables, changes: AtomicUsize::new(0) });
        let window: KArc<dyn Window> = mem::arc(Shown(program.clone())).unwrap();
        file.cache.windows().add(window).unwrap();
        file.disk.programs.lock().unwrap().push(program.clone());
        program
    }

    /// Changes the entries of `pages` that point at the frame `frame`
    /// gives, and has the CPU drop what it keeps of those that changed.
    fn walk(
        &self,
        pages: Range<u64>,
        frame: FrameOf<'_>,
        change: impl Fn(Entry) -> Option<Entry>,
        changes: impl Fn(Entry) -> bool,
    ) {
        assert!(self.shows.start <= pages.start && pages.end <= self.shows.end);
        let mut tables = self.tables.lock().unwrap();
        let Tables { entries, tlb } = &mut *tables;
        let mut changed = false;
        entries.retain(|index, entry| {
            if !pages.contains(index) || frame(*index) != Some(entry.phys) || !changes(*entry) {
                return true;
            }
            changed = true;
            tlb.remove(index);
            change(*entry).inspect(|new| *entry = *new).is_some()
        });
        self.changes.fetch_add(usize::from(changed), Ordering::Relaxed);
    }

    /// Whether it could store to page `index` without a fault.
    fn can_store(&self, index: u64) -> bool {
        let tables = self.tables.lock().unwrap();
        [&tables.entries, &tables.tlb].iter().any(|t| t.get(&index).is_some_and(|e| e.write))
    }

    fn has(&self, index: u64) -> bool {
        self.tables.lock().unwrap().entries.contains_key(&index)
    }

    /// Runs `access` with the frame of page `index`, as an instruction
    /// that stores to it if `write` does, after a fault if need be.
    fn access(
        &self,
        file: &File,
        index: u64,
        write: bool,
        mut access: impl FnMut(u64),
    ) -> core::result::Result<(), Mapped> {
        loop {
            {
                let mut tables = self.tables.lock().unwrap();
                let Tables { entries, tlb } = &mut *tables;
                if tlb.get(&index).is_none_or(|kept| write && !kept.write)
                    && let Some(entry) = entries.get_mut(&index)
                {
                    entry.used = true;
                    tlb.insert(index, *entry);
                }
                if let Some(kept) = tlb.get(&index).filter(|kept| !write || kept.write) {
                    access(kept.phys);
                    return Ok(());
                }
            }
            match self.fault(file, index, write) {
                Mapped::Done { .. } => {}
                other => return Err(other),
            }
        }
    }

    /// The kernel's side of a fault at page `index`.
    fn fault(&self, file: &File, index: u64, write: bool) -> Mapped {
        let file: &dyn MapFile = file;
        let around = index / 16 * 16;
        let around = around.max(self.shows.start)..(around + 16).min(self.shows.end);
        let mut room = match write.then(|| file.room()).transpose() {
            Ok(room) => room,
            Err(err) => return Mapped::Failed(err),
        };
        for round in 0.. {
            let ask = Ask { index, write, around: around.clone(), wait: round == 8 };
            let mapped = file.map(&ask, room.as_mut(), &mut Faulting(self));
            if mapped != Mapped::Later {
                return mapped;
            }
            if let Err(err) = file.fetch(index) {
                return Mapped::Failed(err);
            }
        }
        unreachable!("a fault that waits ends");
    }

    fn store(&self, file: &File, at: u64, data: &[u8]) -> core::result::Result<(), Mapped> {
        assert!(at % PAGE + data.len() as u64 <= PAGE);
        self.access(file, at / PAGE, true, |phys| fake_memory_write(phys + at % PAGE, data))
    }

    fn load(&self, file: &File, at: u64, len: usize) -> core::result::Result<Vec<u8>, Mapped> {
        assert!(at % PAGE + len as u64 <= PAGE);
        let mut data = std::vec![0; len];
        self.access(file, at / PAGE, false, |phys| fake_memory(phys + at % PAGE, &mut data))?;
        Ok(data)
    }
}

/// A [`Program`]'s window.
struct Shown(Arc<Program>);

impl Window for Shown {
    fn pages(&self) -> Range<u64> {
        self.0.shows.clone()
    }

    fn protect(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        let reads = |entry| Some(Entry { write: false, ..entry });
        self.0.walk(pages, frame, reads, |entry| entry.write);
    }

    fn unmap(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        self.0.walk(pages, frame, |_| None, |_| true);
    }

    fn used(&self, pages: Range<u64>, frame: FrameOf<'_>) -> u64 {
        let mut tables = self.0.tables.lock().unwrap();
        let mut used = 0;
        for index in pages.clone() {
            if let Some(entry) = tables.entries.get_mut(&index)
                && frame(index) == Some(entry.phys)
                && core::mem::take(&mut entry.used)
            {
                used |= 1 << (index - pages.start);
            }
        }
        used
    }
}

/// The page table of a [`Program`] as its fault fills it.
struct Faulting<'p>(&'p Program);

impl Entries for Faulting<'_> {
    fn read(&mut self, first: u64, frames: &[u64], found: u64) -> u64 {
        let mut tables = self.0.tables.lock().unwrap();
        let mut mapped = 0;
        for (i, &phys) in frames.iter().enumerate().filter(|(i, _)| found & (1 << i) != 0) {
            let index = first + i as u64;
            assert!(self.0.shows.contains(&index));
            tables.entries.entry(index).or_insert_with(|| {
                mapped |= 1 << i;
                Entry { phys, write: false, used: false }
            });
        }
        mapped
    }

    fn write(&mut self, index: u64, phys: u64) -> bool {
        let mut tables = self.0.tables.lock().unwrap();
        let old = tables.entries.insert(index, Entry { phys, write: true, used: true });
        assert!(old.is_none_or(|old| old.phys == phys), "an entry of page {index} went astray");
        true
    }
}

/// A [`FakeDisk`], or without `persistent` the room of a tmpfs, with room
/// for so many changed pages, that no program may change a page of while
/// it takes it.
struct Disk {
    persistent: bool,
    disk: FakeDisk,
    room: StdMutex<usize>,
    write_fails: AtomicBool,
    programs: StdMutex<Vec<Arc<Program>>>,
}

impl Backing for Disk {
    fn persistent(&self) -> bool {
        self.persistent
    }

    fn read_page(&self, index: u64, page: &mut radix_block::Page, len: usize) -> Result<()> {
        self.disk.read_page(index, page, len)
    }

    fn write_pages(&self, index: u64, pages: &[&radix_block::Page], len: usize) -> Result<()> {
        assert!(self.persistent, "a page of a tmpfs is written back");
        for index in index..index + pages.len() as u64 {
            for program in &*self.programs.lock().unwrap() {
                assert!(!program.can_store(index), "page {index} may change as it is written");
            }
        }
        let past = pages.last().map_or(&[][..], |page| &page.bytes()[len..]);
        assert!(past.iter().all(|&byte| byte == 0), "bytes past the end go to the disk");
        if self.write_fails.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        for (i, page) in pages.iter().enumerate() {
            let len = if i + 1 == pages.len() { len } else { 4096 };
            self.disk.write_page(index + i as u64, page, len)?;
        }
        Ok(())
    }

    fn reserve(&self, size: u64) -> Result<()> {
        self.disk.reserve(size)
    }

    fn reserve_pages(&self, pages: usize) -> Result<()> {
        let mut room = self.room.lock().unwrap();
        *room = room.checked_sub(pages).ok_or(Error::NoSpace)?;
        Ok(())
    }

    fn release_pages(&self, pages: usize) {
        *self.room.lock().unwrap() += pages;
    }

    fn zero(&self, from: u64, to: u64) -> Result<()> {
        self.disk.zero(from, to)
    }

    fn truncate(&self, size: u64) -> Result<()> {
        self.disk.truncate(size)
    }
}

/// How many changed pages a [`Disk`] has room for.
const ROOM: usize = 64;

struct File {
    cache: FileCache,
    disk: Disk,
    pins: AtomicUsize,
    /// Whether there is no memory to note that it changed.
    pin_fails: AtomicBool,
}

impl File {
    /// A file on a disk, or in a tmpfs if not `persistent`, that holds
    /// `data`, none of it in memory if it is on a disk.
    fn new(persistent: bool, data: &[u8]) -> File {
        let file = File {
            cache: FileCache::new(0, 0),
            disk: Disk {
                persistent,
                disk: FakeDisk { limit: 1 << 20, ..FakeDisk::default() },
                room: StdMutex::new(ROOM),
                write_fails: AtomicBool::new(false),
                programs: StdMutex::default(),
            },
            pins: AtomicUsize::new(0),
            pin_fails: AtomicBool::new(false),
        };
        file.write(0, data);
        file.cache.sync(&file.disk).unwrap();
        file.cache.forget(&file.disk);
        file
    }

    fn write(&self, at: u64, data: &[u8]) {
        assert_eq!(self.cache.write(at, &Slice(data), &self.disk), Ok(data.len()));
    }

    fn read(&self, at: u64, len: usize) -> Vec<u8> {
        let mut out = std::vec![0; len];
        let read = self.cache.read(at, &mut SliceMut(&mut out), &self.disk).unwrap();
        out.truncate(read);
        out
    }

    /// The first `len` bytes of page `index` as the disk has them.
    fn on_disk(&self, index: u64, len: usize) -> Vec<u8> {
        self.disk.disk.pages.lock().unwrap()[&index][..len].to_vec()
    }

    /// Goes through its pages as reclaim does, for `pages` of them, in as
    /// many passes as that takes; returns how many went.
    fn reclaim(&self, pages: usize) -> usize {
        let mut wanted = Wanted::new(pages);
        loop {
            self.cache.shrink(&mut wanted, &self.disk);
            if !wanted.reach_further() {
                return wanted.dropped();
            }
        }
    }

    /// Checks that no program sees a page that the cache does not hold,
    /// nor can store to one that is not dirty, and that the room taken is
    /// that of the dirty pages.
    fn check(&self) {
        for program in &*self.disk.programs.lock().unwrap() {
            let tables = program.tables.lock().unwrap();
            for (&index, entry) in tables.entries.iter().chain(&tables.tlb) {
                let (phys, dirty) = self.cache.frame_of(index).expect("a page that went is mapped");
                assert_eq!(phys, entry.phys, "page {index} is mapped from another frame");
                assert!(dirty || !entry.write, "a clean page {index} can be stored to");
                assert!(index * PAGE < self.cache.size(), "page {index} is past the end");
            }
        }
        assert_eq!(ROOM - *self.disk.room.lock().unwrap(), self.cache.dirty_pages());
    }
}

impl MapFile for File {
    fn cache(&self) -> &FileCache {
        &self.cache
    }

    fn backing(&self, with: &mut dyn FnMut(&dyn Backing)) {
        with(&self.disk);
    }

    fn may_change(&self) -> Result<()> {
        Ok(())
    }

    fn pin(&self) -> bool {
        self.pins.fetch_add(1, Ordering::Relaxed);
        !self.pin_fails.load(Ordering::Relaxed)
    }
}

/// Memory of a program to copy to and from frames in one copy, whose pages
/// are all there.
struct Direct<'a>(&'a mut [u8]);

impl crate::Out for Direct<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn put(&mut self, _: usize, _: &[u8]) -> Result<()> {
        panic!("a page that a program can store to was lent as a slice");
    }

    fn put_frames_now(&mut self, at: usize, phys: u64, len: usize) -> Option<Result<bool>> {
        fake_memory(phys, &mut self.0[at..at + len]);
        Some(Ok(true))
    }
}

impl crate::In for Direct<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&self, _: usize, _: &mut [u8]) -> Result<()> {
        panic!("a page that a program can store to was lent as a slice");
    }

    fn get_frames_now(&self, at: usize, phys: u64, len: usize) -> Option<Result<bool>> {
        fake_memory_write(phys, &self.0[at..at + len]);
        Some(Ok(true))
    }
}

#[test]
fn programs_reads_and_writes_see_one_another_at_once() {
    for persistent in [true, false] {
        let file = File::new(persistent, &[1; 3 * 4096]);
        let (one, other) = (Program::new(&file, 0..3), Program::new(&file, 1..2));
        assert_eq!(other.load(&file, 5000, 4), Ok(std::vec![1; 4]));
        one.store(&file, 5000, b"abc").unwrap();
        assert_eq!(other.load(&file, 5000, 4), Ok(b"abc\x01".to_vec()));
        assert_eq!(file.read(4999, 5), b"\x01abc\x01");
        // A write over it, through a copy and from frame to frame.
        file.write(5001, b"XY");
        assert_eq!(one.load(&file, 5000, 4), Ok(b"aXY\x01".to_vec()));
        let mut direct = *b"frames";
        assert_eq!(file.cache.write(5001, &Direct(&mut direct), &file.disk), Ok(6));
        assert_eq!(other.load(&file, 5000, 8), Ok(b"aframes\x01".to_vec()));
        let mut direct = [0; 7];
        assert_eq!(file.cache.read(5000, &mut Direct(&mut direct), &file.disk), Ok(7));
        assert_eq!(&direct, b"aframes");
        file.check();
    }
}

#[test]
fn a_page_is_held_still_while_it_is_written_and_dirty_again_after_the_next_store() {
    let file = File::new(true, &[0; 8 * 4096]);
    let (one, other) = (Program::new(&file, 0..8), Program::new(&file, 0..8));
    for index in 2..6 {
        one.store(&file, index * PAGE, b"first").unwrap();
    }
    other.store(&file, 3 * PAGE + 100, b"first").unwrap();
    assert_eq!(file.cache.dirty_pages(), 4);
    let pins = file.pins.load(Ordering::Relaxed);
    // The disk looks at the entries as it takes the pages.
    file.cache.sync(&file.disk).unwrap();
    assert!((2..6).all(|index| one.has(index) && !one.can_store(index)));
    // One walk took them all from a program.
    assert_eq!(one.changes.load(Ordering::Relaxed), 1);
    assert!(!file.cache.is_dirty());
    file.check();
    // A sync with nothing to write walks no window.
    file.cache.sync(&file.disk).unwrap();
    assert_eq!(one.changes.load(Ordering::Relaxed), 1);
    file.cache.set_modified(7);
    assert_eq!(one.fault(&file, 3, true), Mapped::Done { dirtied: true });
    assert_eq!(other.fault(&file, 3, true), Mapped::Done { dirtied: false });
    // The file is one to write back again, and its time moved.
    assert_eq!(file.pins.load(Ordering::Relaxed), pins + 2);
    assert_ne!(file.cache.modified(), 7);
    one.store(&file, 3 * PAGE, b"after").unwrap();
    assert_eq!(file.on_disk(3, 5), b"first");
    file.cache.sync(&file.disk).unwrap();
    assert_eq!(file.on_disk(3, 105)[100..], *b"first");
    assert_eq!(file.on_disk(3, 5), b"after");
}

#[test]
fn a_page_that_could_not_be_written_stays_dirty_and_is_written_by_the_next_sync() {
    let file = File::new(true, &[0; 4096]);
    let program = Program::new(&file, 0..1);
    program.store(&file, 0, b"kept").unwrap();
    file.disk.write_fails.store(true, Ordering::Relaxed);
    assert_eq!(file.cache.sync(&file.disk), Err(Error::Io));
    assert_eq!(file.cache.dirty_pages(), 1);
    assert_eq!(file.cache.sync(&file.disk), Err(Error::Io));
    program.store(&file, 4, b"too").unwrap();
    file.disk.write_fails.store(false, Ordering::Relaxed);
    file.cache.sync(&file.disk).unwrap();
    assert_eq!(file.on_disk(0, 7), b"kepttoo");
    file.check();
}

#[test]
fn what_is_stored_past_the_end_never_comes_into_the_file() {
    for persistent in [true, false] {
        let file = File::new(persistent, &[1; 100]);
        let program = Program::new(&file, 0..4);
        let junk = |at| program.store(&file, at, b"junk").unwrap();
        // The program sees it, and a sync gives the disk none of it.
        junk(200);
        assert_eq!(program.load(&file, 200, 4), Ok(b"junk".to_vec()));
        file.cache.sync(&file.disk).unwrap();
        // A file that grows by a new size, or by a write further on.
        junk(200);
        file.cache.set_size(6000, &file.disk).unwrap();
        assert_eq!(file.read(100, 5900), [0; 5900]);
        file.cache.set_size(100, &file.disk).unwrap();
        junk(200);
        file.write(300, b"x");
        assert_eq!(file.read(100, 200), [0; 200]);
        // A cut zeroes the rest of the last page too, of which a program
        // sees no more than that.
        program.store(&file, 100, b"inside").unwrap();
        file.cache.set_size(100, &file.disk).unwrap();
        assert_eq!(program.load(&file, 100, 6), Ok(std::vec![0; 6]));
        file.check();
    }
}

#[test]
fn a_cut_takes_the_pages_past_the_new_end_from_every_program() {
    for persistent in [true, false] {
        let file = File::new(persistent, &[1; 5 * 4096]);
        let (one, other) = (Program::new(&file, 0..8), Program::new(&file, 3..5));
        one.store(&file, 3 * PAGE, b"gone").unwrap();
        one.store(&file, 2 * PAGE, b"kept").unwrap();
        other.load(&file, 4 * PAGE, 1).unwrap();
        file.cache.set_size(2 * PAGE + 10, &file.disk).unwrap();
        file.check();
        assert_eq!(one.load(&file, 3 * PAGE, 1), Err(Mapped::Past));
        assert_eq!(other.store(&file, 3 * PAGE, b"x"), Err(Mapped::Past));
        assert_eq!(one.load(&file, 2 * PAGE, 4), Ok(b"kept".to_vec()));
        // The file grows over the addresses again.
        file.cache.set_size(4 * PAGE, &file.disk).unwrap();
        assert_eq!(one.load(&file, 3 * PAGE, 4), Ok(std::vec![0; 4]));
        other.store(&file, 3 * PAGE, b"new").unwrap();
        assert_eq!(file.read(3 * PAGE, 3), b"new");
        file.check();
    }
}

#[test]
fn pages_replaced_on_the_disk_are_read_from_there() {
    let file = File::new(true, &[1; 4 * 4096]);
    let program = Program::new(&file, 0..4);
    for index in 0..4 {
        program.load(&file, index * PAGE, 1).unwrap();
    }
    let _held = file.cache.hold(false);
    file.disk.disk.pages.lock().unwrap().insert(2, std::vec![9; 4096]);
    file.cache.replaced(2 * PAGE, 3 * PAGE, 4 * PAGE, &file.disk);
    file.check();
    assert_eq!([0, 1, 2, 3].map(|index| program.has(index)), [true, true, false, true]);
    assert_eq!(program.load(&file, 2 * PAGE, 2), Ok(std::vec![9; 2]));
}

#[test]
fn reclaim_takes_pages_that_programs_use_last() {
    let file = File::new(true, &[1; 12 * 4096]);
    let program = Program::new(&file, 0..6);
    assert_eq!(file.read(0, 12 * 4096).len(), 12 * 4096);
    // Every page of the window comes with the first fault, and pages 0, 1
    // and 5 are used.
    program.load(&file, 0, 1).unwrap();
    assert!((0..6).all(|index| program.has(index)));
    program.load(&file, PAGE, 1).unwrap();
    program.store(&file, 5 * PAGE, b"dirty").unwrap();
    // The pages no program has go first, however many are wanted of them.
    assert_eq!(file.reclaim(6), 6);
    assert!((0..6).all(|index| program.has(index)));
    // Then those it did not use since the last look.
    assert_eq!(file.reclaim(usize::MAX), 3);
    assert_eq!([0, 1, 2, 5].map(|index| program.has(index)), [true, true, false, true]);
    file.check();
    // One used again is spared once more, the other goes. What the CPU
    // kept is no use of the table's: it was dropped with nothing.
    program.tables.lock().unwrap().tlb.clear();
    program.load(&file, PAGE, 1).unwrap();
    assert_eq!(file.reclaim(usize::MAX), 1);
    assert!(!program.has(0) && program.has(1));
    // With nothing else to take, those in use go; a dirty page stays.
    program.tables.lock().unwrap().tlb.clear();
    program.load(&file, PAGE, 1).unwrap();
    assert_eq!(file.reclaim(usize::MAX), 1);
    assert!(!program.has(1) && program.has(5));
    assert_eq!(file.reclaim(usize::MAX), 0);
    file.check();
    assert_eq!(program.load(&file, 0, 1), Ok(std::vec![1]));
}

#[test]
fn a_pass_reaches_further_only_for_pages_that_were_left() {
    let mut wanted = Wanted::new(10);
    assert_eq!(wanted.reach(), Reach::Unmapped);
    assert!(!wanted.reach_further());
    wanted.leave_mapped();
    assert!(wanted.reach_further());
    assert_eq!(wanted.reach(), Reach::Unused);
    wanted.count(1);
    wanted.leave_mapped();
    assert!(!wanted.reach_further(), "pages in use go though others went");
    let mut wanted = Wanted::new(1);
    wanted.leave_mapped();
    wanted.count(1);
    assert!(!wanted.reach_further(), "a pass for no page");
}

#[test]
fn an_entry_that_became_something_else_s_is_passed_over() {
    let file = File::new(true, &[1; 4096]);
    let program = Program::new(&file, 0..1);
    program.store(&file, 0, b"x").unwrap();
    // Its addresses show other memory by now.
    let entry = Entry { phys: 0x1000, write: true, used: true };
    let mut tables = program.tables.lock().unwrap();
    tables.tlb.clear();
    tables.entries.insert(0, entry);
    drop(tables);
    file.disk.programs.lock().unwrap().clear();
    file.cache.sync(&file.disk).unwrap();
    file.cache.forget(&file.disk);
    assert_eq!(file.cache.pages(), 0);
    let tables = program.tables.lock().unwrap();
    assert!(tables.entries[&0].write && tables.entries[&0].phys == 0x1000);
}

#[test]
fn a_window_that_went_is_walked_no_more() {
    let file = File::new(true, &[1; 4096]);
    let windows = file.cache.windows();
    let program = Program::new(&file, 0..1);
    let add = || {
        let window: KArc<dyn Window> = mem::arc(Shown(program.clone())).unwrap();
        windows.add(window).unwrap()
    };
    let (first, second) = (add(), add());
    assert!(second > first);
    assert_eq!(Arc::strong_count(&program), 5);
    windows.remove(first);
    // A number is a window's alone, and removed once.
    windows.remove(first);
    assert!(add() > second);
    windows.remove(second);
    assert_eq!(Arc::strong_count(&program), 4);
}

#[test]
fn a_fault_that_would_wait_asks_to_be_made_again() {
    let file = File::new(true, &[1; 2 * 4096]);
    let program = Program::new(&file, 0..3);
    let mapped: &dyn MapFile = &file;
    let ask = |index, wait| {
        let ask = Ask { index, write: false, around: index..index + 1, wait };
        mapped.map(&ask, None, &mut Faulting(&program))
    };
    // Its page has to be read from the disk.
    assert_eq!(ask(0, false), Mapped::Later);
    mapped.fetch(0).unwrap();
    assert_eq!(ask(0, false), Mapped::Done { dirtied: false });
    // With `wait` it reads the page itself.
    assert_eq!(ask(1, true), Mapped::Done { dirtied: false });
    assert_eq!(ask(2, false), Mapped::Past);
    assert_eq!(mapped.fetch(2), Ok(()));
    assert_eq!(file.cache.pages(), 2);
    // The cache is in use, as while the disk takes its pages.
    file.cache.forget(&file.disk);
    let locked = AtomicBool::new(false);
    struct Asks<'a>(&'a dyn Fn() -> Mapped, &'a AtomicBool);
    impl crate::Out for Asks<'_> {
        fn len(&self) -> usize {
            1
        }

        fn put(&mut self, _: usize, _: &[u8]) -> Result<()> {
            assert_eq!(self.0(), Mapped::Later);
            self.1.store(true, Ordering::Relaxed);
            Ok(())
        }
    }
    let asks = || ask(0, false);
    assert_eq!(file.cache.read(0, &mut Asks(&asks, &locked), &file.disk), Ok(1));
    assert!(locked.load(Ordering::Relaxed));
}

#[test]
fn a_store_needs_room_on_the_disk_and_gives_back_what_it_did_not_use() {
    let file = File::new(true, &[1; 3 * 4096]);
    let program = Program::new(&file, 0..3);
    *file.disk.room.lock().unwrap() = 1;
    program.store(&file, 0, b"a").unwrap();
    assert_eq!(program.store(&file, PAGE, b"b"), Err(Mapped::Failed(Error::NoSpace)));
    // The page stays as it was, to be read, and the dirty one is stored to.
    assert_eq!(program.load(&file, PAGE, 1), Ok(std::vec![1]));
    program.store(&file, 1, b"a").unwrap();
    file.cache.sync(&file.disk).unwrap();
    assert_eq!(*file.disk.room.lock().unwrap(), 1);
    // Room taken for a page past the end, or one that is dirty already.
    assert_eq!(program.store(&file, 3 * PAGE, b"c"), Err(Mapped::Past));
    *file.disk.room.lock().unwrap() = ROOM;
    program.store(&file, 0, b"a").unwrap();
    assert_eq!(program.fault(&file, 0, true), Mapped::Done { dirtied: false });
    file.check();
    // Without memory to note the file, no store goes on.
    file.pin_fails.store(true, Ordering::Relaxed);
    assert_eq!(program.store(&file, PAGE, b"b"), Err(Mapped::Failed(Error::NoMemory)));
    assert_eq!(file.cache.dirty_pages(), 1);
    assert!(!program.can_store(1));
    file.check();
}

#[test]
fn a_hole_of_a_file_without_a_disk_becomes_a_page_that_is_charged() {
    let file = File::new(false, &[]);
    file.cache.set_size(3 * PAGE, &file.disk).unwrap();
    let program = Program::new(&file, 0..3);
    *file.disk.room.lock().unwrap() = 2;
    assert_eq!(program.load(&file, PAGE, 3), Ok(std::vec![0; 3]));
    assert_eq!(file.cache.pages(), 1);
    program.store(&file, 0, b"x").unwrap();
    assert_eq!(program.load(&file, 2 * PAGE, 1), Err(Mapped::Failed(Error::NoSpace)));
    // A read of the hole makes no page.
    assert_eq!(file.read(2 * PAGE, 2), [0; 2]);
    assert_eq!(*file.disk.room.lock().unwrap(), 0);
    file.cache.set_size(0, &file.disk).unwrap();
    assert_eq!(*file.disk.room.lock().unwrap(), 2);
}

#[test]
fn a_load_maps_the_pages_about_it_that_are_in_memory() {
    let file = File::new(true, &[1; 40 * 4096]);
    let program = Program::new(&file, 1..40);
    file.read(6 * PAGE, 1);
    program.load(&file, 5 * PAGE, 1).unwrap();
    let mapped: Vec<u64> = (0..40).filter(|&index| program.has(index)).collect();
    assert_eq!(mapped, [5, 6]);
    // Only as many as one fault takes, and none past the end.
    file.read(0, 40 * 4096);
    file.cache.set_size(38 * PAGE, &file.disk).unwrap();
    program.load(&file, 36 * PAGE, 1).unwrap();
    let mapped: Vec<u64> = (0..40).filter(|&index| program.has(index)).collect();
    assert_eq!(mapped, [5, 6, 32, 33, 34, 35, 36, 37]);
    assert_eq!(AROUND, 16);
    file.check();
}

#[test]
fn a_page_that_a_failed_write_left_past_the_end_is_not_mapped() {
    /// A buffer that is not the program's.
    struct Bad;
    impl crate::In for Bad {
        fn len(&self) -> usize {
            10
        }

        fn get(&self, _: usize, _: &mut [u8]) -> Result<()> {
            Err(Error::BadAddress)
        }
    }
    let file = File::new(true, &[1; 100]);
    let program = Program::new(&file, 0..4);
    assert_eq!(file.cache.write(5000, &Bad, &file.disk), Err(Error::BadAddress));
    assert_eq!((file.cache.size(), file.cache.pages()), (100, 2));
    program.load(&file, 0, 1).unwrap();
    assert!(program.has(0) && !program.has(1));
    file.check();
}

#[test]
fn stores_while_the_kernel_syncs_reclaims_and_reads_are_all_kept() {
    const PAGES: u64 = 8;
    const ROUNDS: u32 = 400;
    let file = File::new(true, &[0; PAGES as usize * 4096]);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Each program counts up in a word of its own in every page.
        let programs: Vec<_> = (0..3u64)
            .map(|n| {
                let program = Program::new(&file, 0..PAGES);
                let file = &file;
                scope.spawn(move || {
                    for round in 1..=ROUNDS {
                        for index in 0..PAGES {
                            let at = index * PAGE + n * 4;
                            let kept = program.load(file, at, 4).unwrap();
                            assert_eq!(kept, (round - 1).to_le_bytes(), "page {index}");
                            program.store(file, at, &round.to_le_bytes()).unwrap();
                        }
                    }
                })
            })
            .collect();
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                file.cache.sync(&file.disk).unwrap();
                file.reclaim(3);
                file.cache.forget(&file.disk);
            }
        });
        for program in programs {
            program.join().unwrap();
        }
        done.store(true, Ordering::Relaxed);
    });
    file.cache.sync(&file.disk).unwrap();
    file.check();
    for index in 0..PAGES {
        assert_eq!(file.on_disk(index, 12), [ROUNDS.to_le_bytes(); 3].concat());
    }
}

/// What a program, a call or the kernel does with a file.
#[derive(Clone, Debug)]
enum Op {
    Store(usize, u64, Vec<u8>),
    Load(usize, u64, usize),
    Write(u64, Vec<u8>),
    Read(u64, usize),
    SetSize(u64),
    Sync(bool),
    Reclaim(usize),
    Forget,
}

proptest! {
    /// A file that two programs have mapped, on a disk or in a tmpfs,
    /// matches a plain vector whatever is stored, written, cut, synced or
    /// dropped when.
    #[test]
    fn a_mapped_file_matches_a_model(persistent in any::<bool>(), ops in proptest::collection::vec(prop_oneof![
        5 => (0..2usize, 0u64..45_000, proptest::collection::vec(any::<u8>(), 1..200))
            .prop_map(|(p, at, data)| Op::Store(p, at, data)),
        4 => (0..2usize, 0u64..45_000, 1..200usize).prop_map(|(p, at, len)| Op::Load(p, at, len)),
        3 => (0u64..40_000, proptest::collection::vec(any::<u8>(), 1..5000))
            .prop_map(|(at, data)| Op::Write(at, data)),
        2 => (0u64..45_000, 1..9000usize).prop_map(|(at, len)| Op::Read(at, len)),
        2 => (0u64..45_000).prop_map(Op::SetSize),
        2 => any::<bool>().prop_map(Op::Sync),
        2 => (1..12usize).prop_map(Op::Reclaim),
        1 => Just(Op::Forget),
    ], 1..60)) {
        let file = File::new(persistent, &[]);
        let programs = [Program::new(&file, 0..12), Program::new(&file, 2..9)];
        let mut model: Vec<u8> = Vec::new();
        for op in ops {
            match op {
                Op::Store(p, at, mut data) => {
                    data.truncate((PAGE - at % PAGE) as usize);
                    let program = &programs[p];
                    if !program.shows.contains(&(at / PAGE)) {
                        continue;
                    }
                    let stored = program.store(&file, at, &data);
                    if at / PAGE * PAGE >= model.len() as u64 {
                        prop_assert_eq!(stored, Err(Mapped::Past));
                        continue;
                    }
                    prop_assert_eq!(stored, Ok(()));
                    for (byte, new) in model.iter_mut().skip(at as usize).zip(data) {
                        *byte = new;
                    }
                }
                Op::Load(p, at, len) => {
                    let len = len.min((PAGE - at % PAGE) as usize);
                    let program = &programs[p];
                    if !program.shows.contains(&(at / PAGE)) {
                        continue;
                    }
                    let loaded = program.load(&file, at, len);
                    if at / PAGE * PAGE >= model.len() as u64 {
                        prop_assert_eq!(loaded, Err(Mapped::Past));
                        continue;
                    }
                    let inside = model.len().saturating_sub(at as usize).min(len);
                    let at = (at as usize).min(model.len());
                    prop_assert_eq!(&loaded.unwrap()[..inside], &model[at..at + inside]);
                }
                Op::Write(at, data) => {
                    file.write(at, &data);
                    let end = at as usize + data.len();
                    model.resize(model.len().max(end), 0);
                    model[at as usize..end].copy_from_slice(&data);
                }
                Op::Read(at, len) => {
                    let start = (at as usize).min(model.len());
                    let end = (start + len).min(model.len());
                    let want = if at as usize > model.len() { &[][..] } else { &model[start..end] };
                    prop_assert_eq!(file.read(at, len), want);
                }
                Op::SetSize(size) => {
                    file.cache.set_size(size, &file.disk).unwrap();
                    model.resize(size as usize, 0);
                }
                Op::Sync(fails) => {
                    file.disk.write_fails.store(fails, Ordering::Relaxed);
                    let synced = file.cache.sync(&file.disk);
                    prop_assert!(synced.is_ok() || fails);
                    file.disk.write_fails.store(false, Ordering::Relaxed);
                }
                Op::Reclaim(pages) => {
                    file.reclaim(pages);
                }
                Op::Forget => file.cache.forget(&file.disk),
            }
            file.check();
        }
        file.cache.sync(&file.disk).unwrap();
        file.cache.forget(&file.disk);
        file.check();
        prop_assert_eq!(file.cache.pages() == 0 || !persistent, true);
        prop_assert_eq!(file.read(0, 50_000), model);
    }
}
