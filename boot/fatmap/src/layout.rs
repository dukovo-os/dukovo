// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot sector: where the FAT, the root directory and the data are.
//!
//! The kind of FAT is decided by the number of data clusters alone: fewer
//! than 4085 is FAT12, fewer than 65525 FAT16, else FAT32 (Microsoft's
//! specification, section "FAT Type Determination"). The type text in the
//! boot sector ("FAT32   ") is never read: formatters have written it
//! wrongly, and the specification says it decides nothing. A boot sector
//! whose other fields do not suit the kind its cluster count makes is
//! refused, since reading it as that kind would follow the wrong tables.
//!
//! `Layout::parse` is a pure function of the 512 bytes, so every refusal is
//! tested without a disk.

use crate::error::BootSectorFault;

/// The most clusters a FAT32 volume has: its entries have 28 bits, and the
/// values from 0x0FFF_FFF7 up mean "bad cluster" and "end of chain".
const MAX_CLUSTERS: u32 = 0x0FFF_FFF5;

/// The kind of FAT a volume is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatKind {
    /// 12-bit entries: fewer than 4085 clusters.
    Fat12,
    /// 16-bit entries: 4085 to 65524 clusters.
    Fat16,
    /// 32-bit entries, of which 28 bits count: 65525 clusters or more.
    Fat32,
}

impl FatKind {
    fn of(clusters: u32) -> FatKind {
        if clusters < 4085 {
            FatKind::Fat12
        } else if clusters < 65525 {
            FatKind::Fat16
        } else {
            FatKind::Fat32
        }
    }

    /// The least entry value that ends a chain. The value just below it
    /// marks a bad cluster.
    pub(crate) fn end_of_chain(self) -> u32 {
        match self {
            FatKind::Fat12 => 0xFF8,
            FatKind::Fat16 => 0xFFF8,
            FatKind::Fat32 => 0x0FFF_FFF8,
        }
    }

    /// Where `cluster`'s entry starts, in bytes from the start of the FAT.
    pub(crate) fn entry_offset(self, cluster: u32) -> u64 {
        let cluster = u64::from(cluster);
        match self {
            FatKind::Fat12 => cluster + cluster / 2,
            FatKind::Fat16 => cluster * 2,
            FatKind::Fat32 => cluster * 4,
        }
    }

    /// How many bytes hold an entry. A FAT12 entry is 12 bits and starts
    /// on a nibble, so two bytes always hold it.
    pub(crate) fn entry_width(self) -> u8 {
        match self {
            FatKind::Fat12 | FatKind::Fat16 => 2,
            FatKind::Fat32 => 4,
        }
    }
}

/// Where a directory's entries are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    /// The root directory of FAT12 and FAT16: a fixed run of sectors
    /// between the FATs and the data.
    Fixed {
        /// Its first sector.
        sector: u64,
        /// How many sectors it has.
        sectors: u64,
    },
    /// A chain of clusters from this one: every other directory, and
    /// FAT32's root.
    Chain(u32),
}

/// What the boot sector says about where things are.
///
/// Sectors are the volume's own, `bytes_per_sector` bytes each, counted
/// from the volume's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) kind: FatKind,
    pub(crate) bytes_per_sector: u32,
    pub(crate) sectors_per_cluster: u32,
    /// How many data clusters there are, numbered from 2.
    pub(crate) clusters: u32,
    /// The first sector of the FAT that is in use.
    pub(crate) fat_sector: u64,
    pub(crate) root: Dir,
    /// The first sector of cluster 2.
    pub(crate) data_sector: u64,
}

fn le16(boot: &[u8; 512], at: usize) -> u16 {
    u16::from_le_bytes([boot[at], boot[at + 1]])
}

fn le32(boot: &[u8; 512], at: usize) -> u32 {
    u32::from_le_bytes([boot[at], boot[at + 1], boot[at + 2], boot[at + 3]])
}

impl Layout {
    /// Reads the boot sector `boot`.
    pub(crate) fn parse(boot: &[u8; 512]) -> Result<Layout, BootSectorFault> {
        if !(boot[0] == 0xEB && boot[2] == 0x90 || boot[0] == 0xE9) {
            return Err(BootSectorFault::JumpBytes);
        }
        if boot[510] != 0x55 || boot[511] != 0xAA {
            return Err(BootSectorFault::Signature);
        }
        let bytes_per_sector = u32::from(le16(boot, 11));
        if !(512..=4096).contains(&bytes_per_sector) || !bytes_per_sector.is_power_of_two() {
            return Err(BootSectorFault::BytesPerSector(bytes_per_sector));
        }
        let sectors_per_cluster = boot[13];
        if !sectors_per_cluster.is_power_of_two() || sectors_per_cluster > 128 {
            return Err(BootSectorFault::SectorsPerCluster(sectors_per_cluster));
        }
        let reserved = u64::from(le16(boot, 14));
        if reserved == 0 {
            return Err(BootSectorFault::NoReservedSectors);
        }
        let fats = u64::from(boot[16]);
        if fats == 0 {
            return Err(BootSectorFault::NoFats);
        }
        let root_entries = u64::from(le16(boot, 17));
        let total16 = le16(boot, 19);
        let total = if total16 != 0 { u64::from(total16) } else { u64::from(le32(boot, 32)) };
        if total == 0 {
            return Err(BootSectorFault::NoTotalSectors);
        }
        let fat_size16 = le16(boot, 22);
        let fat_size =
            if fat_size16 != 0 { u64::from(fat_size16) } else { u64::from(le32(boot, 36)) };
        if fat_size == 0 {
            return Err(BootSectorFault::NoFatSize);
        }

        let root_sectors = (root_entries * 32).div_ceil(u64::from(bytes_per_sector));
        let data_sector = reserved + fats * fat_size + root_sectors;
        if total <= data_sector {
            return Err(BootSectorFault::TooFewSectors);
        }
        let clusters = (total - data_sector) / u64::from(sectors_per_cluster);
        let Some(clusters) = u32::try_from(clusters).ok().filter(|&count| count <= MAX_CLUSTERS)
        else {
            return Err(BootSectorFault::Clusters(clusters));
        };

        // FAT32 keeps the FAT's size in the 32-bit field alone and has no
        // fixed root directory, FAT12 and FAT16 the reverse: a volume
        // whose fields say one and whose cluster count says the other
        // cannot be read as either.
        let kind = FatKind::of(clusters);
        let fat32_fields = fat_size16 == 0;
        if (kind == FatKind::Fat32) != fat32_fields || (root_entries == 0) != fat32_fields {
            return Err(BootSectorFault::Layout { clusters });
        }
        let last_cluster = clusters + 1;
        if kind.entry_offset(last_cluster) + u64::from(kind.entry_width())
            > fat_size * u64::from(bytes_per_sector)
        {
            return Err(BootSectorFault::FatTooSmall);
        }

        let (root, active_fat) = if kind == FatKind::Fat32 {
            let (root_cluster, active_fat) = fat32_fields_of(boot, last_cluster, fats)?;
            (Dir::Chain(root_cluster), active_fat)
        } else {
            (Dir::Fixed { sector: reserved + fats * fat_size, sectors: root_sectors }, 0)
        };
        Ok(Layout {
            kind,
            bytes_per_sector,
            sectors_per_cluster: u32::from(sectors_per_cluster),
            clusters,
            fat_sector: reserved + active_fat * fat_size,
            root,
            data_sector,
        })
    }
}

/// The root directory's first cluster and the number of the FAT in use,
/// from the fields only a FAT32 boot sector has. `last_cluster` is the
/// highest cluster number the volume has, `fats` how many FATs it has.
fn fat32_fields_of(
    boot: &[u8; 512],
    last_cluster: u32,
    fats: u64,
) -> Result<(u32, u64), BootSectorFault> {
    let version = le16(boot, 42);
    if version != 0 {
        return Err(BootSectorFault::Version(version));
    }
    let root_cluster = le32(boot, 44);
    if !(2..=last_cluster).contains(&root_cluster) {
        return Err(BootSectorFault::RootCluster(root_cluster));
    }
    // With mirroring off (bit 7 of the flags) the FATs differ, and only the
    // one the low four bits name is right.
    let flags = le16(boot, 40);
    if flags & 0x80 == 0 {
        return Ok((root_cluster, 0));
    }
    let active_fat = flags & 0x0F;
    if u64::from(active_fat) >= fats {
        return Err(BootSectorFault::ActiveFat(active_fat));
    }
    Ok((root_cluster, u64::from(active_fat)))
}
