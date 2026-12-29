// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that has a file mapped, for the tests on the host: its page
//! table, and what its CPU keeps of the table until it is told to drop it.
//! A filesystem's tests store to its files with one as a program would.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::vec::Vec;

use radix_block::mem::CachePage;
use radix_hw::{fake_memory, fake_memory_write};

use super::{AROUND, Ask, Entries, FrameOf, MapFile, Mapped, PAGE, Window};
use crate::{Access, Error, FileSystem, KArc, Kind, NodeRef, Result, Slice, SliceMut, mem};

/// An entry of a program's page table, or what a CPU keeps of one.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// The frame it points at.
    pub phys: u64,
    /// Whether it can be stored through.
    pub write: bool,
    /// Whether it was used since the last look.
    pub used: bool,
}

/// A program's page table and its CPU's TLB, by the pages of the file.
#[derive(Default)]
pub struct Tables {
    /// The page table.
    pub entries: BTreeMap<u64, Entry>,
    /// What the CPU keeps of it.
    pub tlb: BTreeMap<u64, Entry>,
}

/// A program that has pages of a file mapped.
pub struct Program {
    shows: Range<u64>,
    tables: Mutex<Tables>,
    changes: AtomicUsize,
}

impl Program {
    /// A program that maps the pages `shows` of `file`.
    ///
    /// # Errors
    ///
    /// [`Error::NoMemory`](crate::Error::NoMemory).
    pub fn new(file: MapFile<'_>, shows: Range<u64>) -> Result<Arc<Program>> {
        let (tables, changes) = (Mutex::default(), AtomicUsize::new(0));
        let program = Arc::new(Program { shows, tables, changes });
        file.cache.windows().add(program.window()?, program.shows.clone())?;
        Ok(program)
    }

    /// A window that shows its pages.
    ///
    /// # Errors
    ///
    /// [`Error::NoMemory`](crate::Error::NoMemory).
    pub fn window(self: &Arc<Program>) -> Result<KArc<dyn Window>> {
        let window: KArc<dyn Window> = mem::arc(Shown(self.clone()))?;
        Ok(window)
    }

    /// The pages it maps.
    pub fn shows(&self) -> &Range<u64> {
        &self.shows
    }

    /// Its tables, held: neither it nor the kernel uses them meanwhile.
    pub fn tables(&self) -> MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many walks of the cache's took something from it, each a
    /// shootdown.
    pub fn changes(&self) -> usize {
        self.changes.load(Ordering::Relaxed)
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
        let mut tables = self.tables();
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
    pub fn can_store(&self, index: u64) -> bool {
        let tables = self.tables();
        [&tables.entries, &tables.tlb].iter().any(|t| t.get(&index).is_some_and(|e| e.write))
    }

    /// Whether its table has an entry for page `index`.
    pub fn has(&self, index: u64) -> bool {
        self.tables().entries.contains_key(&index)
    }

    /// Runs `access` with the frame of page `index`, as an instruction
    /// that stores to it if `write`, after a fault if need be.
    fn access(
        &self,
        file: MapFile<'_>,
        index: u64,
        write: bool,
        mut access: impl FnMut(u64),
    ) -> core::result::Result<(), Mapped> {
        loop {
            {
                let mut tables = self.tables();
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

    /// The kernel's side of a fault at page `index`, of a store if `write`.
    pub fn fault(&self, file: MapFile<'_>, index: u64, write: bool) -> Mapped {
        let around = index - index % AROUND as u64;
        let around = around.max(self.shows.start)..(around + AROUND as u64).min(self.shows.end);
        let room =
            if write { file.node.may_change().map(|()| Some(file.room())) } else { Ok(None) };
        let mut room = match room {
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

    /// Stores `data` at the byte `at` of `file`, all in one page.
    ///
    /// # Errors
    ///
    /// What the fault came to that would be a signal.
    ///
    /// # Panics
    ///
    /// When the bytes are not all in one page.
    pub fn store(
        &self,
        file: MapFile<'_>,
        at: u64,
        data: &[u8],
    ) -> core::result::Result<(), Mapped> {
        assert!(at % PAGE + data.len() as u64 <= PAGE);
        self.access(file, at / PAGE, true, |phys| fake_memory_write(phys + at % PAGE, data))
    }

    /// Loads `len` bytes from the byte `at` of `file`, all in one page.
    ///
    /// # Errors
    ///
    /// As [`Program::store`].
    ///
    /// # Panics
    ///
    /// Likewise.
    pub fn load(
        &self,
        file: MapFile<'_>,
        at: u64,
        len: usize,
    ) -> core::result::Result<Vec<u8>, Mapped> {
        assert!(at % PAGE + len as u64 <= PAGE);
        let mut data = std::vec![0; len];
        self.access(file, at / PAGE, false, |phys| fake_memory(phys + at % PAGE, &mut data))?;
        Ok(data)
    }
}

/// A [`Program`]'s window.
struct Shown(Arc<Program>);

impl Window for Shown {
    fn protect(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        let reads = |entry| Some(Entry { write: false, ..entry });
        self.0.walk(pages, frame, reads, |entry| entry.write);
    }

    fn unmap(&self, pages: Range<u64>, frame: FrameOf<'_>) {
        self.0.walk(pages, frame, |_| None, |_| true);
    }

    fn used(&self, pages: Range<u64>, frame: FrameOf<'_>) -> u64 {
        let mut tables = self.0.tables();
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
pub struct Faulting<'p>(pub &'p Program);

impl Entries for Faulting<'_> {
    fn read(&mut self, first: u64, frames: &[u64], found: u64) -> u64 {
        let mut tables = self.0.tables();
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
        let mut tables = self.0.tables();
        let old = tables.entries.insert(index, Entry { phys, write: true, used: true });
        assert!(old.is_none_or(|old| old.phys == phys), "an entry of page {index} went astray");
        true
    }
}

/// Has a program store to a file of `fs` that it maps, which this makes in
/// the directory `dir` under the name `name`, and checks that a sync of the
/// filesystem writes what was stored, and that alone. Returns the file's
/// bytes, which the disk has: a test mounts it again and compares.
///
/// # Panics
///
/// When something of that is not so.
pub fn check_stores(fs: &dyn FileSystem, dir: &NodeRef, name: &str) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..100_000u32).map(|i| (i / 7) as u8).collect();
    let node = made(dir, name, &bytes);
    let file = node.map_file().expect("a file's data can be mapped");
    let program = Program::new(file, 0..40).expect("memory");
    synced(fs, &node);
    let mut store = |at: usize, data: &[u8]| {
        program.store(file, at as u64, data).expect("a store");
        bytes[at..at + data.len()].copy_from_slice(data);
    };
    // Its time moves with the store, and a sync of the filesystem, which
    // is not told of the file, writes it.
    let before = node.stat().modified;
    store(5000, b"stored");
    assert!(node.stat().modified >= before);
    store(3 * 4096, &[0xab; 4096]);
    synced(fs, &node);
    assert!(!program.has(1), "a page that went is mapped");
    // Again, from the disk, with one store past the file's end, which the
    // disk gets nothing of.
    store(5003, b"again");
    store(99_990, b"to the end");
    program.store(file, 100_000, b"past it").expect("the rest of the last page is there");
    synced(fs, &node);
    // A cut and a growth under the mapping.
    store(50_000, b"cut");
    node.set_size(40_000).expect("a cut");
    assert_eq!(program.load(file, 50_000, 1), Err(Mapped::Past));
    node.set_size(120_000).expect("a growth");
    bytes.truncate(40_000);
    bytes.resize(120_000, 0);
    program.store(file, 110_000, b"grown").expect("a store to where it grew");
    bytes[110_000..110_005].copy_from_slice(b"grown");
    assert_eq!(read(&node), bytes);
    synced(fs, &node);
    assert_eq!(read(&node), bytes);
    bytes
}

/// Has a program store to a file of `fs` without a name, which this makes
/// in the directory `dir`, and checks that its pages are written back while
/// the program has it and are read again from the disk, and that its room
/// is free once nobody has it.
///
/// # Panics
///
/// When something of that is not so.
pub fn check_stores_without_a_name(fs: &dyn FileSystem, dir: &NodeRef) {
    fs.sync().expect("a sync");
    let free = fs.info().free;
    let mut bytes = std::vec![3; 300_000];
    let node = made(dir, "removed", &bytes);
    let file = node.map_file().expect("a file's data can be mapped");
    let program = Program::new(file, 0..74).expect("memory");
    program.store(file, 70_000, b"with a name").expect("a store");
    dir.remove("removed").expect("a removal");
    program.store(file, 80_000, b"without").expect("a store");
    bytes[70_000..70_011].copy_from_slice(b"with a name");
    bytes[80_000..80_007].copy_from_slice(b"without");
    synced(fs, &node);
    assert_eq!(read(&node), bytes);
    // Once more after its data has a place on the disk.
    program.store(file, 80_000, b"changed").expect("a store");
    bytes[80_000..80_007].copy_from_slice(b"changed");
    synced(fs, &node);
    assert_eq!(read(&node), bytes);
    // Nobody has it as the filesystem writes its last changes.
    program.store(file, 0, b"unwritten").expect("a store");
    drop(node);
    fs.sync().expect("a sync");
    fs.sync().expect("a sync");
    assert_eq!(fs.info().free, free, "a file without a name keeps room");
}

/// Checks that a file of `fs` with holes, made in the directory `dir` and
/// removed again, is read a run of pages at a time also where it reads as
/// zeros, as a program that stores to a file it only gave a size does, and
/// that each page of a run is what the file holds there.
///
/// # Panics
///
/// When something of that is not so.
pub fn check_holes_are_read_in_runs(fs: &dyn FileSystem, dir: &NodeRef) {
    const PAGES: u64 = 100;
    let node = made(dir, "holes", b"start");
    node.set_size(PAGES * PAGE).expect("a size");
    let mut bytes = std::vec![0; (PAGES * PAGE) as usize];
    bytes[..5].copy_from_slice(b"start");
    let data = std::vec![7; 2 * PAGE as usize];
    assert_eq!(node.write(40 * PAGE, &Slice(&data)), Ok(data.len()));
    bytes[40 * PAGE as usize..42 * PAGE as usize].copy_from_slice(&data);
    synced(fs, &node);
    let file = node.map_file().expect("a file's data can be mapped");
    for index in 0..PAGES {
        let mut pages: Vec<_> = (index..PAGES.min(index + 16))
            .map(|_| {
                let mut page = CachePage::new().expect("a page");
                page.bytes_mut().fill(1);
                page
            })
            .collect();
        let mut filled = Err(Error::Io);
        file.node.backing(&mut |backing| {
            filled = backing.read_run(index, &mut pages, PAGES * PAGE, &mut |_, _| true);
        });
        let filled = filled.expect("a read");
        let is_edge = [0, 39, 41, PAGES - 1].contains(&index);
        assert!(filled > 1 || is_edge, "page {index} is read alone");
        for (at, page) in (index as usize..).zip(&pages[..filled]) {
            let from = at * PAGE as usize;
            assert!(page.bytes()[..] == bytes[from..from + PAGE as usize], "page {at}");
        }
    }
    drop(node);
    dir.remove("holes").expect("a removal");
}

/// A file of `bytes` made in `dir`.
fn made(dir: &NodeRef, name: &str, bytes: &[u8]) -> NodeRef {
    let node = dir.create(name, Kind::File, Access::default_for(Kind::File)).expect("a file");
    assert_eq!(node.write(0, &Slice(bytes)), Ok(bytes.len()));
    node
}

/// Syncs `fs` and has `node`'s pages read from the disk again.
fn synced(fs: &dyn FileSystem, node: &NodeRef) {
    fs.sync().expect("a sync");
    let cache = node.map_file().expect("a file's data can be mapped").cache;
    assert!(!cache.is_dirty(), "a sync left changed pages");
    node.forget();
    assert_eq!(cache.pages(), 0);
}

/// All of `node`'s bytes.
fn read(node: &NodeRef) -> Vec<u8> {
    let mut bytes = std::vec![0; node.stat().size as usize];
    let mut done = 0;
    while done < bytes.len() {
        let read = node.read(done as u64, &mut SliceMut(&mut bytes[done..])).expect("a read");
        assert!(read > 0, "the file ends before its size");
        done += read;
    }
    bytes
}
