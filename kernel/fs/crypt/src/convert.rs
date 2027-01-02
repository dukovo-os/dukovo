// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A filesystem being encrypted in place while it is used (ADR 0982): a
//! block device that reads and writes each part of it where it is now,
//! plain or encrypted, while [`Converting::step`] moves it a piece at a
//! time. [`crate::record`] has the layout.
//!
//! **A step survives a power cut at any moment.** A piece is encrypted into
//! a place where nothing is yet, and made durable there; then the record
//! that says so is made durable; only then are writes sent to the new
//! place, and only the steps after it write over the old one. So whichever
//! record the disk has, everything is where it says.
//!
//! **Requests go on meanwhile.** Writes to the piece that is moving wait
//! for it; reads of it, and all else, do not. Each request holds one of the
//! [`GATES`] from before it looks at the map until the disk is done with
//! it, so passing through every gate once after the map changed
//! ([`Converting::drain`]) waits for all that still went by the old one.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use radix_block::mem::{self, CachePage, KBox, KVec};
use radix_block::{
    BlockDevice, Converted, DeviceRef, Error, Health, Info, Page, SECTOR, Segment, SegmentMut,
    SelfTest, SelfTestState, Write, check, check_discard,
};
use radix_sync::{Mutex, MutexGuard, SpinLock};
use zeroize::Zeroizing;

use crate::device::{Encrypted, OpenError, Spec};
use crate::record::{self, BLOCK, KEY, LEN, PLACES, Phase, Record, SHIFT};

/// How many requests go on at a time with none waiting for another.
const GATES: usize = 64;

/// The sectors of a block, and the filesystem's first that are moved last.
const UNIT: u64 = BLOCK / SECTOR;
const FRONT: u64 = SHIFT / SECTOR;

/// Where a part of the filesystem is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Plain, where it always was.
    Plain,
    /// Encrypted, at the device's end.
    Front,
    /// Encrypted, where it stays.
    Home,
}

/// What is where, in sectors of the filesystem.
#[derive(Clone, Copy)]
struct Map {
    phase: Phase,
    boundary: u64,
    size: u64,
    /// The sectors that are moving: writes to them wait.
    moving: (u64, u64),
}

impl Map {
    fn of(record: &Record, moving: (u64, u64)) -> Map {
        Map {
            phase: record.phase,
            boundary: record.boundary / SECTOR,
            size: record.size / SECTOR,
            moving,
        }
    }

    /// Where `sector` is, and the first sector after it that may be
    /// elsewhere.
    fn place(&self, sector: u64) -> (Place, u64) {
        match self.phase {
            Phase::Whole => (Place::Plain, self.size),
            Phase::Home => (Place::Home, self.size),
            Phase::Moving if sector < FRONT => (Place::Front, FRONT),
            Phase::Moving if sector < self.boundary => (Place::Plain, self.boundary),
            Phase::Moving => (Place::Home, self.size),
        }
    }

    /// Whether the `count` sectors from `sector` are moving, in part.
    fn is_moving(&self, sector: u64, count: u64) -> bool {
        sector < self.moving.1 && self.moving.0 < sector + count
    }
}

/// A filesystem being encrypted in place.
pub struct Converting {
    device: DeviceRef,
    // These and the gates are on the heap, as whoever opens one has it on
    // the kernel's stack for a while.
    front: KBox<Encrypted>,
    home: KBox<Encrypted>,
    info: Info,
    /// Authenticates the record.
    key: Zeroizing<[u8; KEY]>,
    /// The record the disk has; held for a whole step, which a write to
    /// what is moving waits for.
    record: Mutex<Record>,
    map: SpinLock<Map>,
    gates: KVec<Mutex<()>>,
    gate: AtomicUsize,
    /// Set once all is [`Phase::Home`], and the map changes no more.
    done: AtomicBool,
    /// Set once it is not known which record the disk has: writes are
    /// refused, as they could go where the next start does not look.
    stuck: AtomicBool,
    /// Set once it was locked: requests fail from then on.
    gone: AtomicBool,
}

impl Converting {
    /// The filesystem on `device` whose record its two places hold,
    /// authenticated with `mac_key`, and encrypted with XTS-AES and `key`.
    /// Fails with [`OpenError::Record`] if neither is one.
    pub fn open(
        device: DeviceRef,
        key: &[u8],
        mac_key: &[u8; KEY],
        discards: bool,
    ) -> Result<Converting, OpenError> {
        let bytes = device.info().sectors.saturating_mul(SECTOR);
        let record = Record::newest(
            read_record(&device, PLACES[0], mac_key)?,
            read_record(&device, PLACES[1], mac_key)?,
        )
        .filter(|record| record.fits(bytes))
        .ok_or(OpenError::Record)?;
        let spec = Spec {
            start: FRONT,
            sectors: record.size / SECTOR,
            first: 0,
            unit: BLOCK as u32,
            read_only: false,
            discards,
        };
        let end = (record.size + SHIFT) / SECTOR;
        let home = mem::boxed(Encrypted::open(device.clone(), spec, key)?)?;
        let front = Spec { start: end, sectors: FRONT, ..spec };
        let front = mem::boxed(Encrypted::open(device.clone(), front, key)?)?;
        let mut gates = mem::vec_with_capacity(GATES)?;
        for _ in 0..GATES {
            mem::push(&mut gates, Mutex::new(()))?;
        }
        Ok(Converting {
            info: home.info(),
            device,
            front,
            home,
            key: Zeroizing::new(*mac_key),
            map: SpinLock::new(Map::of(&record, (0, 0))),
            done: AtomicBool::new(record.phase == Phase::Home),
            record: Mutex::new(record),
            gates,
            gate: AtomicUsize::new(0),
            stuck: AtomicBool::new(false),
            gone: AtomicBool::new(false),
        })
    }

    /// Whether the processor's own instructions encrypt it.
    pub fn is_fast(&self) -> bool {
        self.home.is_fast()
    }

    /// How far it has come.
    pub fn record(&self) -> Record {
        *self.record.lock()
    }

    /// Moves the next piece, of at most `most` bytes: [`BLOCK`] at least,
    /// [`SHIFT`] at most. The first step and the last each move the
    /// filesystem's first `SHIFT` bytes instead. Returns how far it has
    /// come then. A step that fails has changed nothing.
    pub fn step(&self, most: u64) -> Result<Record, Error> {
        let mut record = self.record.lock();
        if self.gone.load(Ordering::Relaxed) || self.stuck.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        let most = (most - most % BLOCK).clamp(BLOCK, SHIFT);
        let (from, to, next) = match record.phase {
            Phase::Home => return Ok(*record),
            Phase::Whole => (0, SHIFT, Record { phase: Phase::Moving, ..*record }),
            Phase::Moving if record.boundary == SHIFT => {
                (0, SHIFT, Record { phase: Phase::Home, ..*record })
            }
            Phase::Moving => {
                let from = record.boundary.saturating_sub(most).max(SHIFT);
                (from, record.boundary, Record { boundary: from, ..*record })
            }
        };
        let next = Record { sequence: record.sequence + 1, ..next };
        // Before anything waits for the step: memory may only come free by
        // writing to this very device.
        let mut pages = mem::vec_with_capacity((most / BLOCK) as usize)?;
        for _ in 0..most / BLOCK {
            mem::push(&mut pages, CachePage::new()?)?;
        }
        let mut block = CachePage::new()?;

        self.change(Map::of(&record, (from / SECTOR, to / SECTOR)));
        let moved = self
            .carry(record.phase, from / SECTOR, to / SECTOR, &mut pages)
            .and_then(|()| self.device.flush());
        if let Err(err) = moved {
            self.change(Map::of(&record, (0, 0)));
            return Err(err);
        }
        if let Err(err) = self.keep(&next, &mut block) {
            // The disk may have taken it all the same. The one before is
            // put in its place, so that what is written from here on is
            // where the disk's newest record says.
            let again = Record { sequence: next.sequence + 2, ..*record };
            if self.keep(&again, &mut block).is_ok() {
                *record = again;
            } else {
                self.stuck.store(true, Ordering::Relaxed);
            }
            self.change(Map::of(&record, (0, 0)));
            return Err(err);
        }
        self.change(Map::of(&next, (0, 0)));
        self.done.store(next.phase == Phase::Home, Ordering::Release);
        *record = next;
        Ok(next)
    }

    /// Encrypts the sectors `from` to `to`, which are where `phase` has
    /// them, into the place they have after the step.
    fn carry(
        &self,
        phase: Phase,
        from: u64,
        to: u64,
        pages: &mut KVec<CachePage>,
    ) -> Result<(), Error> {
        let (source, target): (&dyn BlockDevice, &Encrypted) = match (phase, from < FRONT) {
            (Phase::Whole, _) => (&*self.device, &*self.front),
            (_, true) => (&*self.front, &*self.home),
            (_, false) => (&*self.device, &*self.home),
        };
        let at_once = self.info.max_segments.max(1);
        let mut at = from;
        while at < to {
            let count = (pages.len() as u64).min((to - at) / UNIT) as usize;
            let pages = &mut pages[..count];
            for (index, pages) in pages.chunks_mut(at_once).enumerate() {
                let mut parts = mem::spare_vec(pages.len())?;
                for page in pages {
                    // Room was made above, as for each list below.
                    let _ = parts.push_within_capacity(SegmentMut {
                        page,
                        offset: 0,
                        len: BLOCK as usize,
                    });
                }
                source.read(at + (index * at_once) as u64 * UNIT, &mut parts)?;
            }
            let mut parts = mem::spare_vec(pages.len())?;
            for page in pages.iter() {
                let _ =
                    parts.push_within_capacity(Segment { page, offset: 0, len: BLOCK as usize });
            }
            let mut writes = mem::spare_vec(pages.len().div_ceil(at_once))?;
            for (index, segments) in parts.chunks(at_once).enumerate() {
                let sector = at + (index * at_once) as u64 * UNIT;
                let _ = writes.push_within_capacity(Write { sector, segments, through: false });
            }
            target.write_all(&writes)?;
            at += count as u64 * UNIT;
        }
        Ok(())
    }

    /// Makes `record` durable.
    fn keep(&self, record: &Record, block: &mut CachePage) -> Result<(), Error> {
        let (start, zeros) = block.bytes_mut().split_at_mut(record::BYTES);
        start.copy_from_slice(&record.encode(&self.key));
        zeros.fill(0);
        let segment = Segment { page: block, offset: 0, len: LEN };
        self.device.write(record.place() / SECTOR, &[segment])?;
        self.device.flush()
    }

    /// Has requests go by `map`, and waits for those that went by the one
    /// before.
    fn change(&self, map: Map) {
        *self.map.lock() = map;
        for gate in &self.gates {
            drop(gate.lock());
        }
    }

    /// Enters by one of the gates, which a request holds until the disk is
    /// done with it, and looks at the map.
    fn enter(&self) -> (MutexGuard<'_, ()>, Map) {
        let gate = self.gate.fetch_add(1, Ordering::Relaxed) % GATES;
        let gate = self.gates[gate].lock();
        let map = *self.map.lock();
        (gate, map)
    }

    /// As [`Converting::enter`], for a write, once none of `ranges`, each a
    /// first sector and a count, is moving.
    fn enter_to_write(
        &self,
        ranges: &(impl Iterator<Item = (u64, u64)> + Clone),
    ) -> (MutexGuard<'_, ()>, Map) {
        loop {
            let (gate, map) = self.enter();
            if !ranges.clone().any(|(sector, count)| map.is_moving(sector, count)) {
                return (gate, map);
            }
            drop(gate);
            // The step holds it until the piece has moved.
            drop(self.record.lock());
        }
    }

    fn at(&self, place: Place) -> &dyn BlockDevice {
        match place {
            Place::Plain => &*self.device,
            Place::Front => &*self.front,
            Place::Home => &*self.home,
        }
    }

    /// Checks a request for `sector`, of parts of pages with these offsets
    /// and lengths; returns its length in sectors.
    fn check(
        &self,
        sector: u64,
        lengths: impl Iterator<Item = (usize, usize)>,
    ) -> Result<u64, Error> {
        if self.gone.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        check(self.info.sectors, UNIT, usize::MAX, sector, lengths)
    }

    fn check_write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<u64, Error> {
        if self.stuck.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        self.check(sector, segments.iter().map(|s| (s.offset, s.len)))
    }

    /// Writes `segments` from `sector` where `map` has them, through to the
    /// disk if `through`.
    fn put(
        &self,
        map: &Map,
        sector: u64,
        segments: &[Segment<'_>],
        through: bool,
    ) -> Result<(), Error> {
        let (mut at, mut rest) = (sector, segments);
        while !rest.is_empty() {
            let (place, end) = map.place(at);
            // Each segment is a block: the block's size is a page's.
            let count = rest.len().min(((end - at) / UNIT) as usize);
            let (here, after) = rest.split_at(count);
            if through {
                self.at(place).write_through(at, here)?;
            } else {
                self.at(place).write(at, here)?;
            }
            at += count as u64 * UNIT;
            rest = after;
        }
        Ok(())
    }
}

/// The record at the byte `place` of `device`, if `key` authenticates one.
fn read_record(
    device: &DeviceRef,
    place: u64,
    key: &[u8; KEY],
) -> Result<Option<Record>, OpenError> {
    let sector = place / SECTOR;
    if sector + UNIT > device.info().sectors {
        return Ok(None);
    }
    let mut page = CachePage::new()?;
    let segment = SegmentMut { page: &mut page, offset: 0, len: LEN };
    // A place that cannot be read counts as one with no record: the other
    // one may be whole.
    Ok(device.read(sector, &mut [segment]).ok().and_then(|()| Record::decode(page.bytes(), key)))
}

impl BlockDevice for Converting {
    fn info(&self) -> Info {
        self.info
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        if self.done.load(Ordering::Acquire) {
            return self.home.read(sector, segments);
        }
        self.check(sector, segments.iter().map(|s| (s.offset, s.len)))?;
        let (_gate, map) = self.enter();
        let (mut at, mut rest) = (sector, segments);
        while !rest.is_empty() {
            let (place, end) = map.place(at);
            let count = rest.len().min(((end - at) / UNIT) as usize);
            let (here, after) = rest.split_at_mut(count);
            self.at(place).read(at, here)?;
            at += count as u64 * UNIT;
            rest = after;
        }
        Ok(())
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        if self.done.load(Ordering::Acquire) {
            return self.home.write(sector, segments);
        }
        let count = self.check_write(sector, segments)?;
        let (_gate, map) = self.enter_to_write(&core::iter::once((sector, count)));
        self.put(&map, sector, segments, false)
    }

    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        if self.done.load(Ordering::Acquire) {
            return self.home.write_through(sector, segments);
        }
        let count = self.check_write(sector, segments)?;
        let (_gate, map) = self.enter_to_write(&core::iter::once((sector, count)));
        self.put(&map, sector, segments, true)
    }

    fn write_all(&self, writes: &[Write<'_>]) -> Result<(), Error> {
        if self.done.load(Ordering::Acquire) {
            return self.home.write_all(writes);
        }
        for write in writes {
            self.check_write(write.sector, write.segments)?;
        }
        let ranges = writes.iter().map(|w| (w.sector, w.segments.len() as u64 * UNIT));
        let (_gate, map) = self.enter_to_write(&ranges);
        // Most often all go to one place, which then has them at once.
        let place = |(sector, count): (u64, u64)| {
            let (place, end) = map.place(sector);
            (sector + count <= end).then_some(place)
        };
        if let Some(first) = ranges.clone().next().and_then(place)
            && ranges.clone().all(|range| place(range) == Some(first))
        {
            return self.at(first).write_all(writes);
        }
        let mut result = Ok(());
        for write in writes {
            result = result.and(self.put(&map, write.sector, write.segments, write.through));
        }
        result
    }

    fn flush(&self) -> Result<(), Error> {
        self.device.flush()
    }

    fn discard(&self, sector: u64, count: u64) -> Result<(), Error> {
        if self.info.discard_sectors == 0 {
            return Err(Error::Unsupported);
        }
        if self.gone.load(Ordering::Relaxed) || self.stuck.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        check_discard(self.info.sectors, UNIT, sector, count)?;
        let (_gate, map) = self.enter_to_write(&core::iter::once((sector, count)));
        let (mut at, last) = (sector, sector + count);
        while at < last {
            let (place, end) = map.place(at);
            let end = end.min(last);
            self.at(place).discard(at, end - at)?;
            at = end;
        }
        Ok(())
    }

    fn convert(&self, most: u64) -> Result<Converted, Error> {
        let record = if most == 0 { self.record() } else { self.step(most)? };
        Ok(Converted { left: record.left(), all: record.work() })
    }

    fn health(&self, page: &mut Page) -> Result<Health, Error> {
        self.device.health(page)
    }

    fn self_test(&self, test: SelfTest, page: &mut Page) -> Result<SelfTestState, Error> {
        self.device.self_test(test, page)
    }

    fn retire(&self) {
        self.gone.store(true, Ordering::Relaxed);
        self.front.retire();
        self.home.retire();
    }
}

#[cfg(test)]
mod tests;
