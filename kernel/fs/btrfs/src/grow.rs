// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! New chunks: more of the device for data, metadata or the chunk tree,
//! when every block group of that kind is full (ADR 0131).
//!
//! A chunk is made in memory first: the free ranges of the disks it lies
//! on, its logical addresses after every other chunk, and its block
//! group's free space, so that its space may be taken at once, even by
//! the changes that record it. The commit records it, as Linux does at
//! the end of the transaction that made it: its chunk item, and for a
//! chunk of the chunk tree its copy in the superblock's system chunk
//! array; a device extent for each stripe; each disk's bytes used; its
//! block group item; and its free-space info.
//!
//! Its size is Linux's: 1 GiB for data, 256 MiB for metadata (1 GiB on a
//! filesystem over 50 GiB) and 32 MiB for the chunk tree, but at most a
//! tenth of the filesystem's disks, rounded up to 16 MiB; and less when
//! no free range of the disks is that large.
//!
//! Its stripes go on the disks with the largest free ranges, as Linux's
//! `gather_device_info` picks them (ADR 0153): one for single, two on one
//! disk for DUP, one on each of two, three or four disks for RAID1,
//! RAID1C3 and RAID1C4, and on as many disks as have room for RAID0 and,
//! in pairs, RAID10. Disks that are missing get one only when too few of
//! those that are there have room (ADR 1344). Such a chunk is as the ones
//! made before the disk was lost: it lacks a copy until the disk is
//! replaced or comes back, and a scrub then writes it as it does theirs.

use radix_vfs::mem::{self, KVec};
use radix_vfs::{Error, Result};

use crate::chunk::{Chunk, Stripe, kind};
use crate::cow::Writer;
use crate::format::{Key, item, tree, u64_at};
use crate::space::{self, Ranges};
use crate::tree::{Cursor, MAX_LEVEL};
use crate::volume::{DEV_ITEMS, Disk, MAX_DISKS, Volume};

/// The start of every device, never allocated, as on Linux: room for a
/// boot loader and the first superblock.
const RESERVED: u64 = 1 << 20;

/// The stripe length every chunk item gives, and the unit of a chunk's
/// length.
const STRIPE_LEN: u64 = 64 << 10;

/// The tenth of the device a chunk may take is rounded up to this.
const ROUND: u64 = 16 << 20;

/// The smallest stripe made when the device has no room for a larger one.
const MIN_STRIPE: u64 = 1 << 20;

/// Where the superblock keeps its system chunk array, its size, and the
/// most it holds.
const SYS_ARRAY_SIZE_AT: usize = 0xa0;
const SYS_ARRAY_AT: usize = 0x32b;
const SYS_ARRAY_MAX: usize = 2048;

/// Where the superblock keeps its total bytes and its count of disks.
const TOTAL_BYTES_AT: usize = 0x70;
const NUM_DEVICES_AT: usize = 0x88;

/// Where a device item keeps its total and used bytes.
const DEV_TOTAL_AT: usize = 8;
const DEV_USED_AT: usize = 16;

/// A device extent item: the chunk tree, the chunk's object ID, its
/// logical start, its length, and the chunk tree's UUID.
const DEV_EXTENT_SIZE: usize = 48;

/// A block group item: bytes used, the chunk's object ID, flags.
const GROUP_ITEM_SIZE: usize = 24;

/// A free-space info item: how many extents or bitmaps, flags.
const FREE_SPACE_INFO_SIZE: usize = 8;

/// The trees a commit changes, each a path of blocks it may copy: the
/// extent, free-space, block group, root, chunk, device and checksum
/// trees, and a subvolume's.
const COMMIT_PATHS: u64 = 8;

/// The paths of blocks one change may copy, beyond the commit's.
const CHANGE_PATHS: u64 = 8;

/// The most chunks made to find room for one change.
const MAX_NEW: usize = 4;

/// The bytes of waiting data for each byte of metadata that writing it back
/// may take. A page that is an extent of its own takes the most: its file
/// extent item, its extent item and its checksum are 160 bytes, and twice
/// that in leaves that have just split.
const DATA_SHARE: u64 = 8;

/// The bytes of data for each byte kept for its items where data and
/// metadata share block groups.
const MIXED_SHARE: u64 = 32;

/// What a change needs metadata's room for, so that whatever was accepted
/// before still finds room after it (ADRs 0131 and 1262).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Wants {
    /// To add or change something.
    Change,
    /// To let this many bytes of data wait to be written back.
    Wait(u64),
    /// To write back what was accepted before.
    WriteBack,
    /// To free more than it takes: removing, cutting.
    Free,
}

fn put_u64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A disk as chunks use it.
pub(crate) struct Device {
    devid: u64,
    /// Whether its chunks move off it, for it to be removed (ADR 0159).
    leaving: bool,
    /// Its size, as its device item says.
    total: u64,
    /// The ranges its device extents take, and those of chunks made.
    used: Ranges,
}

impl Device {
    /// Whether chunks may go on it, and it is there to be written, now, and
    /// will be after a power cut.
    fn is_there(&self, volume: &Volume) -> bool {
        let there = |d: &Disk| d.devid == self.devid && d.present() && !d.rebuilding();
        !self.leaving && !volume.read_only() && volume.disks().iter().any(there)
    }

    /// The ranges no chunk takes, past the [`RESERVED`] start: where each
    /// starts and ends.
    fn holes(&self) -> impl Iterator<Item = (u64, u64)> {
        let mut from = RESERVED;
        let taken = self.used.iter().copied().chain(core::iter::once((self.total, self.total)));
        taken.filter_map(move |(start, end)| {
            let hole = (from, start.min(self.total));
            from = from.max(end);
            (hole.0 < hole.1).then_some(hole)
        })
    }

    /// Its bytes that chunks with `stripes` stripes on it could still take:
    /// a range too short for the smallest stripes is no room.
    fn unallocated(&self, stripes: usize) -> u64 {
        let lengths = self.holes().map(|(start, end)| end - start);
        lengths.filter(|&len| len >= MIN_STRIPE * stripes as u64).sum()
    }
}

/// The disks as chunks use them, read at the first chunk made.
pub(crate) struct Devices {
    list: KVec<Device>,
    /// The chunk tree's UUID, which every device extent names.
    chunk_tree_uuid: [u8; 16],
}

impl Devices {
    /// Whether chunks may go on `device`, though it is missing, or as good
    /// as missing until it is rebuilt: not while a disk is being removed,
    /// whose data is to have as many copies on the disks left.
    fn may_lack(&self, device: &Device, volume: &Volume) -> bool {
        !device.is_there(volume) && !self.list.iter().any(|d| d.leaving)
    }
}

/// The chunks a transaction made, and what they change that the commit
/// writes to the superblock.
pub(crate) struct Grown {
    /// Chunks made that the trees do not record yet.
    pub made: KVec<Chunk>,
    /// The disks, read at the first chunk made.
    pub devices: Option<Devices>,
    /// Entries for the system chunk array: a key and a chunk item each.
    pub sys_chunks: KVec<u8>,
    /// The chunks a balance removed that the system chunk array names, by
    /// their start, for the commit to take out (ADR 0159).
    pub sys_dropped: KVec<u64>,
    /// The flags new chunks of data, metadata and the chunk tree take
    /// while a balance converts them to another profile.
    pub targets: [Option<u64>; 3],
    /// Disks added less disks removed since the last commit, and their
    /// bytes, for the superblock's count and total.
    pub disks: (i64, i64),
}

impl Grown {
    /// No chunks made.
    pub(crate) fn new() -> Grown {
        Grown {
            made: mem::vec(),
            devices: None,
            sys_chunks: mem::vec(),
            sys_dropped: mem::vec(),
            targets: [None; 3],
            disks: (0, 0),
        }
    }

    /// Where `targets` keeps the target of `want`: data, metadata, or
    /// the chunk tree.
    pub(crate) fn target_at(want: u64) -> usize {
        if want & kind::DATA != 0 {
            0
        } else if want & kind::METADATA != 0 {
            1
        } else {
            2
        }
    }
}

/// How many disks chunks of `profile` ([`kind`]) need, at least; `None`
/// for a profile Radix does not write.
pub(crate) fn disks_needed(profile: u64) -> Option<usize> {
    Layout::of(profile).map(|l| l.min)
}

/// The bytes chunks of the profile in `flags` ([`kind`]) could hold with
/// the disks of `volume` to themselves.
pub(crate) fn capacity(volume: &Volume, flags: u64) -> Result<u64> {
    let layout = Layout::of(flags & kind::PROFILE).ok_or(Error::NotSupported)?;
    let mut totals = [0; MAX_DISKS];
    let mut n = 0;
    for disk in volume.disks().iter().filter(|d| !d.gone()) {
        *totals.get_mut(n).ok_or(Error::Corrupt)? =
            crate::replace::total_bytes(volume, disk.devid)?;
        n += 1;
    }
    Ok(layout.room(&mut totals[..n], &mut []))
}

/// How a profile lays a chunk's stripes out: on how few and how many
/// disks, with how many copies of each byte, and how many stripes on
/// each disk.
#[derive(Clone, Copy)]
struct Layout {
    min: usize,
    max: usize,
    /// Copies of each byte, on distinct disks but for DUP.
    copies: usize,
    /// The stripes of one disk: two for DUP.
    per_disk: usize,
}

impl Layout {
    /// The layout of `profile` ([`kind`]), or `None` for RAID5 and RAID6,
    /// which Radix does not write.
    fn of(profile: u64) -> Option<Layout> {
        let (min, max, copies, per_disk) = match profile {
            0 => (1, 1, 1, 1),
            kind::DUP => (1, 1, 2, 2),
            kind::RAID1 => (2, 2, 2, 1),
            kind::RAID1C3 => (3, 3, 3, 1),
            kind::RAID1C4 => (4, 4, 4, 1),
            kind::RAID0 => (1, MAX_DISKS, 1, 1),
            kind::RAID10 => (2, MAX_DISKS, 2, 1),
            _ => return None,
        };
        Some(Layout { min, max, copies, per_disk })
    }

    /// Whether its stripes go in pairs of copies on as many disks as
    /// have room: RAID10.
    fn paired(&self) -> bool {
        self.copies == 2 && self.per_disk == 1 && self.max > 2
    }

    /// How many stripes' worth of a chunk's bytes `disks` disks hold: the
    /// stripes that are not copies.
    fn data_stripes(&self, disks: usize) -> u64 {
        (disks * self.per_disk / self.copies).max(1) as u64
    }

    /// Whether its copies of a byte are on as many disks, so that a chunk
    /// may lack a disk and still hold every byte.
    fn mirrored(&self) -> bool {
        self.copies > 1 && self.per_disk == 1
    }

    /// The bytes chunks of this layout could still hold on disks with
    /// `there` bytes free each, and on missing ones with `missing`, taken
    /// as [`pick_disks`] takes them: the disks that are there alone, then
    /// what is left on those with missing ones for the other copies. Where
    /// it takes two missing disks or more to go on, it may be more than
    /// this says, but never less; it is counted again after each change.
    fn room(&self, there: &mut [u64], missing: &mut [u64]) -> u64 {
        if self.per_disk > 1 {
            return there.iter().sum::<u64>() / self.per_disk as u64;
        }
        let room = spread(there, self.copies);
        if !self.mirrored() {
            return room;
        }
        // A byte has one copy at most on each disk, so each disk has then
        // used `room` of its bytes, or all of them.
        let (mut left, mut least) = (0, u64::MAX);
        for rest in there.iter().map(|free| free.saturating_sub(room)) {
            if rest >= MIN_STRIPE {
                left += 1;
                least = least.min(rest);
            }
        }
        if left == 0 || left >= self.copies {
            return room;
        }
        room + least.min(spread(missing, self.copies - left))
    }
}

/// The bytes that `copies` copies of each could take on disks with `free`
/// bytes each, the copies of a byte on distinct disks: the least, over `j`
/// below `copies`, of the sum without the `j` largest over `copies - j`, as
/// Linux's `btrfs_calc_avail_data_space` reckons it.
fn spread(free: &mut [u64], copies: usize) -> u64 {
    let sum: u64 = free.iter().sum();
    free.sort_unstable_by(|a, b| b.cmp(a));
    let mut room = sum / copies as u64;
    let mut top = 0;
    for (j, &largest) in free.iter().enumerate().take(copies - 1) {
        top += largest;
        room = room.min((sum - top) / (copies - j - 1) as u64);
    }
    room
}

impl Writer {
    /// Makes a chunk that holds `want` ([`kind`]), with room for `size`
    /// bytes, from the disks' free ranges.
    ///
    /// Fails with [`Error::NoSpace`], changing nothing, when no free range
    /// is large enough on as many disks as its profile needs, or there is
    /// no group of metadata or system blocks to take a profile from.
    #[inline(never)]
    pub(crate) fn new_chunk(&mut self, volume: &Volume, want: u64, size: u64) -> Result<()> {
        let flags = self.new_flags(want).ok_or(Error::NoSpace)?;
        let layout = Layout::of(flags & kind::PROFILE).ok_or(Error::NoSpace)?;
        if self.grown.devices.is_none() {
            self.grown.devices = Some(read_devices(volume)?);
        }
        let devices = self.grown.devices.as_ref().ok_or(Error::Corrupt)?;
        let there = |d: &&Device| d.is_there(volume);
        let total: u64 = devices.list.iter().filter(there).map(|d| d.total).sum();
        let usual: u64 = if flags & kind::DATA != 0 {
            1 << 30
        } else if flags & kind::METADATA != 0 {
            if total > 50 << 30 { 1 << 30 } else { 256 << 20 }
        } else {
            32 << 20
        };
        let length = usual.min((total / 10).next_multiple_of(ROUND));
        let (picked, stripe, disks) = pick_disks(volume, devices, layout, length, size)?;
        if flags & kind::SYSTEM != 0 {
            let written = crate::format::u32_at(&volume.superblock_bytes()?, SYS_ARRAY_SIZE_AT);
            let array = written as usize + self.grown.sys_chunks.len();
            let entry = Key::SIZE + Chunk::item_size(disks * layout.per_disk);
            let pending = self.grown.made.iter().filter(|c| c.kind & kind::SYSTEM != 0).count();
            if array + entry * (pending + 1) > SYS_ARRAY_MAX {
                return Err(Error::NoSpace);
            }
        }
        let start = volume.with_chunks(crate::chunk::ChunkMap::end);
        // From here on only memory runs short, and a half made chunk
        // leaves the writer refusing changes.
        let made = self.add_chunk(volume, start, flags, layout, &picked[..disks], stripe);
        if let Err(why) = made {
            self.break_off(why);
        }
        made
    }

    /// Adds the chunk of `layout` at `start`, its stripes of `stripe`
    /// bytes from where `picked` says on each disk.
    fn add_chunk(
        &mut self,
        volume: &Volume,
        start: u64,
        flags: u64,
        layout: Layout,
        picked: &[(usize, u64)],
        stripe: u64,
    ) -> Result<()> {
        let devices = self.grown.devices.as_mut().ok_or(Error::Corrupt)?;
        let mut stripes = mem::vec_with_capacity(picked.len() * layout.per_disk)?;
        for &(device, at) in picked {
            let device = devices.list.get_mut(device).ok_or(Error::Corrupt)?;
            for i in 0..layout.per_disk as u64 {
                mem::push(&mut stripes, Stripe { devid: device.devid, offset: at + i * stripe })?;
            }
            space::add(&mut device.used, at, at + layout.per_disk as u64 * stripe)?;
        }
        let sub_stripes = if flags & kind::RAID10 != 0 { 2 } else { 1 };
        let length = stripe * layout.data_stripes(picked.len());
        let chunk =
            Chunk { start, length, stripe_len: STRIPE_LEN, kind: flags, sub_stripes, stripes };
        mem::push(&mut self.grown.made, chunk.copy()?)?;
        volume.add_chunk(chunk)?;
        self.space.add_group(volume, start, length, flags)
    }

    /// Makes sure, before a change, that metadata has room for the most
    /// blocks it and the commit after it may copy: each path a copy and a
    /// split, down from the highest level. It makes metadata chunks if it
    /// must, and commits if what the last commit freed would make room.
    /// What needs the least, freeing space, can always be done on a full
    /// filesystem, as on Linux.
    ///
    /// Data that is to wait gets its chunks here too, so that what a write
    /// was told it has is there, however the disks' free ranges fall (ADR
    /// 1343).
    ///
    /// Fails with [`Error::NoSpace`] when there is no room, before the
    /// change starts, so it fails whole.
    pub(crate) fn make_room(&mut self, volume: &Volume, wants: Wants) -> Result<()> {
        self.make_metadata_room(volume, self.room_needed(volume, wants))?;
        if matches!(wants, Wants::Wait(_)) { self.keep_promises(volume) } else { Ok(()) }
    }

    /// Makes sure metadata has `need` bytes free.
    fn make_metadata_room(&mut self, volume: &Volume, need: u64) -> Result<()> {
        for _ in 0..MAX_NEW {
            if self.space.free_bytes(kind::METADATA) >= need {
                return Ok(());
            }
            self.keep_promises(volume)?;
            match self.new_chunk(volume, kind::METADATA, 0) {
                Ok(()) => {}
                Err(Error::NoSpace) => break,
                Err(e) => return Err(e),
            }
        }
        if self.space.free_bytes(kind::METADATA) < need
            && self.space.pinned_bytes(kind::METADATA) > 0
        {
            self.commit(volume)?;
        }
        if self.space.free_bytes(kind::METADATA) >= need { Ok(()) } else { Err(Error::NoSpace) }
    }

    /// Makes the data chunks that the data which waits will need, before a
    /// metadata chunk takes the device's last unallocated bytes; but none
    /// that metadata has no room to record.
    fn keep_promises(&mut self, volume: &Volume) -> Result<()> {
        while self.data_room(volume) < self.waiting
            && self.space.free_bytes(kind::METADATA) >= self.room_needed(volume, Wants::Free)
        {
            match self.new_chunk(volume, kind::DATA, 0) {
                Ok(()) => {}
                Err(Error::NoSpace) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Makes sure, before a change to the chunk tree, that the system
    /// chunks have room for a path of it copied and split, making one if
    /// they must, as [`Writer::make_room`] does for metadata; a balance
    /// moving the system chunk needs it (ADR 0159).
    pub(crate) fn make_system_room(&mut self, volume: &Volume) -> Result<()> {
        let need = u64::from(volume.superblock().nodesize) * 2 * u64::from(MAX_LEVEL);
        if self.space.free_bytes(kind::SYSTEM) < need {
            match self.new_chunk(volume, kind::SYSTEM, 0) {
                Ok(()) | Err(Error::NoSpace) => {}
                Err(e) => return Err(e),
            }
        }
        if self.space.free_bytes(kind::SYSTEM) >= need { Ok(()) } else { Err(Error::NoSpace) }
    }

    /// The metadata a change needs free before it starts: room for each
    /// path of blocks it and the commit after it may copy, a copy and a
    /// split down from the highest level, and for the extent tree's item
    /// of each block made or freed. A change that adds something leaves
    /// room for what waits to be written back.
    fn room_needed(&self, volume: &Volume, wants: Wants) -> u64 {
        let nodesize = u64::from(volume.superblock().nodesize);
        let path = nodesize * 2 * u64::from(MAX_LEVEL);
        let commit = path * COMMIT_PATHS + nodesize * (self.changes.len() as u64 / 64 + 1);
        commit
            + match wants {
                Wants::Free => 0,
                Wants::WriteBack => path * CHANGE_PATHS,
                Wants::Change => 2 * path * CHANGE_PATHS + self.kept_for(self.waiting),
                Wants::Wait(bytes) => 2 * path * CHANGE_PATHS + self.kept_for(bytes),
            }
    }

    /// What the write-back of `bytes` of data needs of metadata's block
    /// groups: room for its items and, where data shares them, for itself.
    fn kept_for(&self, bytes: u64) -> u64 {
        if self.shares_groups() { bytes + bytes / MIXED_SHARE } else { bytes / DATA_SHARE }
    }

    /// Whether data and metadata share block groups (`mkfs.btrfs --mixed`).
    fn shares_groups(&self) -> bool {
        self.space.flags_for(kind::DATA).is_some_and(|flags| flags & kind::METADATA != 0)
    }

    /// The bytes of data that may wait to be written back: as many as the
    /// metadata block groups there are have room for, with what they need
    /// there ([`Writer::kept_for`]).
    pub(crate) fn may_wait(&self, volume: &Volume) -> u64 {
        let room = self.space.free_bytes(kind::METADATA) + self.space.pinned_bytes(kind::METADATA);
        let room = room.saturating_sub(self.room_needed(volume, Wants::Wait(0)));
        if self.shares_groups() {
            return room / (MIXED_SHARE + 1) * MIXED_SHARE;
        }
        room.saturating_mul(DATA_SHARE)
    }

    /// The flags a new chunk for `want` takes: those a balance converts to,
    /// or those of the block groups there are; data without any is single.
    fn new_flags(&self, want: u64) -> Option<u64> {
        let target = self.grown.targets[Grown::target_at(want)];
        let flags = target.or_else(|| self.space.flags_for(want));
        flags.or((want == kind::DATA).then_some(kind::DATA))
    }

    /// The bytes the data that waits may take of the block groups there
    /// are: free now, or free once the commit is durable.
    pub(crate) fn data_room(&self, volume: &Volume) -> u64 {
        self.data_room_with(volume, 0)
    }

    /// The bytes data may take of its block groups with `more` bytes free
    /// in them. Where data and metadata share block groups (`--mixed`),
    /// that leaves metadata what writing it back needs: room for two
    /// changes, and a 32nd of the data for its items.
    fn data_room_with(&self, volume: &Volume, more: u64) -> u64 {
        let room = self.space.free_bytes(kind::DATA) + self.space.pinned_bytes(kind::DATA) + more;
        if self.shares_groups() {
            let kept = 2 * self.room_needed(volume, Wants::WriteBack) + room / MIXED_SHARE;
            return room.saturating_sub(kept);
        }
        room
    }

    /// The bytes data could still take, new chunks on the disks'
    /// unallocated bytes with it, as `df` reports them. It is reckoned from
    /// how much each disk has left, as Linux does it, and chunks may come
    /// to a little less; so a write counts on [`Writer::data_room`].
    pub(crate) fn free_for_data(&mut self, volume: &Volume) -> Result<u64> {
        let flags = self.new_flags(kind::DATA).unwrap_or(kind::DATA);
        let Some(layout) = Layout::of(flags & kind::PROFILE) else {
            return Ok(self.data_room(volume));
        };
        if self.grown.devices.is_none() {
            self.grown.devices = Some(read_devices(volume)?);
        }
        let devices = self.grown.devices.as_ref().ok_or(Error::Corrupt)?;
        let (mut there, mut missing) = ([0; MAX_DISKS], [0; MAX_DISKS]);
        for (i, device) in devices.list.iter().enumerate() {
            let free = if device.is_there(volume) {
                &mut there
            } else if devices.may_lack(device, volume) {
                &mut missing
            } else {
                continue;
            };
            *free.get_mut(i).ok_or(Error::Corrupt)? = device.unallocated(layout.per_disk);
        }
        Ok(self.data_room_with(volume, layout.room(&mut there, &mut missing)))
    }

    /// Whether the chunk of block group `start` waits to be recorded.
    pub(crate) fn unrecorded(&self, start: u64) -> bool {
        self.grown.made.iter().any(|c| c.start == start)
    }

    /// Records the chunks made since the last time in the trees; returns
    /// whether there were any.
    pub(crate) fn record_chunks(&mut self, volume: &Volume) -> Result<bool> {
        if self.grown.made.is_empty() {
            return Ok(false);
        }
        let made = core::mem::replace(&mut self.grown.made, mem::vec());
        for chunk in &made {
            self.record(volume, chunk)?;
        }
        Ok(true)
    }

    fn record(&mut self, volume: &Volume, chunk: &Chunk) -> Result<()> {
        let sectorsize = volume.superblock().sectorsize;
        let uuid_of =
            |devid| volume.disks().iter().find(|d| d.devid == devid).map_or([0; 16], |d| d.uuid);
        let size = Chunk::item_size(chunk.stripes.len());
        let key = Key::new(tree::FIRST_CHUNK, item::CHUNK_ITEM, chunk.start);
        self.insert_with(volume, tree::CHUNK, &key, size, |d| {
            chunk.write(d, sectorsize, uuid_of);
        })?;
        if chunk.kind & kind::SYSTEM != 0 {
            let mut entry = crate::zeroed(Key::SIZE + size)?;
            put_u64(&mut entry, 0, key.objectid);
            entry[8] = key.kind;
            put_u64(&mut entry, 9, key.offset);
            chunk.write(&mut entry[Key::SIZE..], sectorsize, uuid_of);
            mem::extend(&mut self.grown.sys_chunks, &entry)?;
        }
        let uuid = self.grown.devices.as_ref().ok_or(Error::Corrupt)?.chunk_tree_uuid;
        let bytes = chunk.stripe_bytes();
        for stripe in &chunk.stripes {
            let key = Key::new(stripe.devid, item::DEV_EXTENT, stripe.offset);
            self.insert_with(volume, tree::DEV, &key, DEV_EXTENT_SIZE, |d| {
                put_u64(d, 0, tree::CHUNK);
                put_u64(d, 8, tree::FIRST_CHUNK);
                put_u64(d, 16, chunk.start);
                put_u64(d, 24, bytes);
                d[32..48].copy_from_slice(&uuid);
            })?;
            // The commit copies each disk's item to its superblock.
            let dev = Key::new(DEV_ITEMS, item::DEV_ITEM, stripe.devid);
            self.update(volume, tree::CHUNK, &dev, |d| {
                put_u64(d, DEV_USED_AT, u64_at(d, DEV_USED_AT) + bytes);
            })?;
        }
        let group = Key::new(chunk.start, item::BLOCK_GROUP_ITEM, chunk.length);
        let group_tree = self.space.group_tree();
        self.insert_with(volume, group_tree, &group, GROUP_ITEM_SIZE, |d| {
            put_u64(d, 0, 0);
            put_u64(d, 8, tree::FIRST_CHUNK);
            put_u64(d, 16, chunk.kind);
        })?;
        let info = Key::new(chunk.start, item::FREE_SPACE_INFO, chunk.length);
        self.insert_with(volume, tree::FREE_SPACE, &info, FREE_SPACE_INFO_SIZE, |d| d.fill(0))
    }

    /// Writes what the chunks recorded change to the superblock `sb`: its
    /// system chunk array, and its count of disks and their bytes.
    pub(crate) fn grow_superblock(&self, sb: &mut [u8]) -> Result<()> {
        for &start in &self.grown.sys_dropped {
            drop_sys_chunk(sb, start)?;
        }
        let (count, bytes) = self.grown.disks;
        if count != 0 || bytes != 0 {
            let devices = u64_at(sb, NUM_DEVICES_AT).checked_add_signed(count);
            let total = u64_at(sb, TOTAL_BYTES_AT).checked_add_signed(bytes);
            put_u64(sb, NUM_DEVICES_AT, devices.ok_or(Error::Corrupt)?);
            put_u64(sb, TOTAL_BYTES_AT, total.ok_or(Error::Corrupt)?);
        }
        let entries = &self.grown.sys_chunks;
        if !entries.is_empty() {
            let size = crate::format::u32_at(sb, SYS_ARRAY_SIZE_AT) as usize;
            if size + entries.len() > SYS_ARRAY_MAX {
                return Err(Error::Corrupt);
            }
            let at = SYS_ARRAY_AT + size;
            sb[at..at + entries.len()].copy_from_slice(entries);
            let size = (size + entries.len()) as u32;
            sb[SYS_ARRAY_SIZE_AT..SYS_ARRAY_SIZE_AT + 4].copy_from_slice(&size.to_le_bytes());
        }
        Ok(())
    }

    /// Forgets what [`Writer::grow_superblock`] wrote, its commit being
    /// durable.
    pub(crate) fn grown_committed(&mut self) {
        self.grown.sys_chunks.clear();
        self.grown.sys_dropped.clear();
        self.grown.disks = (0, 0);
    }
}

impl Writer {
    /// The ranges of each disk that may take chunks and that no chunk
    /// takes, past the [`RESERVED`] start: its device ID, and where each
    /// starts and ends, for a trim (ADR 0158). The chunks made since the
    /// mount count, so that a trim never reaches one.
    pub(crate) fn unallocated(&mut self, volume: &Volume) -> Result<KVec<(u64, u64, u64)>> {
        if self.grown.devices.is_none() {
            self.grown.devices = Some(read_devices(volume)?);
        }
        let devices = self.grown.devices.as_ref().ok_or(Error::Corrupt)?;
        let mut out = mem::vec();
        for device in devices.list.iter().filter(|d| d.is_there(volume)) {
            for (start, end) in device.holes() {
                mem::push(&mut out, (device.devid, start, end))?;
            }
        }
        Ok(out)
    }
}

impl Writer {
    /// Removes the chunk of block group `start`, which a balance emptied
    /// and a commit settled (ADR 0159): its chunk item and, for a chunk of
    /// the chunk tree, its entry in the system chunk array; its device
    /// extents, and the bytes each disk's item counts used; its block
    /// group item and its free-space items. Its range of each disk may
    /// take a chunk at once: it holds nothing the last commit needs.
    #[inline(never)]
    pub(crate) fn remove_chunk(&mut self, volume: &Volume, start: u64) -> Result<()> {
        let chunk = volume
            .with_chunks(|map| map.find(start).filter(|c| c.start == start).map(Chunk::copy))
            .ok_or(Error::Corrupt)??;
        let bytes = chunk.stripe_bytes();
        self.delete(volume, tree::CHUNK, &Key::new(tree::FIRST_CHUNK, item::CHUNK_ITEM, start))?;
        if chunk.kind & kind::SYSTEM != 0 {
            mem::push(&mut self.grown.sys_dropped, start)?;
        }
        for stripe in &chunk.stripes {
            self.delete(
                volume,
                tree::DEV,
                &Key::new(stripe.devid, item::DEV_EXTENT, stripe.offset),
            )?;
            let dev = Key::new(DEV_ITEMS, item::DEV_ITEM, stripe.devid);
            self.update(volume, tree::CHUNK, &dev, |d| {
                put_u64(d, DEV_USED_AT, u64_at(d, DEV_USED_AT).saturating_sub(bytes));
            })?;
            let device = self.grown.devices.as_mut().and_then(|devices| {
                devices.list.iter_mut().find(|device| device.devid == stripe.devid)
            });
            if let Some(device) = device {
                space::remove(&mut device.used, stripe.offset, stripe.offset + bytes)?;
            }
        }
        let group_tree = self.space.group_tree();
        self.delete(volume, group_tree, &Key::new(start, item::BLOCK_GROUP_ITEM, chunk.length))?;
        let end = start + chunk.length;
        let mut free = mem::vec();
        {
            let root = Writer::tree_root(volume, tree::FREE_SPACE)?;
            let mut cursor = Cursor::seek(volume, &root, &Key::new(start, 0, 0))?;
            while let Some(key) = cursor.key() {
                if key.objectid >= end {
                    break;
                }
                if (item::FREE_SPACE_INFO..=item::FREE_SPACE_BITMAP).contains(&key.kind) {
                    mem::push(&mut free, key)?;
                }
                cursor.advance()?;
            }
        }
        for key in free {
            self.delete(volume, tree::FREE_SPACE, &key)?;
        }
        self.space.remove_group(start)?;
        volume.remove_chunk(start)
    }

    /// Lets no new chunk go on disk `devid`, nor on a missing one, or lets
    /// them again, as a removal of the disk moves its chunks off it (ADR
    /// 0159).
    pub(crate) fn keep_chunks_off(&mut self, volume: &Volume, devid: u64, off: bool) -> Result<()> {
        if self.grown.devices.is_none() {
            self.grown.devices = Some(read_devices(volume)?);
        }
        let devices = self.grown.devices.as_mut().ok_or(Error::Corrupt)?;
        let device = devices.list.iter_mut().find(|d| d.devid == devid).ok_or(Error::NotFound)?;
        device.leaving = off;
        Ok(())
    }

    /// Notes disk `devid`, of `total` bytes, added with no chunk on it yet.
    pub(crate) fn device_added(&mut self, devid: u64, total: u64) -> Result<()> {
        if let Some(devices) = self.grown.devices.as_mut() {
            mem::push(
                &mut devices.list,
                Device { devid, leaving: false, total, used: mem::vec() },
            )?;
        }
        self.grown.disks.0 += 1;
        self.grown.disks.1 += total as i64;
        Ok(())
    }

    /// Notes disk `devid` grown by `bytes`: new chunks may go in them,
    /// and the commit counts them in the superblock's total.
    pub(crate) fn device_grown(&mut self, devid: u64, bytes: u64) {
        if let Some(devices) = self.grown.devices.as_mut()
            && let Some(device) = devices.list.iter_mut().find(|d| d.devid == devid)
        {
            device.total += bytes;
        }
        self.grown.disks.1 += bytes as i64;
    }

    /// Lets no new chunk go past `size` bytes of disk `devid`, which is to
    /// shrink to them once the chunks there have moved, or lets them again
    /// with the size it has.
    pub(crate) fn limit_disk(&mut self, volume: &Volume, devid: u64, size: u64) -> Result<()> {
        if self.grown.devices.is_none() {
            self.grown.devices = Some(read_devices(volume)?);
        }
        let devices = self.grown.devices.as_mut().ok_or(Error::Corrupt)?;
        let device = devices.list.iter_mut().find(|d| d.devid == devid).ok_or(Error::NotFound)?;
        device.total = size;
        Ok(())
    }

    /// Notes a disk shrunk by `bytes`, which [`Writer::limit_disk`] kept
    /// chunks off: the commit takes them from the superblock's total.
    pub(crate) fn device_shrunk(&mut self, bytes: u64) {
        self.grown.disks.1 -= bytes as i64;
    }

    /// Notes disk `devid`, of `total` bytes, removed, with no chunk left
    /// on it.
    pub(crate) fn device_removed(&mut self, devid: u64, total: u64) {
        if let Some(devices) = self.grown.devices.as_mut() {
            devices.list.retain(|d| d.devid != devid);
        }
        self.grown.disks.0 -= 1;
        self.grown.disks.1 -= total as i64;
    }
}

/// Takes the entry of the chunk at `start` out of the superblock `sb`'s
/// system chunk array.
fn drop_sys_chunk(sb: &mut [u8], start: u64) -> Result<()> {
    let size = crate::format::u32_at(sb, SYS_ARRAY_SIZE_AT) as usize;
    if size > SYS_ARRAY_MAX {
        return Err(Error::Corrupt);
    }
    let mut at = 0;
    while at < size {
        let key = Key::read(&sb[SYS_ARRAY_AT..], at);
        let stripes_at = SYS_ARRAY_AT + at + Key::SIZE + 44;
        let stripes = crate::format::u16_at(sb, stripes_at) as usize;
        let entry = Key::SIZE + Chunk::item_size(stripes);
        if at + entry > size {
            return Err(Error::Corrupt);
        }
        if key.kind == item::CHUNK_ITEM && key.offset == start {
            let from = SYS_ARRAY_AT + at;
            sb.copy_within(from + entry..SYS_ARRAY_AT + size, from);
            sb[SYS_ARRAY_AT + size - entry..SYS_ARRAY_AT + size].fill(0);
            let size = (size - entry) as u32;
            sb[SYS_ARRAY_SIZE_AT..SYS_ARRAY_SIZE_AT + 4].copy_from_slice(&size.to_le_bytes());
            return Ok(());
        }
        at += entry;
    }
    Ok(())
}

/// Reads each disk's size, from its device item, and the ranges its
/// device extents take.
#[inline(never)]
fn read_devices(volume: &Volume) -> Result<Devices> {
    let mut list = mem::vec_with_capacity(volume.disks().len())?;
    let mut chunk_tree_uuid = None;
    let chunk_root = volume.chunk_root();
    let dev_root = Writer::tree_root(volume, tree::DEV)?;
    for disk in volume.disks().iter().filter(|d| !d.gone()) {
        let key = Key::new(DEV_ITEMS, item::DEV_ITEM, disk.devid);
        let cursor = Cursor::seek(volume, &chunk_root, &key)?;
        let total = match cursor.get() {
            Some((found, data)) if found == key && data.len() >= DEV_TOTAL_AT + 8 => {
                u64_at(data, DEV_TOTAL_AT)
            }
            _ => return Err(Error::Corrupt),
        };
        let first = Key::first(disk.devid, item::DEV_EXTENT);
        let mut cursor = Cursor::seek(volume, &dev_root, &first)?;
        let mut used = mem::vec();
        while let Some((key, data)) = cursor.get() {
            if !key.is(disk.devid, item::DEV_EXTENT) {
                break;
            }
            if data.len() < DEV_EXTENT_SIZE {
                return Err(Error::Corrupt);
            }
            let len = u64_at(data, 24);
            let end = key.offset.checked_add(len).ok_or(Error::Corrupt)?;
            space::add(&mut used, key.offset, end)?;
            chunk_tree_uuid.get_or_insert_with(|| crate::format::uuid_at(data, 32));
            cursor.advance()?;
        }
        mem::push(&mut list, Device { devid: disk.devid, leaving: false, total, used })?;
    }
    let chunk_tree_uuid = chunk_tree_uuid.ok_or(Error::Corrupt)?;
    Ok(Devices { list, chunk_tree_uuid })
}

/// What [`pick_disks`] picks: each disk's place among the devices and
/// where its stripes start; the length of each stripe; and how many disks.
type Picked = ([(usize, u64); MAX_DISKS], u64, usize);

/// Room for a stripe on a disk: its place among the devices, where the
/// stripe starts, its length, and the bytes of the disk no chunk takes.
type Spot = (usize, u64, u64, u64);

/// The disks a chunk of `layout` goes on, with room for at least `size`
/// bytes and, where they have it, `length`.
///
/// Those that are there come first. When too few of them have room for the
/// copies `layout` keeps, missing disks take the rest, as long as one that
/// is there holds a copy (ADR 1344).
///
/// In a frame of its own: with [`Writer::new_chunk`]'s it would be past the
/// kernel's budget.
#[inline(never)]
fn pick_disks(
    volume: &Volume,
    devices: &Devices,
    layout: Layout,
    length: u64,
    size: u64,
) -> Result<Picked> {
    let pairs = |n: usize| if layout.paired() { n - n % 2 } else { n };
    // How long a stripe is to be on so many disks, and the least it may be.
    let lengths = |disks: usize| {
        let data = layout.data_stripes(disks);
        let least = size.div_ceil(data).next_multiple_of(STRIPE_LEN).max(MIN_STRIPE);
        (length.div_ceil(data).next_multiple_of(STRIPE_LEN).max(least), least)
    };
    let mut spots = [(0, 0, 0, 0); MAX_DISKS];
    let there = devices.list.iter().filter(|d| d.is_there(volume)).count();
    let mut disks = pairs(there.min(layout.max));
    while disks >= layout.min {
        let n = find_spots(devices, |d| d.is_there(volume), layout, lengths(disks), &mut spots);
        if n >= disks {
            return Ok(picked(&spots[..disks]));
        }
        // Fewer disks have room: a profile that may, tries with those.
        if layout.min == layout.max {
            break;
        }
        disks = pairs(n);
    }
    if !layout.mirrored() {
        return Err(Error::NoSpace);
    }
    let want = lengths(layout.min);
    let there = find_spots(devices, |d| d.is_there(volume), layout, want, &mut spots);
    if there == 0 {
        return Err(Error::NoSpace);
    }
    let rest = &mut spots[there..];
    let missing = find_spots(devices, |d| devices.may_lack(d, volume), layout, want, rest);
    if there + missing < layout.min {
        return Err(Error::NoSpace);
    }
    Ok(picked(&spots[..layout.min]))
}

/// What `spots` give a chunk, all its stripes as long as the shortest.
fn picked(spots: &[Spot]) -> Picked {
    let mut places = [(0, 0); MAX_DISKS];
    for (place, &(device, at, _, _)) in places.iter_mut().zip(spots) {
        *place = (device, at);
    }
    (places, spots.iter().map(|spot| spot.2).min().unwrap_or(0), spots.len())
}

/// Finds room for a chunk of `layout` on each disk `may` lets, its stripes
/// of the first of `lengths`, or as long as the disk allows but no shorter
/// than the second; puts it in `spots` and returns how many disks have
/// some. The disks come as Linux's `gather_device_info` sorts them: the
/// one with the longest stripe first, then the one with the most bytes no
/// chunk takes, so that disks alike fill alike and none is left with room
/// that the others lack the copies for.
fn find_spots(
    devices: &Devices,
    may: impl Fn(&Device) -> bool,
    layout: Layout,
    (want, least): (u64, u64),
    spots: &mut [Spot],
) -> usize {
    let mut n = 0;
    for (i, device) in devices.list.iter().enumerate().filter(|(_, d)| may(d)) {
        let Ok((at, len)) = find_room(device, want, least, layout.per_disk as u64) else {
            continue;
        };
        let Some(spot) = spots.get_mut(n) else { break };
        *spot = (i, at, len, device.unallocated(layout.per_disk));
        n += 1;
    }
    // The disks' own order where they are alike.
    let found = &mut spots[..n];
    for i in 1..n {
        let mut j = i;
        while j > 0 && (found[j - 1].2, found[j - 1].3) < (found[j].2, found[j].3) {
            found.swap(j - 1, j);
            j -= 1;
        }
    }
    n
}

/// Where on `device` `copies` stripes of `want` bytes fit one after
/// another: the first free range large enough, or else the largest, with
/// stripes as long as it allows, but no shorter than `least`. Returns the
/// first stripe's offset and the stripes' length.
fn find_room(device: &Device, want: u64, least: u64, copies: u64) -> Result<(u64, u64)> {
    let mut best = (0, 0);
    for (start, end) in device.holes() {
        let stripe = (end - start) / copies / STRIPE_LEN * STRIPE_LEN;
        if stripe >= want {
            return Ok((start, want));
        }
        if stripe > best.1 {
            best = (start, stripe);
        }
    }
    if best.1 < least { Err(Error::NoSpace) } else { Ok(best) }
}
