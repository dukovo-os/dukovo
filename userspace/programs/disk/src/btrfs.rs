// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Btrfs, made and checked by the kernel's own Btrfs crate (feature
//! `btrfs`; ADRs 0304 and 0305): for mkfs-btrfs(8) and fsck-btrfs(8) on
//! Dukovo, and for `./ob image`, which then writes the Dukovo root with
//! the same crate's writer.
//!
//! [`BlockFile`] gives the crate a [`Device`] as the block device it
//! reads and writes: a disk, a partition or a file.

use std::io;

pub use crate::blockfile::BlockFile;

pub use radix_btrfs::check::{PHASES, Report};
pub use radix_btrfs::chunk::kind;
pub use radix_btrfs::csum::CsumType;
pub use radix_btrfs::make::{Layout, MIN_BYTES, NODESIZE, Options, SECTORSIZE};

use radix_btrfs::csum::CSUM_SIZE;
use radix_btrfs::superblock::{self, LABEL_MAX, Superblock};

use crate::device::Device;
use crate::label::Refused;
use crate::signatures;

/// What a filesystem's errors say, in words.
pub fn describe(err: radix_vfs::Error) -> String {
    match err {
        radix_vfs::Error::NoSpace => {
            format!("the device is too small: a Btrfs needs {} MiB at least", MIN_BYTES >> 20)
        }
        radix_vfs::Error::Io => String::from("the device could not be read or written"),
        radix_vfs::Error::Corrupt => String::from("it is damaged"),
        radix_vfs::Error::UnknownFilesystem => String::from("it holds no Btrfs"),
        radix_vfs::Error::NotSupported => String::from("it uses what Dukovo does not support"),
        other => format!("{other:?}"),
    }
}

/// Makes the Btrfs `options` says on `device`, the whole of it, and wipes
/// the marks of what it held before, a Btrfs's copies of its superblock
/// past the new one's end too; returns the chunks made.
///
/// # Errors
///
/// Why it could not be made, in words.
pub fn make(device: &Device, options: &Options<'_>) -> Result<Layout, String> {
    let file = BlockFile::new(device.part(0, device.sectors()).map_err(|e| e.to_string())?, false);
    let layout = radix_btrfs::make::make(&file.into_ref(), options).map_err(describe)?;
    let written = |e: io::Error| format!("cannot write the device: {e}");
    signatures::wipe(device, "btrfs").map_err(written)?;
    for old in signatures::find(device) {
        if old.name == "btrfs" && old.offset >= layout.total_bytes {
            device.write_at(old.offset, &vec![0u8; old.len]).map_err(written)?;
        }
    }
    device.sync().map_err(written)?;
    Ok(layout)
}

/// Where a device has its superblock, and copies of it if it is that large.
const SUPERBLOCKS: [u64; 3] = [superblock::OFFSET, 64 << 20, 256 << 30];

/// Where the label is in a superblock.
const LABEL_AT: usize = 0x12b;

/// Calls the Btrfs on `device`, which is mounted nowhere, `label`: in its
/// superblock and in the copies that are its own.
///
/// # Errors
///
/// Why it still has its old label: it is damaged, or on several devices,
/// each of which would have to be written.
pub fn set_label(device: &Device, label: &str) -> Result<(), Refused> {
    let mut sb = vec![0; superblock::SIZE];
    device.read_at(superblock::OFFSET, &mut sb)?;
    let own = Superblock::read(&sb).map_err(|error| Refused::Failed(describe(error)))?;
    if own.num_devices != 1 {
        return Err(Refused::Kept("it is on several disks".into()));
    }
    let has_sum = |sb: &[u8]| own.csum_type.matches(&sb[CSUM_SIZE..], &sb[..CSUM_SIZE]);
    for at in SUPERBLOCKS.into_iter().filter(|at| at + superblock::SIZE as u64 <= device.len()) {
        device.read_at(at, &mut sb)?;
        // What is left of another filesystem, or damaged, stays as it is.
        let is_own = sb[0x20..0x30] == own.fsid && sb[0x30..0x38] == at.to_le_bytes();
        if !is_own || !has_sum(&sb) {
            continue;
        }
        let kept = &mut sb[LABEL_AT..LABEL_AT + LABEL_MAX];
        kept.fill(0);
        kept[..label.len()].copy_from_slice(label.as_bytes());
        let sum = own.csum_type.sum(&sb[CSUM_SIZE..]);
        sb[..CSUM_SIZE].copy_from_slice(&sum);
        device.write_at(at, &sb)?;
        device.sync()?;
    }
    Ok(())
}

/// A Btrfs opened to be checked, which nothing changes.
pub struct Checking {
    volume: radix_vfs::mem::KBox<radix_btrfs::Volume>,
}

impl Checking {
    /// The Btrfs on `device`, whose trees the check starts from.
    ///
    /// # Errors
    ///
    /// Why it cannot be checked, in words: it is no Btrfs, or those trees
    /// cannot be read.
    pub fn open(device: &Device) -> Result<Checking, String> {
        let file =
            BlockFile::new(device.part(0, device.sectors()).map_err(|e| e.to_string())?, true);
        let volume = radix_btrfs::Volume::open(file.into_ref()).map_err(describe)?;
        Ok(Checking { volume })
    }

    /// Its UUID.
    pub fn fsid(&self) -> [u8; 16] {
        self.volume.superblock().fsid
    }

    /// Its label, if it has one.
    pub fn label(&self) -> Option<String> {
        self.volume.superblock().label().map(String::from)
    }

    /// Checks it, and its data too if `data`, calling `phase` as each
    /// phase starts.
    ///
    /// # Errors
    ///
    /// Why the check could not go on, in words.
    pub fn check(&self, data: bool, phase: &mut dyn FnMut(usize, &str)) -> Result<Report, String> {
        radix_btrfs::check::check(&self.volume, data, phase).map_err(describe)
    }
}

/// A new random UUID, from the system's random numbers.
pub fn new_uuid(rng: &mut crate::Rng) -> [u8; 16] {
    let mut uuid = [0u8; 16];
    rng.fill(&mut uuid);
    uuid[6] = uuid[6] & 0x0f | 0x40;
    uuid[8] = uuid[8] & 0x3f | 0x80;
    uuid
}
