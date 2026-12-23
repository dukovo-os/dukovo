// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a volume is called: its label, changed on the volume itself, for a
//! drive a person renames (ADR 1223), and read where FAT keeps it.
//!
//! Each format keeps it in one place: FAT and exFAT in an entry of the top
//! folder, NTFS in the name of its `$Volume` file, Btrfs and ext4 in the
//! superblock. FAT has a second one in its boot sector, which Windows
//! writes when it formats a volume and then leaves as it is, so the entry
//! counts where there is one. Both are changed here.
//!
//! The volume must not be mounted. What is written is one entry, one record
//! or one superblock, and nothing else moves, so a volume pulled out in the
//! middle has its old name or its new one.

use std::io;

use crate::Device;
use crate::fat::{self, Bpb};

/// The formats [`set`] knows, by the names the kernel mounts them under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// FAT12, FAT16 or FAT32.
    Fat,
    /// exFAT.
    Exfat,
    /// NTFS.
    #[cfg(feature = "ntfs")]
    Ntfs,
    /// Btrfs.
    #[cfg(feature = "btrfs")]
    Btrfs,
    /// ext2, ext3 or ext4.
    Ext4,
}

/// Why a volume did not get a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Only this many of its characters fit.
    TooLong(usize),
    /// The format does not keep this character in a label.
    Character(char),
    /// The volume cannot be written as it is: why, in words.
    Kept(String),
    /// It could not be read or written, or is damaged: in words.
    Failed(String),
}

impl From<io::Error> for Refused {
    fn from(error: io::Error) -> Refused {
        Refused::Failed(error.to_string())
    }
}

/// What no FAT name has.
const NOT_IN_FAT: &str = "\"*+,./:;<=>?[\\]|";

/// What no exFAT name has.
const NOT_IN_EXFAT: &str = "\"*/:<>?\\|";

/// The most bytes of the top folder that are looked through: as many as
/// FAT lets a folder have.
const TOP_MAX: u64 = 2 << 20;

impl Format {
    /// The format the kernel mounts as `kind`, if its label can be changed.
    #[must_use]
    pub fn of(kind: &[u8]) -> Option<Format> {
        match kind {
            b"fat" => Some(Format::Fat),
            b"exfat" => Some(Format::Exfat),
            #[cfg(feature = "ntfs")]
            b"ntfs" => Some(Format::Ntfs),
            #[cfg(feature = "btrfs")]
            b"btrfs" => Some(Format::Btrfs),
            b"ext4" => Some(Format::Ext4),
            _ => None,
        }
    }

    /// Whether a volume of this format can be called `label`.
    ///
    /// # Errors
    ///
    /// [`Refused::TooLong`] or [`Refused::Character`].
    pub fn takes(self, label: &str) -> Result<(), Refused> {
        let refused = |c: char| {
            c.is_control()
                || match self {
                    Format::Fat => !c.is_ascii() || NOT_IN_FAT.contains(c),
                    Format::Exfat => NOT_IN_EXFAT.contains(c),
                    _ => false,
                }
        };
        if let Some(c) = label.chars().find(|&c| refused(c)) {
            return Err(Refused::Character(c));
        }
        let (most, size): (usize, fn(char) -> usize) = match self {
            Format::Fat => (11, char::len_utf8),
            Format::Exfat => (11, char::len_utf16),
            // NTFS keeps more, but Windows shows and changes 32.
            #[cfg(feature = "ntfs")]
            Format::Ntfs => (32, char::len_utf16),
            #[cfg(feature = "btrfs")]
            Format::Btrfs => (radix_btrfs::superblock::LABEL_MAX - 1, char::len_utf8),
            Format::Ext4 => (EXT4_NAME.1, char::len_utf8),
        };
        let mut used = 0;
        for (fit, c) in label.chars().enumerate() {
            used += size(c);
            if used > most {
                return Err(Refused::TooLong(fit));
            }
        }
        Ok(())
    }
}

/// Calls the volume of `format` on `device` `label`, at once and for good.
/// FAT keeps it in upper case.
///
/// # Errors
///
/// Why it still has its old label.
pub fn set(device: &Device, format: Format, label: &str) -> Result<(), Refused> {
    format.takes(label)?;
    if label.trim().is_empty() {
        return Err(Refused::Failed("a label is more than spaces".into()));
    }
    match format {
        Format::Fat => set_fat(device, label)?,
        Format::Exfat => set_exfat(device, label)?,
        #[cfg(feature = "ntfs")]
        Format::Ntfs => crate::ntfs::set_label(device, label)?,
        #[cfg(feature = "btrfs")]
        Format::Btrfs => crate::btrfs::set_label(device, label)?,
        Format::Ext4 => set_ext4(device, label)?,
    }
    Ok(device.sync()?)
}

/// Reads this many bytes at an offset; `None` past the end or on an error.
type Read<'a> = dyn FnMut(u64, usize) -> Option<Vec<u8>> + 'a;

/// The label in the top folder of the FAT volume with the boot sector
/// `boot`, which `read` reads; `None` if it has none there.
#[must_use]
pub fn of_fat(boot: &[u8], read: &mut Read<'_>) -> Option<String> {
    let mut label = None;
    let _ = Top::fat(&Bpb::parse(boot).ok()?).walk(read, &mut |_, entry| {
        if fat_slot(entry) == Slot::Label {
            label = Some(String::from_utf8_lossy(&entry[..11]).trim_end().to_owned());
        }
        label.is_none()
    });
    label.filter(|label| !label.is_empty())
}

fn set_fat(device: &Device, label: &str) -> Result<(), Refused> {
    let name = fat::label_bytes(label).map_err(Refused::Failed)?;
    let sector = device.sector_size() as usize;
    let mut boot = vec![0; sector.max(512)];
    device.read_at(0, &mut boot)?;
    let bpb = Bpb::parse(&boot).map_err(Refused::Failed)?;
    let mut entry = [0; ENTRY];
    entry[..11].copy_from_slice(&name);
    entry[11] = FAT_LABEL;
    let (date, time) = fat::dos_time(fat::unix_now());
    entry[22..24].copy_from_slice(&time.to_le_bytes());
    entry[24..26].copy_from_slice(&date.to_le_bytes());
    // A top folder with no room for it leaves the boot sector's, which is
    // the one that counts then.
    Top::fat(&bpb).put(device, fat_slot, &entry)?;

    let at = if bpb.bits == 32 { 64 } else { 36 };
    if boot[at + 2] != 0x29 {
        return Ok(());
    }
    let mut places = vec![0];
    if bpb.bits == 32 && (1..bpb.reserved).contains(&bpb.backup_boot) {
        places.push(u64::from(bpb.backup_boot) * u64::from(bpb.sector_size));
    }
    for place in places {
        let mut copy = vec![0; boot.len()];
        device.read_at(place, &mut copy)?;
        if copy == boot {
            copy[at + 7..at + 18].copy_from_slice(&name);
            device.write_at(place, &copy)?;
        }
    }
    Ok(())
}

fn set_exfat(device: &Device, label: &str) -> Result<(), Refused> {
    let mut boot = [0; 512];
    device.read_at(0, &mut boot)?;
    let units: Vec<u16> = label.encode_utf16().collect();
    let mut entry = [0; ENTRY];
    entry[0] = EXFAT_LABEL;
    entry[1] = units.len() as u8;
    for (to, unit) in entry[2..].as_chunks_mut::<2>().0.iter_mut().zip(units) {
        *to = unit.to_le_bytes();
    }
    let mut top = Top::exfat(&boot)
        .ok_or_else(|| Refused::Failed("its boot sector is no exFAT one".into()))?;
    if top.put(device, exfat_slot, &entry)? {
        return Ok(());
    }
    Err(Refused::Failed("its top folder has no room for a label".into()))
}

/// The size of an entry of a FAT or exFAT folder.
const ENTRY: usize = 32;

/// What an entry of a top folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// The volume's label.
    Label,
    /// Nothing, among others.
    Free,
    /// Nothing, and nothing comes after it.
    End,
    /// Of a file.
    File,
}

/// The attributes of FAT's label. A part of a long name has this one too,
/// among others.
const FAT_LABEL: u8 = 0x08;

fn fat_slot(entry: &[u8; ENTRY]) -> Slot {
    match entry[0] {
        0 => Slot::End,
        0xe5 => Slot::Free,
        _ if entry[11] & 0x3f == 0x0f => Slot::File,
        _ if entry[11] & FAT_LABEL != 0 => Slot::Label,
        _ => Slot::File,
    }
}

/// The type of exFAT's label entry.
const EXFAT_LABEL: u8 = 0x83;

fn exfat_slot(entry: &[u8; ENTRY]) -> Slot {
    match entry[0] {
        0 => Slot::End,
        EXFAT_LABEL => Slot::Label,
        kind if kind & 0x80 == 0 => Slot::Free,
        _ => Slot::File,
    }
}

/// Where a FAT or exFAT volume keeps its top folder.
struct Top {
    /// FAT12's and FAT16's is in one piece: its place and its length.
    fixed: Option<(u64, u64)>,
    /// Else the first of its clusters.
    first: u32,
    /// Where the allocation table in use is.
    table: u64,
    /// The bits of the table's entries that count.
    mask: u32,
    /// Where cluster 2, the first, is.
    heap: u64,
    /// The size of a cluster.
    cluster: u64,
    /// How many clusters there are.
    clusters: u32,
}

impl Top {
    fn fat(bpb: &Bpb) -> Top {
        let sector = u64::from(bpb.sector_size);
        let table =
            |n: u32| (u64::from(bpb.reserved) + u64::from(n) * u64::from(bpb.fat_sectors)) * sector;
        // Bit 7: only the table that the low bits name is kept current.
        let one = bpb.ext_flags & 0x80 != 0;
        let current = u32::from(bpb.ext_flags & 0x0f);
        let current = if one && current < bpb.fats { current } else { 0 };
        Top {
            fixed: (bpb.bits != 32)
                .then(|| (table(bpb.fats), u64::from(bpb.root_entries) * ENTRY as u64)),
            first: bpb.root_cluster,
            table: table(current),
            mask: 0x0fff_ffff,
            heap: bpb.cluster_offset(2),
            cluster: u64::from(bpb.cluster_bytes()),
            clusters: bpb.clusters,
        }
    }

    fn exfat(boot: &[u8; 512]) -> Option<Top> {
        let u32_at =
            |at: usize| u32::from_le_bytes([boot[at], boot[at + 1], boot[at + 2], boot[at + 3]]);
        let (sector, sectors) = (boot[108], boot[109]);
        if &boot[3..11] != b"EXFAT   " || !(9..=12).contains(&sector) || sectors > 25 - sector {
            return None;
        }
        // Of two tables, the second counts if the volume says so.
        let second = boot[110] == 2 && boot[106] & 1 != 0;
        let table = u64::from(u32_at(80)) + if second { u64::from(u32_at(84)) } else { 0 };
        Some(Top {
            fixed: None,
            first: u32_at(96),
            table: table << sector,
            mask: u32::MAX,
            heap: u64::from(u32_at(88)) << sector,
            cluster: 1 << (sector + sectors),
            clusters: u32_at(92),
        })
    }

    /// Goes through the folder's entries, giving `see` the place and the
    /// bytes of each while it says to go on. An error is a piece that could
    /// not be read.
    fn walk(
        &self,
        read: &mut Read<'_>,
        see: &mut dyn FnMut(u64, &[u8; ENTRY]) -> bool,
    ) -> Result<(), Refused> {
        let lost = || Refused::Failed("its top folder cannot be read".into());
        // A part at a time: exFAT's clusters can be of 32 MiB.
        const PART: u64 = 64 << 10;
        let (mut cluster, mut left) = (self.first, TOP_MAX);
        loop {
            let (start, len) = match self.fixed {
                Some(piece) => piece,
                // Past the last cluster, or no cluster's number.
                None if !(2..self.clusters.saturating_add(2)).contains(&cluster) => return Ok(()),
                None => (self.heap + u64::from(cluster - 2) * self.cluster, self.cluster),
            };
            let end = start + len.min(left);
            left -= end - start;
            let mut at = start;
            while at < end {
                let part = read(at, PART.min(end - at) as usize).ok_or_else(lost)?;
                for (n, entry) in part.as_chunks::<ENTRY>().0.iter().enumerate() {
                    if !see(at + (n * ENTRY) as u64, entry) {
                        return Ok(());
                    }
                }
                at += PART;
            }
            if self.fixed.is_some() || left == 0 {
                return Ok(());
            }
            let next = read(self.table + 4 * u64::from(cluster), 4).ok_or_else(lost)?;
            cluster = u32::from_le_bytes([next[0], next[1], next[2], next[3]]) & self.mask;
        }
    }

    /// Puts `entry` in the place of the label's, or in a free one: whether
    /// there is one. `slot` says what an entry is.
    fn put(
        &mut self,
        device: &Device,
        slot: fn(&[u8; ENTRY]) -> Slot,
        entry: &[u8; ENTRY],
    ) -> Result<bool, Refused> {
        let (mut label, mut free, mut end) = (None, None, None);
        // The one after the end, if the folder goes on, and its first byte.
        let mut after = None;
        let mut read = |at: u64, len: usize| {
            let mut bytes = vec![0; len];
            device.read_at(at, &mut bytes).ok().map(|()| bytes)
        };
        self.walk(&mut read, &mut |at, bytes| {
            if end.is_some() {
                after = Some((at, bytes[0]));
                return false;
            }
            match slot(bytes) {
                Slot::Label => label = Some(at),
                Slot::Free => free = free.or(Some(at)),
                Slot::End => end = Some(at),
                Slot::File => {}
            }
            // What is beneath the end counts only if the end moves.
            label.is_none() && !(end.is_some() && free.is_some())
        })?;
        let Some(at) = label.or(free).or(end) else { return Ok(false) };
        if let (true, Some((next, 1..))) = (Some(at) == end, after) {
            // The end moves on by one, before its place is taken.
            write_in(device, next, &[0; ENTRY])?;
            device.sync()?;
        }
        write_in(device, at, entry)?;
        Ok(true)
    }
}

/// Writes `bytes` at `offset`, with the whole sectors they are in: a disk
/// writes no less.
fn write_in(device: &Device, offset: u64, bytes: &[u8]) -> io::Result<()> {
    let sector = u64::from(device.sector_size());
    let (start, end) =
        (offset / sector * sector, (offset + bytes.len() as u64).next_multiple_of(sector));
    let mut whole = vec![0; (end - start) as usize];
    device.read_at(start, &mut whole)?;
    let at = (offset - start) as usize;
    whole[at..at + bytes.len()].copy_from_slice(bytes);
    device.write_at(start, &whole)
}

/// Where the superblock of ext2, ext3 and ext4 is, and its length.
const EXT4_SUPER: (u64, usize) = (1024, 1024);

/// Where the name is in it, and how many bytes it has at the most.
const EXT4_NAME: (usize, usize) = (0x78, 16);

/// Where its checksum is, over all before it.
const EXT4_SUM: usize = 0x3fc;

fn set_ext4(device: &Device, label: &str) -> Result<(), Refused> {
    let mut sb = vec![0; EXT4_SUPER.1];
    device.read_at(EXT4_SUPER.0, &mut sb)?;
    let u32_at = |at: usize| u32::from_le_bytes([sb[at], sb[at + 1], sb[at + 2], sb[at + 3]]);
    if sb[0x38..0x3a] != [0x53, 0xef] {
        return Err(Refused::Failed("it has no ext4 superblock".into()));
    }
    let (journal_left, has_sum) = (u32_at(0x60) & 0x4 != 0, u32_at(0x64) & 0x400 != 0);
    if journal_left {
        // The journal can hold a superblock with the old name.
        return Err(Refused::Kept("it was not unmounted, and has to be mounted once first".into()));
    }
    if has_sum && u32_at(EXT4_SUM) != crc32c(&sb[..EXT4_SUM]) {
        return Err(Refused::Failed("its superblock is damaged".into()));
    }
    let name = &mut sb[EXT4_NAME.0..EXT4_NAME.0 + EXT4_NAME.1];
    name.fill(0);
    name[..label.len()].copy_from_slice(label.as_bytes());
    if has_sum {
        let sum = crc32c(&sb[..EXT4_SUM]);
        sb[EXT4_SUM..].copy_from_slice(&sum.to_le_bytes());
    }
    Ok(write_in(device, EXT4_SUPER.0, &sb)?)
}

/// The CRC-32C of `bytes` as ext4 keeps it, with no last inversion. One
/// kilobyte at a time is asked for, so it needs no table.
fn crc32c(bytes: &[u8]) -> u32 {
    bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            if crc & 1 == 1 { crc >> 1 ^ 0x82f6_3b78 } else { crc >> 1 }
        })
    })
}
