// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

#![forbid(unsafe_code)]
//! Finds a file's sectors in a FAT file system (ADR 0960).
//!
//! The boot manager keeps the slot state in small files on the EFI system
//! partition (`boot/grub/state1`, `state2`, `trial`, `rescue.env`,
//! `grubenv`, `once`) and writes them in place, sector by sector, through
//! the firmware's Block I/O, as GRUB's `save_env` does. It never writes
//! through the firmware's FAT driver, which may change directory entries
//! and caches what it reads. All it needs is where each file's data lies:
//! [`Fat::locate`] answers that for a path. This crate only reads. It
//! never writes a FAT, a directory or a file.
//!
//! - `layout` reads the boot sector, with the checks of Microsoft's "FAT:
//!   General Overview of On-Disk Format" (version 1.03).
//! - `name` finds a directory entry by its 8.3 name or its long name.
//! - `error` holds [`FatError`], whose text says what is wrong with the
//!   volume.
//!
//! A volume is read through [`Sectors`], in the device's own sectors, which
//! may be larger or smaller than the FAT's: a 4096-byte device under a
//! 512-byte FAT and the reverse both work. The runs [`Fat::locate`] gives
//! are in the FAT's sectors, [`Fat::bytes_per_sector`] bytes each.
//!
//! When a lookup fails, [`FatError`]'s text names what is wrong. The host
//! tests in `tests.rs` build volumes with `mkfs.fat` and `mcopy` and damage
//! them on purpose; they show what each fault looks like.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod error;
mod layout;
mod name;

#[cfg(test)]
mod tests;

use alloc::vec;
use alloc::vec::Vec;
use core::ops::ControlFlow;

pub use error::{BootSectorFault, Damage, FatError, IoError};
pub use layout::FatKind;
use layout::{Dir, Layout};
use name::{ENTRY_BYTES, Found, Matcher};

/// A device read in whole sectors, such as the firmware's Block I/O
/// protocol for one partition.
pub trait Sectors {
    /// The size of a device sector in bytes: a power of two, at least 512.
    fn sector_size(&self) -> u32;

    /// Reads the sectors from sector `lba` on into `buf`, whose length is
    /// a whole number of sectors. Sector 0 is the first sector of the
    /// volume, the FAT's boot sector.
    ///
    /// # Errors
    ///
    /// [`IoError`] when the device cannot read them.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError>;
}

/// A consecutive stretch of a file's data, in the FAT's sectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    /// The first sector of the run, counted from the volume's first. The
    /// FAT's sectors are [`Fat::bytes_per_sector`] bytes each, whatever the
    /// device's are.
    pub lba: u64,
    /// How many sectors.
    pub sectors: u32,
}

/// Where a file's data is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    /// The file's size in bytes.
    pub size: u32,
    /// The sectors that hold the file's data, in order, with adjacent
    /// clusters in one run. They cover the file's size and no more, so the
    /// last sector holds its end and may hold bytes past it.
    pub runs: Vec<Run>,
}

/// Reads bytes at any offset through a device that reads whole sectors.
///
/// It keeps the last sector it read: a directory is read 32 bytes at a
/// time and a FAT entry two or four, and they would otherwise each read a
/// sector again.
struct Reader<S> {
    device: S,
    sector: Vec<u8>,
    /// The device sector `sector` holds.
    sector_lba: Option<u64>,
}

impl<S: Sectors> Reader<S> {
    fn new(device: S) -> Result<Reader<S>, FatError> {
        let size = device.sector_size();
        if size < 512 || !size.is_power_of_two() {
            return Err(FatError::SectorSize(size));
        }
        Ok(Reader { device, sector: vec![0; size as usize], sector_lba: None })
    }

    fn read_bytes(&mut self, offset: u64, out: &mut [u8]) -> Result<(), FatError> {
        let sector_size = self.sector.len() as u64;
        let mut offset = offset;
        let mut out = out;
        while !out.is_empty() {
            let lba = offset / sector_size;
            if self.sector_lba != Some(lba) {
                // A failed read may leave the buffer half written.
                self.sector_lba = None;
                self.device.read(lba, &mut self.sector).map_err(FatError::Io)?;
                self.sector_lba = Some(lba);
            }
            // Less than the sector's size, so it fits.
            let start = (offset % sector_size) as usize;
            let (now, later) = out.split_at_mut(out.len().min(self.sector.len() - start));
            now.copy_from_slice(&self.sector[start..start + now.len()]);
            offset += now.len() as u64;
            out = later;
        }
        Ok(())
    }
}

/// An open FAT12, FAT16 or FAT32 volume.
pub struct Fat<S> {
    reader: Reader<S>,
    layout: Layout,
}

impl<S: Sectors> Fat<S> {
    /// Reads the boot sector of the volume that begins at sector 0 of
    /// `device` and checks it.
    ///
    /// # Errors
    ///
    /// [`FatError::SectorSize`] when the device's sectors cannot hold a
    /// FAT volume, [`FatError::Io`] when the boot sector cannot be read,
    /// [`FatError::BootSector`] when it is not a FAT boot sector.
    pub fn open(device: S) -> Result<Fat<S>, FatError> {
        let mut reader = Reader::new(device)?;
        let mut boot = [0u8; 512];
        reader.read_bytes(0, &mut boot)?;
        let layout = Layout::parse(&boot).map_err(FatError::BootSector)?;
        Ok(Fat { reader, layout })
    }

    /// The kind of FAT the volume is, decided by its number of clusters.
    pub fn kind(&self) -> FatKind {
        self.layout.kind
    }

    /// The size of the volume's own sectors, which the sectors of a [`Run`]
    /// count. It comes from the boot sector and need not be the device's
    /// sector size.
    pub fn bytes_per_sector(&self) -> u32 {
        self.layout.bytes_per_sector
    }

    /// Finds the file at `path`, names separated by `/` from the root
    /// directory. Names are compared without regard to the case of ASCII
    /// letters, and a long name or an 8.3 name matches. Empty names, as a
    /// leading `/` makes, are left out.
    ///
    /// Returns `None` for a path that names nothing, a directory (the root
    /// among them) or a file where a directory is needed.
    ///
    /// # Errors
    ///
    /// [`FatError::Io`] when a sector cannot be read, and
    /// [`FatError::Damaged`] when a chain of clusters of the file or of a
    /// directory on the way loops, leaves the volume, ends before the
    /// file's size is covered, or runs into a bad or free cluster.
    pub fn locate(&mut self, path: &str) -> Result<Option<Located>, FatError> {
        let mut dir = self.layout.root;
        let mut names = path.split('/').filter(|name| !name.is_empty()).peekable();
        while let Some(name) = names.next() {
            let Some(found) = self.find(dir, name)? else {
                return Ok(None);
            };
            match (found.is_directory, names.peek().is_none()) {
                (true, false) => dir = Dir::Chain(found.first_cluster),
                (false, true) => {
                    let runs = self.data_runs(found.first_cluster, found.size)?;
                    return Ok(Some(Located { size: found.size, runs }));
                }
                // A file in the middle of the path, or a directory at its end.
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// The first sector of `cluster`, a cluster of the volume.
    fn cluster_sector(&self, cluster: u32) -> u64 {
        self.layout.data_sector
            + u64::from(cluster - 2) * u64::from(self.layout.sectors_per_cluster)
    }

    /// `cluster`'s entry in the FAT in use.
    fn fat_entry(&mut self, cluster: u32) -> Result<u32, FatError> {
        let kind = self.layout.kind;
        let start = self.layout.fat_sector * u64::from(self.layout.bytes_per_sector)
            + kind.entry_offset(cluster);
        let mut bytes = [0u8; 4];
        self.reader.read_bytes(start, &mut bytes[..usize::from(kind.entry_width())])?;
        let entry = u32::from_le_bytes(bytes);
        Ok(match kind {
            FatKind::Fat12 if cluster.is_multiple_of(2) => entry & 0xFFF,
            FatKind::Fat12 => entry >> 4,
            FatKind::Fat16 => entry,
            FatKind::Fat32 => entry & 0x0FFF_FFFF,
        })
    }

    /// Looks for the entry named `wanted` in a directory.
    fn find(&mut self, dir: Dir, wanted: &str) -> Result<Option<Found>, FatError> {
        let mut matcher = Matcher::new(wanted);
        match dir {
            Dir::Fixed { sector, sectors } => match self.scan(sector, sectors, &mut matcher)? {
                ControlFlow::Break(found) => Ok(found),
                ControlFlow::Continue(()) => Ok(None),
            },
            Dir::Chain(first_cluster) => {
                let mut chain = Chain::new(Some(first_cluster), self.layout.clusters);
                let sectors = u64::from(self.layout.sectors_per_cluster);
                while let Some(cluster) = chain.advance(self)? {
                    if let ControlFlow::Break(found) =
                        self.scan(self.cluster_sector(cluster), sectors, &mut matcher)?
                    {
                        return Ok(found);
                    }
                }
                Ok(None)
            }
        }
    }

    /// Gives `matcher` the entries of `sectors` sectors from `sector` until
    /// it finds its file or the directory ends.
    fn scan(
        &mut self,
        sector: u64,
        sectors: u64,
        matcher: &mut Matcher<'_>,
    ) -> Result<ControlFlow<Option<Found>>, FatError> {
        let start = sector * u64::from(self.layout.bytes_per_sector);
        let end = start + sectors * u64::from(self.layout.bytes_per_sector);
        for at in (start..end).step_by(ENTRY_BYTES) {
            let mut raw = [0u8; ENTRY_BYTES];
            self.reader.read_bytes(at, &mut raw)?;
            if let done @ ControlFlow::Break(_) = matcher.entry(&raw, self.layout.kind) {
                return Ok(done);
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    /// The sectors that hold the first `size` bytes of the file whose
    /// chain starts at `first_cluster`, which is 0 for a file with no data.
    ///
    /// The whole chain is followed, past the clusters the size needs, so a
    /// chain that is damaged anywhere is reported.
    fn data_runs(&mut self, first_cluster: u32, size: u32) -> Result<Vec<Run>, FatError> {
        let sectors_per_cluster = self.layout.sectors_per_cluster;
        let bytes_per_sector = u64::from(self.layout.bytes_per_sector);
        let mut sectors_left = u64::from(size).div_ceil(bytes_per_sector);
        let needed = u64::from(size).div_ceil(bytes_per_sector * u64::from(sectors_per_cluster));
        let mut found = 0;
        let mut runs: Vec<Run> = Vec::new();
        let mut chain =
            Chain::new((first_cluster != 0).then_some(first_cluster), self.layout.clusters);
        while let Some(cluster) = chain.advance(self)? {
            found += 1;
            let sectors = sectors_per_cluster.min(u32::try_from(sectors_left).unwrap_or(u32::MAX));
            if sectors == 0 {
                continue;
            }
            let lba = self.cluster_sector(cluster);
            match runs.last_mut() {
                Some(run) if run.lba + u64::from(run.sectors) == lba => run.sectors += sectors,
                _ => runs.push(Run { lba, sectors }),
            }
            sectors_left -= u64::from(sectors);
        }
        if sectors_left > 0 {
            return Err(FatError::Damaged(Damage::ChainEndsEarly { needed, found }));
        }
        Ok(runs)
    }
}

/// A walk along a chain of clusters, which ends at the chain's end mark.
///
/// A chain has at most as many clusters as the volume, so a walk that has
/// taken that many steps and has another to take is going round a loop.
struct Chain {
    next: Option<u32>,
    steps_left: u32,
}

impl Chain {
    /// A walk from `first_cluster`, or an empty one for `None`.
    fn new(first_cluster: Option<u32>, clusters: u32) -> Chain {
        Chain { next: first_cluster, steps_left: clusters }
    }

    /// The chain's next cluster, or `None` after the last. The cluster is
    /// one the volume has and neither free nor bad.
    fn advance<S: Sectors>(&mut self, fat: &mut Fat<S>) -> Result<Option<u32>, FatError> {
        let Some(cluster) = self.next else {
            return Ok(None);
        };
        if self.steps_left == 0 {
            return Err(FatError::Damaged(Damage::ChainLoops));
        }
        self.steps_left -= 1;
        if !(2..fat.layout.clusters + 2).contains(&cluster) {
            return Err(FatError::Damaged(Damage::LeavesFat(cluster)));
        }
        let end = fat.layout.kind.end_of_chain();
        let entry = fat.fat_entry(cluster)?;
        self.next = match entry {
            0 => return Err(FatError::Damaged(Damage::FreeCluster(cluster))),
            bad if bad == end - 1 => return Err(FatError::Damaged(Damage::BadCluster(cluster))),
            last if last >= end => None,
            following => Some(following),
        };
        Ok(Some(cluster))
    }
}
