// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The input as a FAT volume of 512-byte sectors, which the boot manager
//! reads from the EFI system partition to find where GRUB's environment
//! blocks lie: the lookup of each of the three files it writes in place.
//! A volume that is damaged answers with an error, never a panic or a walk
//! that does not end.

#![forbid(unsafe_code)]
#![no_main]

use fatmap::{Fat, IoError, Sectors};
use libfuzzer_sys::fuzz_target;

/// The files the boot manager's state is in.
const PATHS: [&str; 3] = ["boot/grub/grubenv", "boot/grub/state", "boot/grub/once"];

const SECTOR: usize = 512;

/// The input, read by sectors; a sector past its end cannot be read, as on
/// a device that ends there.
struct Volume<'a>(&'a [u8]);

impl Sectors for Volume<'_> {
    fn sector_size(&self) -> u32 {
        SECTOR as u32
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        let start =
            usize::try_from(lba).ok().and_then(|lba| lba.checked_mul(SECTOR)).ok_or(IoError)?;
        let end = start.checked_add(buf.len()).ok_or(IoError)?;
        buf.copy_from_slice(self.0.get(start..end).ok_or(IoError)?);
        Ok(())
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(mut fat) = Fat::open(Volume(data)) else { return };
    let sector = u64::from(fat.bytes_per_sector());
    for path in PATHS {
        let Ok(Some(located)) = fat.locate(path) else { continue };
        // The runs hold the file's bytes and no sector past them.
        let held: u64 = located.runs.iter().map(|run| u64::from(run.sectors)).sum();
        assert_eq!(held, u64::from(located.size).div_ceil(sector));
    }
});
