// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can go wrong when a FAT volume is opened or searched.
//!
//! Each error's text says what is wrong with the volume, in words a person
//! can act on, so that a caller can show it as it is.

use core::fmt;

/// The device could not read a sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoError;

impl fmt::Display for IoError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("the disk could not be read")
    }
}

/// Why a volume's first sector is not a FAT boot sector this crate reads.
///
/// The checks are those of Microsoft's "FAT: General Overview of On-Disk
/// Format", version 1.03, and of the fields that the kind of FAT decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootSectorFault {
    /// The sector does not begin with a jump instruction.
    JumpBytes,
    /// Bytes 510 and 511 are not 0x55 and 0xAA.
    Signature,
    /// Bytes per sector other than 512, 1024, 2048 or 4096.
    BytesPerSector(u32),
    /// Sectors per cluster that is not a power of two up to 128.
    SectorsPerCluster(u8),
    /// No reserved sectors, though the boot sector is one.
    NoReservedSectors,
    /// No FATs.
    NoFats,
    /// Neither total-sectors field is set.
    NoTotalSectors,
    /// Neither FAT-size field is set.
    NoFatSize,
    /// The reserved sectors, FATs and root directory fill the volume.
    TooFewSectors,
    /// More clusters than the 28 bits of a FAT32 entry can number.
    Clusters(u64),
    /// The FAT-size and root-directory fields are those of another kind of
    /// FAT than the number of clusters makes this one.
    Layout {
        /// The number of data clusters, which decides the kind.
        clusters: u32,
    },
    /// The FAT cannot hold an entry for every cluster.
    FatTooSmall,
    /// A FAT32 volume of a version this crate does not know.
    Version(u16),
    /// A FAT32 root directory that starts outside the volume's clusters.
    RootCluster(u32),
    /// A FAT32 volume that keeps only one FAT current, and names one it
    /// does not have.
    ActiveFat(u16),
}

impl fmt::Display for BootSectorFault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            BootSectorFault::JumpBytes => {
                out.write_str("it does not begin with a jump instruction")
            }
            BootSectorFault::Signature => out.write_str("its bytes 510 and 511 are not 0x55 0xAA"),
            BootSectorFault::BytesPerSector(bytes) => write!(
                out,
                "it gives {bytes} bytes per sector, and only 512, 1024, 2048 and 4096 are allowed"
            ),
            BootSectorFault::SectorsPerCluster(sectors) => write!(
                out,
                "it gives {sectors} sectors per cluster, and only the powers of two up to 128 \
                 are allowed"
            ),
            BootSectorFault::NoReservedSectors => out.write_str("it reserves no sectors"),
            BootSectorFault::NoFats => out.write_str("it says the volume has no FAT"),
            BootSectorFault::NoTotalSectors => out.write_str("it gives the volume no size"),
            BootSectorFault::NoFatSize => out.write_str("it gives the FAT no size"),
            BootSectorFault::TooFewSectors => {
                out.write_str("its FATs and root directory take the whole volume")
            }
            BootSectorFault::Clusters(clusters) => {
                write!(out, "it makes {clusters} clusters, more than a FAT can number")
            }
            BootSectorFault::Layout { clusters } => write!(
                out,
                "its FAT size and root directory fields do not suit a volume of {clusters} \
                 clusters"
            ),
            BootSectorFault::FatTooSmall => {
                out.write_str("its FAT is too small to hold an entry for each cluster")
            }
            BootSectorFault::Version(version) => write!(
                out,
                "it has version {}.{}, and only 0.0 exists",
                version >> 8,
                version & 0xFF
            ),
            BootSectorFault::RootCluster(cluster) => write!(
                out,
                "its root directory starts at cluster {cluster}, which the volume does not have"
            ),
            BootSectorFault::ActiveFat(fat) => {
                write!(out, "it names FAT {fat} as the one in use, and the volume has fewer")
            }
        }
    }
}

/// What is wrong in the chain of clusters of a file or a directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// The chain comes back to a cluster it has been through, or is longer
    /// than the volume has clusters.
    ChainLoops,
    /// The chain goes to a cluster number that the volume does not have.
    LeavesFat(u32),
    /// The chain ends before the clusters that the file's size needs.
    ChainEndsEarly {
        /// The clusters the size needs.
        needed: u64,
        /// The clusters the chain has.
        found: u64,
    },
    /// The chain runs into a cluster marked bad.
    BadCluster(u32),
    /// The chain runs into a cluster marked free.
    FreeCluster(u32),
}

impl fmt::Display for Damage {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Damage::ChainLoops => out.write_str("a chain of clusters loops back on itself"),
            Damage::LeavesFat(cluster) => write!(
                out,
                "a chain of clusters goes to cluster {cluster}, which the volume does not have"
            ),
            Damage::ChainEndsEarly { needed, found } => write!(
                out,
                "a file's size needs {needed} clusters and its chain of clusters has {found}"
            ),
            Damage::BadCluster(cluster) => {
                write!(out, "a chain of clusters runs into cluster {cluster}, which is marked bad")
            }
            Damage::FreeCluster(cluster) => {
                write!(out, "a chain of clusters runs into cluster {cluster}, which is marked free")
            }
        }
    }
}

/// Why a FAT volume could not be opened or searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatError {
    /// A sector could not be read.
    Io(IoError),
    /// The device's sectors are not a size a FAT volume can sit on.
    SectorSize(u32),
    /// The first sector is not a boot sector this crate reads.
    BootSector(BootSectorFault),
    /// The volume's tables do not add up.
    Damaged(Damage),
}

impl fmt::Display for FatError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FatError::Io(error) => error.fmt(out),
            FatError::SectorSize(bytes) => write!(
                out,
                "the disk's sectors are {bytes} bytes, and a FAT file system needs a power of \
                 two of 512 or more"
            ),
            FatError::BootSector(fault) => {
                write!(out, "the partition's boot sector is not a valid FAT boot sector: {fault}")
            }
            FatError::Damaged(damage) => write!(
                out,
                "the partition's FAT file system is damaged: {damage}; run a file system check \
                 on the partition"
            ),
        }
    }
}

impl core::error::Error for FatError {}
