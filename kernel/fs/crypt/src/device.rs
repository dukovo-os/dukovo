// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Part of a block device, encrypted, as a block device of its own.
//!
//! A read comes in place and is decrypted there. A write is encrypted in
//! pages of its own, for the caller's stay as they are, and programs may
//! be changing them. Those pages are taken only from memory that is free
//! right then: writing back and swapping are how memory becomes free, so
//! they must not wait for it. When there is none, the write goes through
//! [`RESERVE`] pages the device keeps for that, one caller at a time.

use core::sync::atomic::{AtomicBool, Ordering};

use radix_block::mem::{self, CachePage, KVec};
use radix_block::{
    BlockDevice, DeviceRef, Error, Health, Info, MAX_LOGICAL_BLOCK, Page, SECTOR, Segment,
    SegmentMut, SelfTest, SelfTestState, Write, check, check_discard,
};
use radix_sync::Mutex;

use crate::xts::{KeyError, Units, Xts};

/// The pages a device keeps for when memory is short.
pub const RESERVE: usize = 16;

/// Which part of a device is encrypted, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// Its first sector on the device.
    pub start: u64,
    /// Its length in sectors, or 0 for the rest of the device.
    pub sectors: u64,
    /// The number the cipher gives its first sector; it counts sectors of
    /// 512 bytes, whatever the unit (`plain64` of Linux's dm-crypt).
    pub first: u64,
    /// The bytes encrypted together: a power of two from 512 to 4096.
    pub unit: u32,
    /// Whether to refuse writes.
    pub read_only: bool,
    /// Whether discards reach the device. They tell whoever holds the disk
    /// which sectors are empty, so it is the volume's owner's choice.
    pub discards: bool,
}

/// Why a device was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The part does not fit: on the device, its logical blocks or the
    /// unit.
    Spec,
    /// The key does not.
    Key(KeyError),
    /// An encryption in place has no record that the key authenticates.
    Record,
    /// Memory ran out.
    NoMemory,
}

impl From<KeyError> for OpenError {
    fn from(err: KeyError) -> OpenError {
        OpenError::Key(err)
    }
}

impl From<mem::NoMemory> for OpenError {
    fn from(_: mem::NoMemory) -> OpenError {
        OpenError::NoMemory
    }
}

/// An encrypted part of a device.
pub struct Encrypted {
    device: DeviceRef,
    key: Xts,
    spec: Spec,
    info: Info,
    /// The pages for when memory is short.
    reserve: Mutex<KVec<CachePage>>,
    /// Set once it was locked: requests fail from then on.
    gone: AtomicBool,
}

impl Encrypted {
    /// The part `spec` of `device`, encrypted with XTS-AES and `key`, its
    /// two keys of 128 or 256 bits. Whether the key is the right one is
    /// not known here: with another one it reads as noise.
    pub fn open(device: DeviceRef, spec: Spec, key: &[u8]) -> Result<Encrypted, OpenError> {
        let inner = device.info();
        let rest = inner.sectors.checked_sub(spec.start).ok_or(OpenError::Spec)?;
        let logical = inner.logical_block.max(spec.unit);
        let fits = |sectors: u64| sectors.is_multiple_of(u64::from(logical) / SECTOR);
        let sectors = match spec.sectors {
            // The last sectors that are no whole block are left alone.
            0 => rest - rest % (u64::from(logical) / SECTOR).max(1),
            sectors => sectors,
        };
        let fine = spec.unit.is_power_of_two()
            && (512..=4096).contains(&spec.unit)
            && logical <= MAX_LOGICAL_BLOCK
            && sectors > 0
            && sectors <= rest
            && fits(spec.start)
            && fits(sectors)
            && spec.first.checked_add(sectors).is_some();
        if !fine {
            return Err(OpenError::Spec);
        }
        let info = Info {
            sectors,
            logical_block: logical,
            block_size: inner.block_size.max(logical),
            read_only: inner.read_only || spec.read_only,
            discard_sectors: if spec.discards { inner.discard_sectors } else { 0 },
            ..inner
        };
        let mut reserve = mem::vec_with_capacity(RESERVE)?;
        if !info.read_only {
            for _ in 0..RESERVE {
                mem::push(&mut reserve, CachePage::new()?)?;
            }
        }
        Ok(Encrypted {
            key: Xts::new(key)?,
            device,
            spec: Spec { sectors, ..spec },
            info,
            reserve: Mutex::new(reserve),
            gone: AtomicBool::new(false),
        })
    }

    /// Whether the processor's own instructions encrypt it.
    pub fn is_fast(&self) -> bool {
        self.key.is_fast()
    }

    /// The units of the device's sectors from `sector`, for the cipher.
    fn units(&self, sector: u64) -> Units {
        let unit = self.spec.unit as usize;
        Units {
            bytes: unit,
            // `open` checked that it holds for every sector.
            first: self.spec.first.wrapping_add(sector),
            step: unit as u64 / SECTOR,
        }
    }

    /// Checks a request for `sector`, of parts of pages with these offsets
    /// and lengths.
    fn check(
        &self,
        sector: u64,
        lengths: impl Iterator<Item = (usize, usize)>,
    ) -> Result<(), Error> {
        if self.gone.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        check(self.info.sectors, self.info.unit(), usize::MAX, sector, lengths).map(|_| ())
    }

    /// Checks a write of `segments` at `sector`.
    fn check_write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        self.check(sector, segments.iter().map(|s| (s.offset, s.len)))
    }

    /// Encrypts `segments`, which go at `sector`, into the same places of
    /// `pages`, of which there are as many.
    fn encrypt_into(&self, sector: u64, segments: &[Segment<'_>], pages: &mut [CachePage]) {
        for (segment, page) in segments.iter().zip(pages.iter_mut()) {
            // Copied first, and encrypted there: a program may be changing
            // the page through a mapping.
            let range = segment.offset..segment.offset + segment.len;
            segment.page.read(segment.offset, &mut page.bytes_mut()[range]);
        }
        let mut pieces = segments
            .iter()
            .zip(pages.iter_mut())
            .map(|(s, page)| &mut page.bytes_mut()[s.offset..s.offset + s.len]);
        self.key.encrypt(self.units(sector), &mut pieces);
    }

    /// Writes `segments` at `sector`, encrypted, through to the disk if
    /// `through`.
    fn put(&self, sector: u64, segments: &[Segment<'_>], through: bool) -> Result<(), Error> {
        self.check_write(sector, segments)?;
        let Ok((mut pages, mut encrypted)) = spare(segments.len()) else {
            return self.put_short(sector, segments, through);
        };
        self.encrypt_into(sector, segments, &mut pages);
        list(&mut encrypted, segments, &pages);
        self.send(sector, &encrypted, through)
    }

    /// As [`Encrypted::put`], with memory short: through the pages kept for
    /// it, as many segments at a time.
    #[cold]
    fn put_short(&self, sector: u64, segments: &[Segment<'_>], through: bool) -> Result<(), Error> {
        let mut pages = self.reserve.lock();
        let mut at = sector;
        for segments in segments.chunks(RESERVE) {
            self.encrypt_into(at, segments, &mut pages);
            // Their list is on the stack; its places past the last segment
            // repeat it and are not sent.
            let last = segments.len() - 1;
            let encrypted: [Segment<'_>; RESERVE] = core::array::from_fn(|index| {
                let index = index.min(last);
                Segment { page: &pages[index], ..segments[index] }
            });
            self.send(at, &encrypted[..=last], through)?;
            at += segments.iter().map(|s| s.len as u64).sum::<u64>() / SECTOR;
        }
        Ok(())
    }

    /// Writes `encrypted` at `sector` of the part.
    fn send(&self, sector: u64, encrypted: &[Segment<'_>], through: bool) -> Result<(), Error> {
        let sector = self.spec.start + sector;
        if through {
            self.device.write_through(sector, encrypted)
        } else {
            self.device.write(sector, encrypted)
        }
    }

    /// Writes all of `writes`, which hold `count` segments, told to the
    /// device together; fails with [`mem::NoMemory`], with nothing
    /// written, if there is no memory for that.
    fn put_all(
        &self,
        writes: &[Write<'_>],
        count: usize,
    ) -> Result<Result<(), Error>, mem::NoMemory> {
        let (mut pages, mut encrypted) = spare(count)?;
        let mut told = mem::spare_vec(writes.len())?;
        let mut at = 0;
        for write in writes {
            let end = at + write.segments.len();
            self.encrypt_into(write.sector, write.segments, &mut pages[at..end]);
            at = end;
        }
        let mut rest: &[CachePage] = &pages;
        for write in writes {
            let (here, after) = rest.split_at(write.segments.len());
            list(&mut encrypted, write.segments, here);
            rest = after;
        }
        let mut rest: &[Segment<'_>] = &encrypted;
        for write in writes {
            let (segments, after) = rest.split_at(write.segments.len());
            let sector = self.spec.start + write.sector;
            // Room was made above.
            let _ = told.push_within_capacity(Write { sector, segments, through: write.through });
            rest = after;
        }
        Ok(self.device.write_all(&told))
    }
}

/// `count` pages and room for a list of as many segments, if they are free
/// right now.
fn spare<'a>(count: usize) -> Result<(KVec<CachePage>, KVec<Segment<'a>>), mem::NoMemory> {
    let mut pages = mem::spare_vec(count)?;
    let list = mem::spare_vec(count)?;
    for _ in 0..count {
        // Room was made above.
        let _ = pages.push_within_capacity(CachePage::spare()?);
    }
    Ok((pages, list))
}

/// Adds the places of `segments` in `pages` to `list`, which has room.
fn list<'a>(list: &mut KVec<Segment<'a>>, segments: &[Segment<'_>], pages: &'a [CachePage]) {
    for (segment, page) in segments.iter().zip(pages) {
        let _ =
            list.push_within_capacity(Segment { page, offset: segment.offset, len: segment.len });
    }
}

impl BlockDevice for Encrypted {
    fn info(&self) -> Info {
        self.info
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        self.check(sector, segments.iter().map(|s| (s.offset, s.len)))?;
        self.device.read(self.spec.start + sector, segments)?;
        let mut pieces = segments.iter_mut().map(|s| {
            let range = s.offset..s.offset + s.len;
            &mut s.page.bytes_mut()[range]
        });
        self.key.decrypt(self.units(sector), &mut pieces);
        Ok(())
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.put(sector, segments, false)
    }

    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.put(sector, segments, true)
    }

    fn write_all(&self, writes: &[Write<'_>]) -> Result<(), Error> {
        let mut count = 0;
        for write in writes {
            self.check_write(write.sector, write.segments)?;
            count += write.segments.len();
        }
        if let Ok(done) = self.put_all(writes, count) {
            return done;
        }
        let mut result = Ok(());
        for write in writes {
            result = result.and(self.put(write.sector, write.segments, write.through));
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
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        if self.gone.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        check_discard(self.info.sectors, self.info.unit(), sector, count)?;
        self.device.discard(self.spec.start + sector, count)
    }

    fn health(&self, page: &mut Page) -> Result<Health, Error> {
        self.device.health(page)
    }

    fn self_test(&self, test: SelfTest, page: &mut Page) -> Result<SelfTestState, Error> {
        self.device.self_test(test, page)
    }

    /// Locks it: what still has it open reads and writes nothing more.
    fn retire(&self) {
        self.gone.store(true, Ordering::Relaxed);
    }
}
