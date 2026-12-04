// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The partition the boot manager started from (design 3.6.2).
//!
//! Files are read through the firmware's Simple File System, opened
//! read-only and never written. The env blocks (`state1`, `state2`,
//! `trial`, `rescue.env`, `grubenv`, `once` and `start.env`) are read and
//! written through [`fatmap`] over Block I/O, in the blocks the file's data
//! lies in, as GRUB's `save_env` writes: the FAT and the directory are
//! never touched, and a file must already be there with the size of the
//! block. A write that cannot be made, because the media is read-only or
//! the device answers an error, is a write that did not happen, and the
//! caller says so by the [`DiskError`] it gets.
//!
//! Paths are `/`-separated from the partition's root, as `slots` names
//! them. When a read or a write fails, the error says which layer it was:
//! the firmware's status, or the FAT's own words for what is wrong with the
//! volume.

use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt;

use efiapi::block::{BlockDevice, Media};
use efiapi::file::Volume;
use efiapi::memory::{self, MemoryType, PAGE_SIZE, Pages, Placement};
use efiapi::{Firmware, Handle, Status};
use fatmap::{Fat, FatError, IoError, Sectors};

/// The most bytes one block call moves, so a buffer stays small.
const CHUNK: usize = 64 * 1024;

/// Why a read or a write of the partition's blocks did not happen.
#[derive(Debug)]
pub enum DiskError {
    /// The partition's blocks or its FAT could not be opened, so no env
    /// block can be read or written.
    Unavailable(String),
    /// The FAT says the volume is damaged where the file is.
    Fat(FatError),
    /// The firmware's answer to a block call.
    Firmware(Status),
    /// The media refuses writes.
    ReadOnly,
    /// The file is not the size of the block, so GRUB's `save_env` would
    /// not write it either.
    WrongSize {
        /// The file's size.
        found: u32,
        /// The block's.
        wanted: usize,
    },
    /// The file is not there.
    Missing,
}

impl fmt::Display for DiskError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiskError::Unavailable(why) => write!(out, "the disk's blocks cannot be used: {why}"),
            DiskError::Fat(error) => write!(out, "{error}"),
            DiskError::Firmware(status) => write!(out, "the disk answers: {status}"),
            DiskError::ReadOnly => out.write_str("the disk is read-only"),
            DiskError::WrongSize { found, wanted } => {
                write!(out, "the file is {found} bytes, not the block's {wanted}")
            }
            DiskError::Missing => out.write_str("the file is not there"),
        }
    }
}

/// The blocks of the partition, read and written through a buffer of whole
/// pages, which meets any alignment the device asks for.
struct Blocks<'fw> {
    device: BlockDevice<'fw>,
    media: Media,
    buffer: RefCell<Pages<'fw>>,
    /// The bytes of a group of blocks: a whole number of them, as many as
    /// the buffer holds.
    group: usize,
}

impl<'fw> Blocks<'fw> {
    fn open(firmware: &'fw Firmware, handle: Handle) -> Result<Blocks<'fw>, String> {
        let device = BlockDevice::open(firmware, handle)
            .map_err(|status| format!("the partition has no block access: {status}"))?;
        let media = device.media();
        let block = usize::try_from(media.block_size).map_err(|_| String::from("block size"))?;
        if block == 0 || !block.is_power_of_two() {
            return Err(format!("the device's block size, {block}, is not a power of two"));
        }
        let group = CHUNK.max(block) / block * block;
        let pages = group.div_ceil(PAGE_SIZE);
        let buffer =
            memory::allocate_pages(firmware, pages, MemoryType::LOADER_DATA, Placement::Anywhere)
                .map_err(|status| format!("no memory for block reads: {status}"))?;
        Ok(Blocks { device, media, buffer: RefCell::new(buffer), group })
    }

    fn block(&self) -> u64 {
        u64::from(self.media.block_size)
    }

    /// Reads the whole blocks from block `lba` into `out`, whose length is
    /// a whole number of blocks.
    fn read_blocks(&self, lba: u64, out: &mut [u8]) -> Result<(), Status> {
        let mut lba = lba;
        for piece in out.chunks_mut(self.group) {
            let mut buffer = self.buffer.borrow_mut();
            let held = &mut buffer.bytes_mut()[..piece.len()];
            self.device.read_blocks(lba, held)?;
            piece.copy_from_slice(held);
            lba += piece.len() as u64 / self.block();
        }
        Ok(())
    }

    /// Reads `out.len()` bytes from byte `offset` of the partition.
    fn read_bytes(&self, offset: u64, out: &mut [u8]) -> Result<(), Status> {
        let (mut offset, mut out) = (offset, out);
        let mut blocks = Vec::new();
        while !out.is_empty() {
            let (lba, skip) = (offset / self.block(), (offset % self.block()) as usize);
            let count = (skip + out.len())
                .div_ceil(self.block() as usize)
                .min(self.group / self.block() as usize);
            blocks.resize(count * self.block() as usize, 0);
            self.read_blocks(lba, &mut blocks)?;
            let taken = out.len().min(blocks.len() - skip);
            let (now, later) = out.split_at_mut(taken);
            now.copy_from_slice(&blocks[skip..skip + taken]);
            offset += taken as u64;
            out = later;
        }
        Ok(())
    }

    /// Writes `data` at byte `offset` of the partition, over whole blocks:
    /// the blocks the bytes lie in are read, changed and written back.
    fn write_bytes(&self, offset: u64, data: &[u8]) -> Result<(), DiskError> {
        if self.media.read_only {
            return Err(DiskError::ReadOnly);
        }
        let block = self.block() as usize;
        let (mut offset, mut data) = (offset, data);
        while !data.is_empty() {
            let (lba, skip) = (offset / self.block(), (offset % self.block()) as usize);
            let count = (skip + data.len()).div_ceil(block).min(self.group / block);
            let mut blocks = alloc::vec![0u8; count * block];
            self.read_blocks(lba, &mut blocks).map_err(DiskError::Firmware)?;
            let taken = data.len().min(blocks.len() - skip);
            blocks[skip..skip + taken].copy_from_slice(&data[..taken]);
            let mut buffer = self.buffer.borrow_mut();
            let held = &mut buffer.bytes_mut()[..blocks.len()];
            held.copy_from_slice(&blocks);
            self.device.write_blocks(lba, held).map_err(DiskError::Firmware)?;
            offset += taken as u64;
            data = &data[taken..];
        }
        Ok(())
    }
}

/// The partition's sectors for `fatmap`.
struct Device<'fw>(Rc<Blocks<'fw>>);

impl Sectors for Device<'_> {
    fn sector_size(&self) -> u32 {
        self.0.media.block_size
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        self.0.read_blocks(lba, buf).map_err(|_| IoError)
    }
}

/// What env blocks need: the blocks and the FAT that finds a file in them.
struct Env<'fw> {
    blocks: Rc<Blocks<'fw>>,
    fat: Fat<Device<'fw>>,
}

/// The partition the boot manager started from.
pub struct Disk<'fw> {
    volume: Volume<'fw>,
    env: Result<Env<'fw>, String>,
    handle: Handle,
}

impl<'fw> Disk<'fw> {
    /// The partition `handle`.
    ///
    /// # Errors
    ///
    /// The firmware's status when it has no file system there. Env blocks
    /// that cannot be reached do not fail this: each read and write of one
    /// says so.
    pub fn open(firmware: &'fw Firmware, handle: Handle) -> Result<Disk<'fw>, Status> {
        let volume = Volume::open(firmware, handle)?;
        let env = Blocks::open(firmware, handle).and_then(|blocks| {
            let blocks = Rc::new(blocks);
            let fat = Fat::open(Device(Rc::clone(&blocks))).map_err(|error| error.to_string())?;
            Ok(Env { blocks, fat })
        });
        Ok(Disk { volume, env, handle })
    }

    /// The partition's handle, which the images started from it are named
    /// by.
    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// Whether the file or folder at `path` is there.
    pub fn exists(&self, path: &str) -> bool {
        self.volume.open_file(&backslashes(path)).is_ok()
    }

    /// The whole file at `path`, or none when it is not there.
    ///
    /// # Errors
    ///
    /// The firmware's status for a file that is there and cannot be read.
    pub fn read_file(&self, path: &str) -> Result<Option<Vec<u8>>, Status> {
        match self.volume.open_file(&backslashes(path)) {
            Ok(mut file) => file.read_to_vec().map(Some),
            Err(Status::NOT_FOUND) => Ok(None),
            Err(status) => Err(status),
        }
    }

    fn env(&mut self) -> Result<&mut Env<'fw>, DiskError> {
        self.env.as_mut().map_err(|why| DiskError::Unavailable(why.clone()))
    }

    /// The env block at `path`, read through the partition's blocks; none
    /// when the file is not there.
    ///
    /// # Errors
    ///
    /// [`DiskError`] when the FAT or the device cannot be read.
    pub fn read_env(&mut self, path: &str) -> Result<Option<Vec<u8>>, DiskError> {
        let env = self.env()?;
        let Some(located) = env.fat.locate(path).map_err(DiskError::Fat)? else { return Ok(None) };
        let sector = u64::from(env.fat.bytes_per_sector());
        let mut bytes = alloc::vec![0u8; located.size as usize];
        let mut filled = 0;
        for run in &located.runs {
            let take =
                (u64::from(run.sectors) * sector).min((bytes.len() - filled) as u64) as usize;
            env.blocks
                .read_bytes(run.lba * sector, &mut bytes[filled..filled + take])
                .map_err(DiskError::Firmware)?;
            filled += take;
        }
        Ok(Some(bytes))
    }

    /// Writes `block` over the env file at `path` in place, then flushes.
    ///
    /// # Errors
    ///
    /// [`DiskError`] when the file is not there or is not the block's size,
    /// the media is read-only, or the device refuses.
    pub fn write_env(&mut self, path: &str, block: &[u8]) -> Result<(), DiskError> {
        let env = self.env()?;
        let located = env.fat.locate(path).map_err(DiskError::Fat)?.ok_or(DiskError::Missing)?;
        if located.size as usize != block.len() {
            return Err(DiskError::WrongSize { found: located.size, wanted: block.len() });
        }
        let sector = u64::from(env.fat.bytes_per_sector());
        let mut rest = block;
        for run in &located.runs {
            let take = usize::try_from(u64::from(run.sectors) * sector)
                .unwrap_or(usize::MAX)
                .min(rest.len());
            env.blocks.write_bytes(run.lba * sector, &rest[..take])?;
            rest = &rest[take..];
        }
        env.blocks.device.flush_blocks().map_err(DiskError::Firmware)
    }
}

fn backslashes(path: &str) -> String {
    path.replace('/', "\\")
}
