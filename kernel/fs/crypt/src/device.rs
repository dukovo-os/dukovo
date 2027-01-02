// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Part of a block device, encrypted, as a block device of its own.
//!
//! A read comes in place and is decrypted there. A write is encrypted into
//! pages of its own, for the caller's stay as they are, and programs may
//! be changing them. Those pages are taken only from memory that is free
//! right then: writing back and swapping are how memory becomes free, so
//! they must not wait for it. When there is none, the write goes through
//! [`RESERVE`] pages the device keeps for that, one caller at a time.
//!
//! Swapping, and a program's own transfers to and from its memory, name
//! their pages by physical addresses ([`BlockDevice::write_frames`]), which
//! the functions of [`Lent`] reach. They go the same two ways, but for a
//! large write, whose parts are encrypted while the disk writes those
//! before ([`BlockDevice::write_filled`]). A program may find its memory
//! encrypted until its read is done, and after one that failed. What it puts
//! there meanwhile is decrypted as if the disk had held it, so two reads
//! into the same memory at once may leave noise.

use core::ops::Range;
use core::sync::atomic::{AtomicBool, Ordering};

use radix_block::mem::{self, CachePage, KVec};
use radix_block::{
    BlockDevice, Cut, DeviceRef, Error, Health, Info, MAX_LOGICAL_BLOCK, PAGE_SIZE, Page, SECTOR,
    Segment, SegmentMut, SelfTest, SelfTestState, Write, check, check_discard, check_frames,
};
use radix_sync::Mutex;

use crate::xts::{KeyError, Piece, Units, Xts};

/// The pages a device keeps for when memory is short.
pub const RESERVE: usize = 16;

/// How a transfer from lent memory goes out: 128 KiB at a time, as Linux's
/// dm-crypt cuts up a write, and up to four of them on their way. That keeps
/// a disk busy while the next part is encrypted, in pages that the
/// processor's cache holds.
const CUT: Cut = Cut { at_once: 32, turns: 4 };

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

/// How to reach memory that a request names by its physical address, which
/// whoever asks for it owns and lends for the request.
#[derive(Clone, Copy)]
pub struct Lent {
    /// As many bytes at an address as there are in the other memory, which
    /// the result goes into.
    pub from: fn(u64, &mut [u8]) -> Piece<'_>,
    /// This many bytes at an address, with the result in their place.
    pub in_place: fn(u64, usize) -> Piece<'static>,
}

/// What a write encrypts.
#[derive(Clone, Copy)]
enum Plain<'a> {
    /// Parts of pages.
    Pages(&'a [Segment<'a>]),
    /// Parts of lent memory (physical address, length).
    Lent(&'a [(u64, u32)], Lent),
}

impl<'a> Plain<'a> {
    fn len(self) -> usize {
        match self {
            Plain::Pages(segments) => segments.len(),
            Plain::Lent(frames, _) => frames.len(),
        }
    }

    /// Where part `index` goes in a page of its own: where it is in the
    /// page it comes from, for some disks take a part that starts within a
    /// page only as a request's first.
    fn place(self, index: usize) -> Range<usize> {
        let (start, len) = match self {
            Plain::Pages(segments) => (segments[index].offset, segments[index].len),
            Plain::Lent(frames, _) => {
                let (phys, len) = frames[index];
                ((phys % PAGE_SIZE as u64) as usize, len as usize)
            }
        };
        start..start + len
    }

    /// Part `index`, which is encrypted into its place in `page`. The rest
    /// of the page is cleared: it holds what someone else left there, and the
    /// disk can reach whole pages.
    fn piece<'b>(self, index: usize, page: &'b mut Page) -> Piece<'b>
    where
        'a: 'b,
    {
        let place = self.place(index);
        let (before, rest) = page.bytes_mut().split_at_mut(place.start);
        let (to, after) = rest.split_at_mut(place.len());
        before.fill(0);
        after.fill(0);
        match self {
            Plain::Pages(segments) => {
                Piece::of_page(segments[index].page, segments[index].offset, to)
            }
            Plain::Lent(frames, lent) => (lent.from)(frames[index].0, to),
        }
    }

    /// Its first `at` parts, and the rest.
    fn split_at(self, at: usize) -> (Plain<'a>, Plain<'a>) {
        match self {
            Plain::Pages(segments) => {
                let (first, rest) = segments.split_at(at);
                (Plain::Pages(first), Plain::Pages(rest))
            }
            Plain::Lent(frames, lent) => {
                let (first, rest) = frames.split_at(at);
                (Plain::Lent(first, lent), Plain::Lent(rest, lent))
            }
        }
    }

    /// The sectors it takes.
    fn sectors(self) -> u64 {
        (0..self.len()).map(|index| self.place(index).len() as u64).sum::<u64>() / SECTOR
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
    /// How it reaches lent memory; without, it takes no requests for any.
    lent: Option<Lent>,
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
        let kept = if info.read_only { 0 } else { RESERVE };
        let mut reserve = mem::vec_with_capacity(kept)?;
        for _ in 0..kept {
            mem::push(&mut reserve, CachePage::new()?)?;
        }
        Ok(Encrypted {
            key: Xts::new(key)?,
            device,
            spec: Spec { sectors, ..spec },
            info,
            reserve: Mutex::new(reserve),
            gone: AtomicBool::new(false),
            lent: None,
        })
    }

    /// The same, which also reads into and writes from lent memory.
    pub fn with_lent(self, lent: Lent) -> Encrypted {
        Encrypted { lent: Some(lent), ..self }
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

    /// Encrypts `plain`, which goes at `sector`, into its places in
    /// `pages`, of which there are at least as many as it has parts.
    fn encrypt_into(&self, sector: u64, plain: Plain<'_>, pages: &mut [CachePage]) {
        let pages = pages[..plain.len()].iter_mut();
        let mut pieces = pages.enumerate().map(|(index, page)| plain.piece(index, page));
        self.key.encrypt(self.units(sector), &mut pieces);
    }

    /// Writes `plain` at `sector`, encrypted, through to the disk if
    /// `through`. The request was checked.
    fn put(&self, sector: u64, plain: Plain<'_>, through: bool) -> Result<(), Error> {
        let Ok((mut pages, mut encrypted)) = spare(plain.len()) else {
            return self.put_short(sector, plain, through);
        };
        self.encrypt_into(sector, plain, &mut pages);
        list(&mut encrypted, plain, &pages);
        self.send(sector, &encrypted, through)
    }

    /// Writes the lent `frames` at `sector`, encrypted: a part at a time,
    /// so that the disk writes the first while the next are encrypted, as
    /// Linux's dm-crypt has them. The request was checked.
    fn put_lent(&self, sector: u64, frames: &[(u64, u32)], lent: Lent) -> Result<(), Error> {
        let plain = Plain::Lent(frames, lent);
        let kept = frames.len().min(CUT.frames());
        let pages = spare_pages(kept);
        let places = mem::spare_vec(frames.len());
        let (Ok(mut pages), Ok(mut places)) = (pages, places) else {
            return self.put_short(sector, plain, false);
        };
        for (index, &(_, len)) in frames.iter().enumerate() {
            let start = plain.place(index).start as u64;
            // Room was made above.
            let _ = places.push_within_capacity((pages[index % kept].phys() + start, len));
        }
        let mut at = sector;
        let mut fill = |part: Range<usize>| {
            let pages = &mut pages[part.start % kept..];
            let plain = Plain::Lent(&frames[part], lent);
            self.encrypt_into(at, plain, pages);
            at += plain.sectors();
        };
        self.device.write_filled(self.spec.start + sector, &places, CUT, &mut fill)
    }

    /// As [`Encrypted::put`], with memory short: through the pages kept for
    /// it, as many parts at a time. The disk does not count a program's write
    /// that goes this way, nor hold it to its domain's rates: held, it would
    /// keep everyone else from these pages.
    #[cold]
    fn put_short(&self, sector: u64, plain: Plain<'_>, through: bool) -> Result<(), Error> {
        let mut pages = self.reserve.lock();
        let (mut at, mut rest) = (sector, plain);
        while rest.len() > 0 {
            let (plain, after) = rest.split_at(rest.len().min(RESERVE));
            self.encrypt_into(at, plain, &mut pages);
            // Their list is on the stack; its places past the last part
            // repeat it and are not sent.
            let last = plain.len() - 1;
            let encrypted: [Segment<'_>; RESERVE] = core::array::from_fn(|index| {
                let index = index.min(last);
                placed(&pages[index], plain.place(index))
            });
            self.send(at, &encrypted[..=last], through)?;
            at += plain.sectors();
            rest = after;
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
            self.encrypt_into(write.sector, Plain::Pages(write.segments), &mut pages[at..end]);
            at = end;
        }
        let mut rest: &[CachePage] = &pages;
        for write in writes {
            let (here, after) = rest.split_at(write.segments.len());
            list(&mut encrypted, Plain::Pages(write.segments), here);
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

    /// How to reach lent memory for a request for `sector` and `frames`,
    /// which it checks.
    fn check_lent(&self, sector: u64, frames: &[(u64, u32)]) -> Result<Lent, Error> {
        let lent = self.lent.ok_or(Error::Unsupported)?;
        if self.gone.load(Ordering::Relaxed) {
            return Err(Error::Io);
        }
        check_frames(self.info.sectors, self.info.unit(), sector, frames)?;
        Ok(lent)
    }
}

/// `count` pages and room for a list of as many segments, if they are free
/// right now.
fn spare<'a>(count: usize) -> Result<(KVec<CachePage>, KVec<Segment<'a>>), mem::NoMemory> {
    Ok((spare_pages(count)?, mem::spare_vec(count)?))
}

/// `count` pages, if they are free right now.
fn spare_pages(count: usize) -> Result<KVec<CachePage>, mem::NoMemory> {
    let mut pages = mem::spare_vec(count)?;
    for _ in 0..count {
        // Room was made above.
        let _ = pages.push_within_capacity(CachePage::spare()?);
    }
    Ok(pages)
}

/// Adds the places of `plain` in `pages` to `list`, which has room.
fn list<'a>(list: &mut KVec<Segment<'a>>, plain: Plain<'_>, pages: &'a [CachePage]) {
    for (index, page) in pages.iter().enumerate().take(plain.len()) {
        let _ = list.push_within_capacity(placed(page, plain.place(index)));
    }
}

/// The part `place` of `page`.
fn placed(page: &Page, place: Range<usize>) -> Segment<'_> {
    Segment { page, offset: place.start, len: place.len() }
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
            Piece::in_place(&mut s.page.bytes_mut()[range])
        });
        self.key.decrypt(self.units(sector), &mut pieces);
        Ok(())
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.check_write(sector, segments)?;
        self.put(sector, Plain::Pages(segments), false)
    }

    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.check_write(sector, segments)?;
        self.put(sector, Plain::Pages(segments), true)
    }

    fn read_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        let lent = self.check_lent(sector, frames)?;
        self.device.read_frames(self.spec.start + sector, frames)?;
        let mut pieces = frames.iter().map(|&(phys, len)| (lent.in_place)(phys, len as usize));
        self.key.decrypt(self.units(sector), &mut pieces);
        Ok(())
    }

    fn write_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        let lent = self.check_lent(sector, frames)?;
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        self.put_lent(sector, frames, lent)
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
            let plain = Plain::Pages(write.segments);
            result = result.and(self.put(write.sector, plain, write.through));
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
