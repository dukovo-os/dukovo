// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Encrypting in place against a disk that loses what was not flushed.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::vec::Vec;
use std::{format, vec};

use radix_block::mem::CachePage;
use radix_block::ram::RamDisk;
use radix_block::{BlockDevice, DeviceRef, Error, Info, Segment, SegmentMut, Write};

use super::Converting;
use crate::device::OpenError;
use crate::record::{BLOCK, KEY, LEN, PLACES, Phase, Record, SHIFT};

const SECTOR: u64 = 512;
const SIZE: u64 = 3 * SHIFT + 5 * BLOCK;
const DEVICE: u64 = SIZE + 2 * SHIFT + 3 * SECTOR;
const MAC: [u8; KEY] = [3; KEY];

/// The blocks the filesystem uses: those after the record's places, which a
/// real one leaves alone too.
const BLOCKS: core::ops::Range<u64> = PLACES[1] / BLOCK + 1..SIZE / BLOCK;

fn key() -> [u8; 64] {
    core::array::from_fn(|i| i as u8)
}

/// A small generator, the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % sides
    }
}

/// A disk with a cache: what was written since the last flush is lost when
/// its power goes, but for some of its sectors.
struct Cached {
    /// What it reads as.
    now: RamDisk,
    /// What it has after a cut, without what `pending` adds.
    durable: RamDisk,
    /// The blocks written since the last flush, by their first sector.
    pending: Mutex<Vec<(u64, Vec<u8>)>>,
    /// The writes and flushes it still does before its power goes.
    left: AtomicU64,
}

impl Cached {
    fn of(durable: RamDisk) -> Arc<Cached> {
        let now = RamDisk::new(DEVICE / SECTOR, false);
        let mut block = vec![0; DEVICE as usize];
        durable.dump(0, &mut block);
        now.load(0, &block).unwrap();
        let pending = Mutex::default();
        Arc::new(Cached { now, durable, pending, left: AtomicU64::new(u64::MAX) })
    }

    fn spend(&self) -> Result<(), Error> {
        let spent =
            self.left.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1));
        spent.map(|_| ()).map_err(|_| Error::Io)
    }

    /// The disk after its power went, with each `piece` bytes it had not
    /// flushed there or not.
    fn cut(&self, dice: &mut Dice, piece: usize) -> RamDisk {
        for (sector, bytes) in self.pending.lock().unwrap().drain(..) {
            for (at, bytes) in bytes.chunks(piece).enumerate() {
                if dice.roll(2) == 0 {
                    self.durable.load(sector * SECTOR + (at * piece) as u64, bytes).unwrap();
                }
            }
        }
        let after = RamDisk::new(DEVICE / SECTOR, false);
        let mut all = vec![0; DEVICE as usize];
        self.durable.dump(0, &mut all);
        after.load(0, &all).unwrap();
        after
    }
}

impl BlockDevice for Cached {
    fn info(&self) -> Info {
        Info { max_segments: 32, ..self.now.info() }
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        assert!(segments.len() <= 32);
        self.now.read(sector, segments)
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        assert!(segments.len() <= 32);
        self.spend()?;
        self.now.write(sector, segments)?;
        let mut pending = self.pending.lock().unwrap();
        let mut at = sector;
        for segment in segments {
            let mut bytes = vec![0; segment.len];
            segment.page.read(segment.offset, &mut bytes);
            pending.push((at, bytes));
            at += segment.len as u64 / SECTOR;
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), Error> {
        self.spend()?;
        for (sector, bytes) in self.pending.lock().unwrap().drain(..) {
            self.durable.load(sector * SECTOR, &bytes)?;
        }
        Ok(())
    }
}

/// The content of the block `at` in its `version`.
fn content(at: u64, version: u64) -> [u8; LEN] {
    let mut dice = Dice(1 + at * 1_000_003 + version);
    let words: [u64; 4] = core::array::from_fn(|_| dice.roll(u64::MAX));
    core::array::from_fn(|i| words[i / 8 % 4].to_le_bytes()[i % 8] ^ (i >> 5) as u8)
}

/// What a filesystem that writes and flushes knows of its blocks.
#[derive(Default)]
struct Model {
    /// The version of each that was flushed last; 0 if it was not written.
    flushed: BTreeMap<u64, u64>,
    /// Those written since, in order.
    since: BTreeMap<u64, Vec<u64>>,
    version: u64,
}

impl Model {
    fn latest(&self, at: u64) -> u64 {
        let since = self.since.get(&at).and_then(|versions| versions.last());
        *since.or(self.flushed.get(&at)).unwrap_or(&0)
    }

    fn write(&mut self, device: &Converting, dice: &mut Dice) -> Result<(), Error> {
        let first = BLOCKS.start + dice.roll(BLOCKS.end - BLOCKS.start);
        let count = (1 + dice.roll(20)).min(BLOCKS.end - first);
        self.write_at(device, dice, first, count)
    }

    /// Writes the `count` blocks from `first`, in one of the ways there are.
    fn write_at(
        &mut self,
        device: &Converting,
        dice: &mut Dice,
        first: u64,
        count: u64,
    ) -> Result<(), Error> {
        self.version += 1;
        let mut pages = Vec::new();
        for at in first..first + count {
            let mut page = CachePage::new().unwrap();
            page.bytes_mut().copy_from_slice(&content(at, self.version));
            self.since.entry(at).or_default().push(self.version);
            pages.push(page);
        }
        let segments: Vec<_> =
            pages.iter().map(|page| Segment { page, offset: 0, len: LEN }).collect();
        let (a, b) = segments.split_at(segments.len() / 2);
        let sector = first * BLOCK / SECTOR;
        match dice.roll(3) {
            0 => device.write(sector, &segments),
            1 => device.write_through(sector, &segments),
            _ if a.is_empty() => device.write(sector, b),
            _ => device.write_all(&[
                Write { sector, segments: a, through: false },
                Write {
                    sector: sector + a.len() as u64 * BLOCK / SECTOR,
                    segments: b,
                    through: false,
                },
            ]),
        }
    }

    fn flush(&mut self, device: &Converting) -> Result<(), Error> {
        device.flush()?;
        for (at, versions) in core::mem::take(&mut self.since) {
            self.flushed.insert(at, *versions.last().unwrap());
        }
        Ok(())
    }

    /// Checks every block: the latest version, or after a `cut` the one
    /// flushed or one since. Where the cut tore blocks, one written since is
    /// noise: a block is encrypted as one unit. A filesystem finds that by
    /// its checksums and does without the block.
    fn check(&mut self, device: &dyn BlockDevice, cut: Option<usize>, what: &str) {
        for at in BLOCKS {
            let mut page = CachePage::new().unwrap();
            let segment = SegmentMut { page: &mut page, offset: 0, len: LEN };
            device.read(at * BLOCK / SECTOR, &mut [segment]).unwrap();
            if cut.is_none() {
                assert!(page.bytes() == content(at, self.latest(at)), "{what}: block {at}");
                continue;
            }
            let flushed = *self.flushed.get(&at).unwrap_or(&0);
            let since = self.since.remove(&at).unwrap_or_default();
            let is = |version: &u64| page.bytes() == content(at, *version);
            let torn = cut < Some(LEN) && !since.is_empty();
            assert!(torn || is(&flushed) || since.iter().any(is), "{what}: block {at}");
            if since.is_empty() {
                continue;
            }
            self.version += 1;
            page.bytes_mut().copy_from_slice(&content(at, self.version));
            let segment = Segment { page: &page, offset: 0, len: LEN };
            device.write(at * BLOCK / SECTOR, &[segment]).unwrap();
            self.flushed.insert(at, self.version);
        }
        device.flush().unwrap();
    }
}

/// A disk with a plain filesystem and the first record.
fn prepared() -> RamDisk {
    let disk = RamDisk::new(DEVICE / SECTOR, false);
    for at in 0..SIZE / BLOCK {
        disk.load(at * BLOCK, &content(at, 0)).unwrap();
    }
    put(&disk, Record::first(SIZE, DEVICE).unwrap());
    disk
}

fn put(disk: &RamDisk, record: Record) {
    disk.load(record.place(), &record.encode(&MAC)).unwrap();
}

fn open(disk: &Arc<Cached>) -> Result<Converting, OpenError> {
    Converting::open(disk.clone(), &key(), &MAC, false)
}

#[test]
fn it_converts_while_it_is_used_and_reads_as_any_encrypted_part() {
    let disk = Cached::of(prepared());
    let device = open(&disk).unwrap();
    let (mut model, mut dice) = (Model::default(), Dice(99));
    let mut left = device.record().left();
    assert_eq!(left, SIZE + SHIFT);
    while left > 0 {
        for _ in 0..5 {
            model.write(&device, &mut dice).unwrap();
        }
        let record = device.step(dice.roll(SHIFT)).unwrap();
        assert!(record.left() < left);
        left = record.left();
        model.check(&device, None, &format!("{left} left"));
    }
    assert_eq!(device.step(SHIFT).unwrap().phase, Phase::Home);
    model.write(&device, &mut dice).unwrap();
    model.check(&device, None, "at the end");
    // As LUKS has it from now on: everything after the header.
    let spec = crate::device::Spec {
        start: SHIFT / SECTOR,
        sectors: SIZE / SECTOR,
        first: 0,
        unit: 4096,
        read_only: true,
        discards: false,
    };
    let plain: DeviceRef = disk.clone();
    let whole = crate::device::Encrypted::open(plain, spec, &key()).unwrap();
    model.check(&whole, None, "as an encrypted part");
}

/// A cut after any number of writes and flushes leaves all that was
/// flushed, and the conversion goes on from there.
#[test]
fn a_cut_at_any_moment_loses_nothing_flushed() {
    for seed in 1..25 {
        let mut dice = Dice(seed);
        let mut model = Model::default();
        let mut disk = Cached::of(prepared());
        // Disks that write blocks whole, and those that tear them.
        let piece = if seed % 2 == 0 { LEN } else { 512 };
        for life in 0.. {
            let device = open(&disk).unwrap();
            model.check(&device, (life > 0).then_some(piece), &format!("seed {seed}, life {life}"));
            // Often enough to end, and short enough to be cut often.
            disk.left.store(3 + dice.roll(40), Ordering::SeqCst);
            let ended = loop {
                let done = match dice.roll(4) {
                    0 => device.step(dice.roll(SHIFT / 2)).map(|record| record.left() == 0),
                    1 => model.flush(&device).map(|()| false),
                    _ => model.write(&device, &mut dice).map(|()| false),
                };
                match done {
                    Ok(false) => {}
                    Ok(true) => break true,
                    Err(_) => break false,
                }
            };
            drop(device);
            if ended {
                disk.left.store(u64::MAX, Ordering::SeqCst);
                let device = open(&disk).unwrap();
                model.check(&device, None, &format!("seed {seed}, at the end"));
                break;
            }
            let after = disk.cut(&mut dice, piece);
            disk = Cached::of(after);
        }
    }
}

/// Writers beside the steps, on threads of their own: each writes its own
/// blocks and reads them back.
#[test]
fn writers_beside_the_steps() {
    let disk = Cached::of(prepared());
    let device = Arc::new(open(&disk).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let writers: Vec<_> = (0..4u64)
        .map(|own| {
            let (device, stop) = (device.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut dice = Dice(own + 1);
                let mut latest = BTreeMap::new();
                for version in 1.. {
                    let at = (3 + dice.roll(SIZE / BLOCK / 4 - 3)) * 4 + own;
                    let mut page = CachePage::new().unwrap();
                    page.bytes_mut().copy_from_slice(&content(at, version));
                    let segment = Segment { page: &page, offset: 0, len: LEN };
                    device.write(at * 8, &[segment]).unwrap();
                    latest.insert(at, version);
                    let back = (3 + dice.roll(SIZE / BLOCK / 4 - 3)) * 4 + own;
                    let segment = SegmentMut { page: &mut page, offset: 0, len: LEN };
                    device.read(back * 8, &mut [segment]).unwrap();
                    let expected = content(back, *latest.get(&back).unwrap_or(&0));
                    assert!(page.bytes() == expected, "block {back}");
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                }
            })
        })
        .collect();
    while device.step(64 << 10).unwrap().left() > 0 {
        std::thread::yield_now();
    }
    stop.store(true, Ordering::SeqCst);
    for writer in writers {
        writer.join().unwrap();
    }
}

/// A record that could not be written is taken back, so that the disk and
/// the device agree; where that fails too, nothing more is written.
#[test]
fn a_record_that_was_not_written_is_taken_back() {
    for budget in 0..40 {
        let disk = Cached::of(prepared());
        let device = open(&disk).unwrap();
        device.step(SHIFT).unwrap();
        disk.left.store(budget, Ordering::SeqCst);
        let before = device.record();
        let step = device.step(BLOCK * 8);
        disk.left.store(u64::MAX, Ordering::SeqCst);
        if step.is_ok() {
            continue;
        }
        let mut model = Model::default();
        // To what the step was to move.
        let first = before.boundary / BLOCK - 8;
        let wrote = model.write_at(&device, &mut Dice(budget + 1), first, 8);
        if wrote.is_err() {
            assert_eq!(device.step(BLOCK), Err(Error::Io));
            continue;
        }
        assert_eq!(device.record().boundary, before.boundary);
        model.flush(&device).unwrap();
        drop(device);
        let after = Cached::of(disk.cut(&mut Dice(1), 512));
        model.check(&open(&after).unwrap(), None, &format!("budget {budget}"));
    }
}

#[test]
fn what_it_does_not_open() {
    let disk = Cached::of(prepared());
    let other = Converting::open(disk.clone(), &key(), &[4; KEY], false);
    assert_eq!(other.err(), Some(OpenError::Record));
    let empty = Cached::of(RamDisk::new(DEVICE / SECTOR, false));
    assert_eq!(open(&empty).err(), Some(OpenError::Record));
    // A record of a larger device than this one.
    let wrong = RamDisk::new(DEVICE / SECTOR, false);
    put(&wrong, Record::first(SIZE + SHIFT, DEVICE + SHIFT).unwrap());
    assert_eq!(open(&Cached::of(wrong)).err(), Some(OpenError::Record));
}
