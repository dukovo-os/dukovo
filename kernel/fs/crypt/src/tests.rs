// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use core::ops::Range;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{vec, vec::Vec};

use radix_block::mem::{CachePage, SHORT};
use radix_block::ram::RamDisk;
use radix_block::{BlockDevice, Cut, DeviceRef, Error, Info, Segment, SegmentMut, Write};

use crate::device::{Encrypted, Lent, OpenError, RESERVE, Spec};
use crate::xts::{KeyError, Piece, Units, Xts};

/// Bytes that look random and are the same each time.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2).wrapping_add(1);
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn key(len: usize) -> Vec<u8> {
    noise(len, 7)
}

const SPEC: Spec =
    Spec { start: 64, sectors: 0, first: 0, unit: 4096, read_only: false, discards: false };

/// A disk of `sectors`, and its part `spec` encrypted.
fn disk(sectors: u64, spec: Spec, key: &[u8]) -> (Arc<RamDisk>, Encrypted) {
    let disk = Arc::new(RamDisk::new(sectors, false));
    let device: DeviceRef = disk.clone();
    (disk, Encrypted::open(device, spec, key).unwrap())
}

fn write(device: &dyn BlockDevice, sector: u64, bytes: &[u8]) -> Result<(), Error> {
    let pages = pages(bytes);
    device.write(sector, &segments(&pages, bytes.len()))
}

fn pages(bytes: &[u8]) -> Vec<CachePage> {
    let fill = |bytes: &[u8]| {
        let mut page = CachePage::new().unwrap();
        page.bytes_mut()[..bytes.len()].copy_from_slice(bytes);
        page
    };
    bytes.chunks(4096).map(fill).collect()
}

fn segments(pages: &[CachePage], len: usize) -> Vec<Segment<'_>> {
    (pages.iter().enumerate())
        .map(|(at, page)| Segment { page, offset: 0, len: (len - 4096 * at).min(4096) })
        .collect()
}

fn read(device: &dyn BlockDevice, sector: u64, len: usize) -> Vec<u8> {
    let mut pages = pages(&vec![0; len]);
    let mut parts: Vec<_> = pages
        .iter_mut()
        .enumerate()
        .map(|(at, page)| SegmentMut { page, offset: 0, len: (len - 4096 * at).min(4096) })
        .collect();
    device.read(sector, &mut parts).unwrap();
    pages.iter().flat_map(|page| page.bytes().iter().copied()).take(len).collect()
}

/// The bytes at the fake address `phys`, with the result in `to`.
fn into((phys, to): (u64, &mut [u8])) -> Piece<'_> {
    Piece::fake_into(phys, to)
}

/// The processor's instructions and the software encrypt alike, for both
/// key sizes, each unit and numbers near the end of their range, and each
/// reads what the other wrote.
#[test]
fn both_engines_agree() {
    for len in [32, 64] {
        let (fast, soft) = (Xts::new(&key(len)).unwrap(), Xts::software(&key(len)).unwrap());
        for (unit, first, step) in
            [(512, 0, 1), (512, u64::MAX - 3, 1), (1024, 9, 2), (4096, 1 << 40, 8), (4096, 5, 1)]
        {
            // More pieces than go with the registers lent once.
            let plain = noise(4096 * 35, first);
            let units = Units { bytes: unit, first, step };
            let mut a = plain.clone();
            let mut b = plain.clone();
            fast.encrypt(units, &mut a.chunks_mut(4096).map(Piece::in_place));
            soft.encrypt(units, &mut b.chunks_mut(4096).map(Piece::in_place));
            assert!(a == b, "{len} {unit}");
            assert!(a != plain);
            fast.decrypt(units, &mut b.chunks_mut(4096).map(Piece::in_place));
            soft.decrypt(units, &mut a.chunks_mut(4096).map(Piece::in_place));
            assert!(a == plain && b == plain, "{len} {unit}");

            // And into other memory, which leaves the first as it was.
            for xts in [&fast, &soft] {
                let mut out = vec![0; plain.len()];
                let from = plain.chunks(4096).map(|piece| piece.as_ptr() as u64);
                xts.encrypt(units, &mut from.zip(out.chunks_mut(4096)).map(into));
                assert!(out != plain);
                a.iter_mut().zip(&out).for_each(|(a, out)| *a = *out);
                fast.decrypt(units, &mut a.chunks_mut(4096).map(Piece::in_place));
                assert!(a == plain, "{len} {unit}");
            }
        }
    }
}

#[test]
fn keys_that_cannot_be_are_refused() {
    assert_eq!(Xts::new(&key(48)).err(), Some(KeyError::Length));
    assert_eq!(Xts::new(&[3; 64]).err(), Some(KeyError::Same));
}

/// A write lands encrypted, where the part is and nowhere else, as Linux's
/// dm-crypt would put it: each unit by the number of its first 512-byte
/// sector.
#[test]
fn a_write_is_encrypted_in_its_place() {
    let spec = Spec { sectors: 1024, first: 77, ..SPEC };
    let (disk, device) = disk(2048, spec, &key(64));
    assert_eq!(device.info().sectors, 1024);
    assert_eq!(device.info().logical_block, 4096);
    let plain = noise(3 * 4096, 1);
    write(&device, 16, &plain).unwrap();
    assert_eq!(read(&device, 16, plain.len()), plain);

    let mut raw = vec![0; 2048 * 512];
    disk.dump(0, &mut raw);
    let from = (64 + 16) * 512;
    assert!(raw[..from].iter().chain(&raw[from + plain.len()..]).all(|&b| b == 0));
    let mut expected = plain;
    let units = Units { bytes: 4096, first: 77 + 16, step: 8 };
    Xts::software(&key(64))
        .unwrap()
        .encrypt(units, &mut expected.chunks_mut(4096).map(Piece::in_place));
    assert!(raw[from..][..expected.len()] == expected);
}

/// Parts of pages, a unit of 512 bytes each, go where they belong.
#[test]
fn small_units_in_parts_of_pages() {
    let (_, device) = disk(1024, Spec { unit: 512, ..SPEC }, &key(32));
    let bytes = noise(4096, 2);
    let page = &pages(&bytes)[0];
    device
        .write(
            9,
            &[Segment { page, offset: 512, len: 1024 }, Segment { page, offset: 3072, len: 512 }],
        )
        .unwrap();
    let back = read(&device, 9, 1536);
    assert!(back[..1024] == bytes[512..1536] && back[1024..] == bytes[3072..3584]);
}

/// With no page free, writes still go out, through the pages kept for it.
#[test]
fn writes_go_on_with_memory_short() {
    let (_, device) = disk(4096, SPEC, &key(64));
    let plain = noise(4096 * (2 * RESERVE + 3), 3);
    let source = pages(&plain);
    let parts = segments(&source, plain.len());
    SHORT.store(true, Ordering::Relaxed);
    let wrote = device.write_through(8, &parts);
    let (first, rest) = parts.split_at(2);
    let all = device.write_all(&[
        Write { sector: 1000, segments: first, through: false },
        Write { sector: 2000, segments: rest, through: true },
    ]);
    SHORT.store(false, Ordering::Relaxed);
    assert_eq!((wrote, all), (Ok(()), Ok(())));
    assert!(read(&device, 8, plain.len()) == plain);
    assert!(read(&device, 1000, 8192) == plain[..8192]);
    assert!(read(&device, 2000, plain.len() - 8192) == plain[8192..]);
}

/// How the devices of the tests reach lent memory: pages of the tests.
const LENT: Lent = Lent { from: Piece::fake_into, in_place: Piece::fake_in_place };

/// A disk that reaches lent memory, as the kernel's do, but takes each part
/// of a write before the next is filled.
struct Reaching(Arc<RamDisk>);

impl BlockDevice for Reaching {
    fn info(&self) -> Info {
        self.0.info()
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        self.0.read(sector, segments)
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.0.write(sector, segments)
    }

    fn flush(&self) -> Result<(), Error> {
        self.0.flush()
    }

    fn read_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        let mut at = sector * 512;
        for &(phys, len) in frames {
            let mut bytes = vec![0; len as usize];
            self.0.dump(at, &mut bytes);
            radix_hw::fake_memory_write(phys, &bytes);
            at += u64::from(len);
        }
        Ok(())
    }

    fn write_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        take(&self.0, sector, frames);
        Ok(())
    }
}

/// Writes `frames` to `disk` from `sector`, from memory as it is now.
fn take(disk: &RamDisk, sector: u64, frames: &[(u64, u32)]) {
    let mut at = sector * 512;
    for &(phys, len) in frames {
        let mut bytes = vec![0; len as usize];
        radix_hw::fake_memory(phys, &mut bytes);
        disk.load(at, &bytes).unwrap();
        at += u64::from(len);
    }
}

/// Swapping names its pages by their addresses, as a program's transfers do:
/// they go out encrypted, stay as they are, and come back, with a page free
/// or without.
#[test]
fn lent_memory_goes_out_and_comes_back() {
    let spec = Spec { unit: 512, ..SPEC };
    // More than go through the kept pages at once, the last a part of one.
    let plain = noise(4096 * (RESERVE + 2), 5);
    let sent = 4096 * (RESERVE + 1);
    let last = sent + 1024..sent + 1024 + 1536;
    for (short, sector) in [(false, 8), (true, 1001)] {
        let (disk, device) = disk(4096, spec, &key(64));
        let memory = pages(&plain);
        let mut frames: Vec<_> = memory.iter().map(|page| (page.phys(), 4096)).collect();
        frames[RESERVE + 1] = (memory[RESERVE + 1].phys() + 1024, 1536);
        assert_eq!(device.write_frames(0, &frames), Err(Error::Unsupported));
        assert_eq!(device.read_frames(0, &frames), Err(Error::Unsupported));
        // Nor does it read there on a disk that cannot.
        let device = device.with_lent(LENT);
        assert_eq!(device.read_frames(0, &frames), Err(Error::Unsupported));

        let reaching: DeviceRef = Arc::new(Reaching(disk));
        let device = Encrypted::open(reaching, spec, &key(64)).unwrap().with_lent(LENT);
        let bytes = || memory.iter().flat_map(|page| page.bytes().to_vec()).collect::<Vec<_>>();
        SHORT.store(short, Ordering::Relaxed);
        let wrote = device.write_frames(sector, &frames);
        assert!(bytes() == plain, "{short}");
        for page in &memory {
            radix_hw::fake_memory_write(page.phys(), &[0; 4096]);
        }
        let came = device.read_frames(sector, &frames);
        SHORT.store(false, Ordering::Relaxed);
        assert_eq!((wrote, came), (Ok(()), Ok(())), "{short}");
        let bytes = bytes();
        assert!(bytes[..sent] == plain[..sent] && bytes[last.clone()] == plain[last.clone()]);
        assert!(bytes[sent..last.start].iter().chain(&bytes[last.end..]).all(|&b| b == 0));
        // As a write from pages would have put it.
        let back = read(&device, sector, sent + 1536);
        assert!(back[..sent] == plain[..sent] && back[sent..] == plain[last.clone()]);

        assert_eq!(device.write_frames(4090, &frames), Err(Error::OutOfRange));
        device.retire();
        assert_eq!(device.write_frames(8, &frames), Err(Error::Io));
        assert_eq!(device.read_frames(8, &frames), Err(Error::Io));
    }
}

/// A disk that looks at a write's memory as late as its driver lets it: at
/// a part only once its place is needed for the next, or all are filled.
struct Late {
    disk: Arc<RamDisk>,
    /// The most frames it takes in one part.
    most: usize,
    /// The part whose write fails, and how many were filled.
    failing: usize,
    filled: AtomicUsize,
}

impl BlockDevice for Late {
    fn info(&self) -> Info {
        self.disk.info()
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        self.disk.read(sector, segments)
    }

    /// What another test that makes memory short sends here.
    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.disk.write(sector, segments)
    }

    fn flush(&self) -> Result<(), Error> {
        Ok(())
    }

    fn write_filled(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
        cut: Cut,
        fill: &mut dyn FnMut(Range<usize>),
    ) -> Result<(), Error> {
        // As NVMe disks take them: no gap between one frame and the next.
        for (before, after) in frames.iter().zip(&frames[1..]) {
            assert_eq!((before.0 + u64::from(before.1)) % 4096, 0);
            assert_eq!(after.0 % 4096, 0);
        }
        let (mut next, mut at, mut failed) = (0, sector, false);
        let mut waiting = VecDeque::new();
        while next < frames.len() {
            if waiting.len() == cut.turns {
                let (sector, part) = waiting.pop_front().unwrap();
                take(&self.disk, sector, part);
            }
            failed = self.filled.load(Ordering::Relaxed) == self.failing;
            if failed {
                break;
            }
            let end = (next + cut.at_once.min(self.most)).min(frames.len());
            fill(next..end);
            self.filled.fetch_add(1, Ordering::Relaxed);
            waiting.push_back((at, &frames[next..end]));
            at += frames[next..end].iter().map(|f| u64::from(f.1)).sum::<u64>() / 512;
            next = end;
        }
        for (sector, part) in waiting {
            take(&self.disk, sector, part);
        }
        if failed { Err(Error::Io) } else { Ok(()) }
    }
}

/// A large transfer goes out in parts, encrypted while the disk is at work
/// on those before: every byte arrives in its place, whatever the size of
/// the parts that the disk takes and of the first and last piece, and the
/// program's memory stays as it is, also when the disk fails on the way.
#[test]
fn large_writes_go_out_as_they_are_encrypted() {
    let spec = Spec { unit: 512, ..SPEC };
    let plain = noise(4096 * 256, 8);
    let memory = pages(&plain);
    let write = |device: DeviceRef, count: usize| {
        let device = Encrypted::open(device, spec, &key(64)).unwrap().with_lent(LENT);
        // From the middle of a page to an eighth of another.
        let mut frames: Vec<_> = memory[..count].iter().map(|page| (page.phys(), 4096)).collect();
        frames[0] = (memory[0].phys() + 2048, 2048);
        frames[count - 1].1 = 512;
        let wrote = device.write_frames(9, &frames);
        assert!(memory.iter().zip(plain.chunks(4096)).all(|(page, was)| page.bytes() == was));
        // And how much of it arrived, in pieces of 4 KiB.
        let sent = plain[2048..4096 * (count - 1) + 512].chunks(4096);
        let right = |&(at, part): &(u64, &[u8])| read(&device, 9 + 8 * at, part.len()) == part;
        (wrote, (0..).zip(sent).take_while(right).count())
    };
    for (count, most) in [(256, 64), (256, 8), (200, 1), (129, 32), (128, 32), (3, 32)] {
        let disk = || Arc::new(RamDisk::new(4096, false));
        let filled = AtomicUsize::new(0);
        let late = Late { disk: disk(), most, failing: usize::MAX, filled };
        let whole = (Ok(()), count - 1);
        assert_eq!(write(Arc::new(late), count), whole, "{count} {most}");
        assert_eq!(write(Arc::new(Reaching(disk())), count), whole, "{count}");
    }
    let disk = Arc::new(RamDisk::new(4096, false));
    let late = Arc::new(Late { disk, most: 32, failing: 5, filled: AtomicUsize::new(0) });
    let wrote = write(late.clone(), 256);
    // All of it goes out another way when another test makes memory short.
    let failed = late.filled.load(Ordering::Relaxed) == 5;
    assert_eq!(wrote, if failed { (Err(Error::Io), 5 * 32 - 1) } else { (Ok(()), 255) });
}

/// A device that is only read reads into lent memory, and writes nothing
/// from there.
#[test]
fn lent_memory_and_a_device_that_is_only_read() {
    let (disk, device) = disk(1024, SPEC, &key(64));
    let plain = noise(4096, 6);
    write(&device, 8, &plain).unwrap();
    let spec = Spec { read_only: true, ..SPEC };
    let reaching: DeviceRef = Arc::new(Reaching(disk));
    let device = Encrypted::open(reaching, spec, &key(64)).unwrap().with_lent(LENT);
    let page = CachePage::new().unwrap();
    SHORT.store(true, Ordering::Relaxed);
    let came = device.read_frames(8, &[(page.phys(), 4096)]);
    SHORT.store(false, Ordering::Relaxed);
    assert_eq!(came, Ok(()));
    assert!(page.bytes() == plain);
    assert_eq!(device.write_frames(8, &[(page.phys(), 4096)]), Err(Error::ReadOnly));
}

/// Several writes reach the device together.
#[test]
fn writes_go_together() {
    let (_, device) = disk(4096, SPEC, &key(64));
    let plain = noise(4096 * 6, 4);
    let source = pages(&plain);
    let parts = segments(&source, plain.len());
    device
        .write_all(&[
            Write { sector: 0, segments: &parts[..1], through: false },
            Write { sector: 800, segments: &parts[1..], through: true },
        ])
        .unwrap();
    assert!(read(&device, 0, 4096) == plain[..4096]);
    assert!(read(&device, 800, 4096 * 5) == plain[4096..]);
}

#[test]
fn a_part_that_does_not_fit_is_refused() {
    let open = |spec: Spec| {
        let device: DeviceRef = Arc::new(RamDisk::new(1000, false));
        Encrypted::open(device, spec, &key(64)).map(|device| device.info().sectors)
    };
    // The rest of the device, but for the last sectors that are no block.
    assert_eq!(open(SPEC), Ok(1000 - 64));
    assert_eq!(open(Spec { start: 8, ..SPEC }), Ok(992));
    for spec in [
        Spec { start: 1008, ..SPEC },
        Spec { start: 1000, ..SPEC },
        Spec { start: 63, ..SPEC },
        Spec { sectors: 1000, ..SPEC },
        Spec { sectors: 9, ..SPEC },
        Spec { unit: 256, ..SPEC },
        Spec { unit: 8192, ..SPEC },
        Spec { unit: 3072, ..SPEC },
        Spec { first: u64::MAX - 7, ..SPEC },
    ] {
        assert_eq!(open(spec), Err(OpenError::Spec), "{spec:?}");
    }
}

#[test]
fn what_it_refuses() {
    let (disk, device) = disk(1000, Spec { read_only: true, ..SPEC }, &key(64));
    assert_eq!(write(&device, 0, &[1; 4096]), Err(Error::ReadOnly));
    assert_eq!(device.discard(0, 8), Err(Error::Unsupported));
    assert_eq!(disk.discarded(), 0);

    let other: DeviceRef = disk.clone();
    let device = Encrypted::open(other, Spec { discards: true, ..SPEC }, &key(64)).unwrap();
    assert_eq!(device.discard(8, 16), Ok(()));
    assert_eq!(disk.discarded(), 16);
    assert_eq!(device.discard(device.info().sectors, 8), Err(Error::OutOfRange));
    assert_eq!(write(&device, 4, &[1; 4096]), Err(Error::OutOfRange));
    assert_eq!(write(&device, 0, &[1; 512]), Err(Error::OutOfRange));

    // Locked, it does nothing more.
    device.retire();
    let before = disk.requests();
    assert_eq!(write(&device, 0, &[1; 4096]), Err(Error::Io));
    let mut page = CachePage::new().unwrap();
    let mut part = [SegmentMut { page: &mut page, offset: 0, len: 4096 }];
    assert_eq!(device.read(0, &mut part), Err(Error::Io));
    assert_eq!(device.discard(0, 8), Err(Error::Io));
    assert_eq!(disk.requests(), before);
}
