// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A mounted Btrfs filesystem: its volume, its checksum tree and its
//! nodes.
//!
//! It mounts the default subvolume, as Linux does when no `subvol=` is
//! given: the one the root tree's `default` entry names, the top one
//! (5) unless `btrfs subvolume set-default` changed it. The subvolumes
//! inside it are directories of the mount, as on Linux.
//!
//! A writable mount (ADR 0130) keeps the running transaction, and changes
//! files through it ([`crate::files`]); a commit makes them durable at the
//! next sync, every [`COMMIT_NS`], or sooner when the pages waiting to be
//! written pass [`DIRTY_PAGES_MAX`]. A node whose data or inode waits for
//! the sync is kept until then, unless its file loses its last name with
//! no one holding it open: then its items go at once and its pages are
//! never written, as Linux evicts the inode. A file removed while open
//! keeps its items until its last node goes, with an orphan item that
//! cleans it up at the next writable mount if the power goes first.
//!
//! # Locks
//!
//! A sync holds the sync lock throughout, before any other: write-back's
//! sync and one asked for, by a snapshot or sync(2), take turns, so that
//! a sync returns only once every page dirtied before it began is on the
//! disk, not while write-back is still writing pages it took first.
//! Nothing else takes it. A file's page cache is taken first, then, by a write that compresses,
//! the packers (ADR 0134). On a writable mount the transaction's lock
//! comes next, held by every change and also by every
//! read of the trees, since a change edits the transaction's blocks in
//! place; it is never held while a program's memory is copied, which may
//! fault and read a file. Then come a node's inode, the node table, the
//! nodes kept for the sync and the list of nodes to remove, then the
//! workspaces of compressed reads, the volume's block cache and the
//! disk's. `nodes` is held only to find or add a node, never while
//! reading the disk: a node is read first, and when another was added
//! for the same inode meanwhile, that one is used and the new one
//! dropped, which only frees memory. Shrinking only tries the
//! workspaces', the packers' and the page caches' locks, as a reader or a
//! writer that holds one may be making memory.

use core::fmt;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_block::{DeviceRef, PAGE_SIZE};
use radix_sync::{Mutex, MutexGuard};
use radix_vfs::mem::{self, KArc, KBox, KVec};
use radix_vfs::nodes::Nodes;
use radix_vfs::unwritten::Held;
use radix_vfs::{
    Error, FileSystem, FsInfo, FsKind, Holding, Kind, Node, NodeRef, Result, SocketBinding, Wanted,
};

use crate::chunk::{Profiles, kind};
use crate::cow::{Broken, Writer};
use crate::dir::Entries;
use crate::files::Files;
use crate::format::{Key, item, name_hash, tree};
use crate::grow::Wants;
use crate::node::BtrfsNode;
use crate::pack::{PACKERS, Packer};
use crate::superblock::incompat;
use crate::tree::{Cursor, Root};
use crate::unpack::Workspace;
use crate::volume::Volume;

/// How long a change waits in memory, at most, before a commit makes it
/// durable: Linux's default `commit=30`.
pub const COMMIT_NS: u64 = 30_000_000_000;

/// How many pages of files, or as many bytes of what is kept beside them,
/// may wait to be written before the writeback thread commits early: 64 MiB.
pub const DIRTY_PAGES_MAX: usize = 16_384;

/// The most bytes of waiting data that a metadata chunk is made ahead for:
/// with more, writing them back is no slower than the disk.
const AHEAD_MAX: u64 = 64 << 20;

/// The running transaction of a writable mount, and what changing files
/// keeps beside it.
pub(crate) struct Txn {
    pub(crate) writer: Writer,
    /// The next inode number of each subvolume written so far.
    next_ino: KVec<(u64, u64)>,
}

/// The running transaction, held. Whoever reads or writes a file back may
/// wait for it with the file's cache held, so its holder does not wait for
/// memory that only that cache could give ([`Holding`]).
pub(crate) struct HeldTxn<'a> {
    txn: MutexGuard<'a, Txn>,
    _holding: Holding,
}

impl HeldTxn<'_> {
    fn lock(txn: &Mutex<Txn>) -> HeldTxn<'_> {
        HeldTxn { txn: txn.lock(), _holding: Holding::note() }
    }
}

impl Deref for HeldTxn<'_> {
    type Target = Txn;

    fn deref(&self) -> &Txn {
        &self.txn
    }
}

impl DerefMut for HeldTxn<'_> {
    fn deref_mut(&mut self) -> &mut Txn {
        &mut self.txn
    }
}

impl Txn {
    /// Subvolume `subvol`, to change.
    pub(crate) fn files<'a>(&'a mut self, volume: &'a Volume, subvol: u64) -> Files<'a> {
        Files { w: &mut self.writer, volume, subvol, changed: [None; 2] }
    }

    /// A number for a new inode of subvolume `subvol`.
    pub(crate) fn take_ino(&mut self, volume: &Volume, subvol: u64) -> Result<u64> {
        let at = match self.next_ino.iter().position(|e| e.0 == subvol) {
            Some(at) => at,
            None => {
                let next = self.files(volume, subvol).next_ino()?;
                mem::push(&mut self.next_ino, (subvol, next))?;
                self.next_ino.len() - 1
            }
        };
        let ino = self.next_ino[at].1;
        if ino >= crate::files::object::LAST_FREE {
            return Err(Error::NoSpace);
        }
        self.next_ino[at].1 += 1;
        Ok(ino)
    }

    /// Forgets subvolume `subvol`, removed.
    pub(crate) fn forget(&mut self, subvol: u64) {
        self.next_ino.retain(|e| e.0 != subvol);
        self.writer.forget_tree(subvol);
    }
}

/// The most nodes kept after their last use (ADR 0772).
pub(crate) const KEPT: usize = 256;

/// The nodes looked up last, kept when nothing else holds them.
struct Kept {
    nodes: KVec<KArc<BtrfsNode>>,
    /// Where the next one goes once there are [`KEPT`], round the ring in
    /// turn: the oldest, or near it once some were let go of early.
    next: usize,
    /// Whether the filesystem went: nothing is kept from then on.
    closed: bool,
}

/// The nodes whose data or inode waits for the next sync.
struct Waiting {
    nodes: KVec<KArc<BtrfsNode>>,
    /// The bytes of the nodes themselves, which stay in memory for the sync
    /// alone when nobody has them open. The pages of their files are
    /// counted by their caches.
    held: Held,
}

/// The bytes a node takes in memory, with the counts of its references.
const NODE_BYTES: usize = size_of::<BtrfsNode>() + 2 * size_of::<usize>();

/// What a filesystem's nodes share.
pub(crate) struct Inner {
    pub(crate) volume: KBox<Volume>,
    /// The checksum tree's root, if it has one, on a read-only mount.
    csums: Option<Root>,
    /// The nodes in use, by subvolume and inode number, sorted.
    nodes: Nodes<(u64, u64), BtrfsNode>,
    /// The nodes looked up last, kept when nothing else holds them, as
    /// Linux keeps unused inodes until memory runs short, so that the
    /// names directories keep (ADR 0659) lead to them again (ADR 0772).
    kept: Mutex<Kept>,
    /// The subvolumes received while mounted, read-only since (ADR 0462),
    /// and whether there are any, which each change asks first.
    received: Mutex<KVec<u64>>,
    any_received: AtomicBool,
    /// What reading compressed extents uses, once one is read: a
    /// workspace for the reader, and one for the half of a run another
    /// CPU uncompresses (ADR 0133).
    workspaces: Mutex<[Option<KBox<Workspace>>; 2]>,
    /// Whether data written is compressed with zstd, as Linux's
    /// `compress=zstd:1` mount option has it (ADR 0134).
    compress: AtomicBool,
    /// What compressing extents uses, once one is written: a packer for
    /// the writer, one for the extent another CPU compresses, and two more
    /// for the next two extents of a long write, compressed while the
    /// first two are written ([`PACKERS`] in all, ADR 0291).
    packers: Mutex<KVec<KBox<Packer>>>,
    /// The running transaction, on a writable mount.
    tx: Option<Mutex<Txn>>,
    /// Held by each sync from start to end, so that syncs take turns
    /// (see Locks above).
    syncing: Mutex<()>,
    /// The nodes whose data or inode waits for the next sync.
    dirty: Mutex<Waiting>,
    /// Inodes removed while open and since closed, by subvolume and
    /// number: their items go at the next sync.
    reap: Mutex<KVec<(u64, u64)>>,
    /// What the sockets named on it hold, by subvolume and inode number:
    /// the kernel's, kept while it is mounted, as on Linux (ADR 0135).
    sockets: Mutex<KVec<((u64, u64), SocketBinding)>>,
    /// When the oldest change the disk lacks was made, or 0 if none.
    since: AtomicU64,
    /// The bytes of the dirty pages of files, which write-back takes
    /// data space for.
    data_reserved: AtomicU64,
    /// The bytes the block groups there are have room for of the data that
    /// waits, as last counted under the transaction.
    data_room: AtomicU64,
    /// The bytes of dirty pages that metadata has room for the items of, as
    /// last counted under the transaction.
    may_wait: AtomicU64,
    /// Whether somebody was told of the change that failed half made.
    broken_told: AtomicBool,
}

/// A mounted Btrfs filesystem.
pub struct BtrfsFs {
    inner: KArc<Inner>,
    root: KArc<BtrfsNode>,
}

impl Drop for BtrfsFs {
    fn drop(&mut self) {
        self.inner.close();
    }
}

impl BtrfsFs {
    /// Mounts the Btrfs filesystem on `device`, read-only, at its default
    /// subvolume.
    ///
    /// Fails as [`Volume::open`] does, and with [`Error::NotSupported`]
    /// for a sector size other than the page size (4 KiB, what
    /// `mkfs.btrfs` makes on x86-64), or a disk whose blocks are larger
    /// than the sectors.
    pub fn mount(device: DeviceRef) -> Result<KArc<BtrfsFs>> {
        BtrfsFs::mount_with(device, false)
    }

    /// Mounts the Btrfs filesystem on `device` to read and write, at its
    /// default subvolume, and cleans up the files a crash left removed
    /// but not yet freed.
    ///
    /// Fails as [`BtrfsFs::mount`] and [`Writer::new`] do, and with
    /// [`Error::NotSupported`] for a filesystem without `no-holes`, which
    /// every `mkfs.btrfs` since 5.15 makes: one that names its holes
    /// is not written yet.
    pub fn mount_writable(device: DeviceRef) -> Result<KArc<BtrfsFs>> {
        BtrfsFs::mount_with(device, true)
    }

    /// Mounts the Btrfs filesystem on `devices[0]` and those of the others
    /// that hold the rest of it ([`Volume::open_disks`]), to read and
    /// write if `writable`, as [`BtrfsFs::mount_writable`] does.
    ///
    /// Fails as [`BtrfsFs::mount`] does, and with [`Error::NoDevice`] when
    /// a disk of it is missing and the others lack a copy of a chunk, or
    /// `degraded` is not set: Linux's `degraded` mount option, which
    /// allows a mount with a disk missing. The kernel always sets it, and
    /// warns (ADR 0153).
    pub fn mount_disks(
        devices: &[DeviceRef],
        writable: bool,
        degraded: bool,
    ) -> Result<KArc<BtrfsFs>> {
        let logical_block =
            devices.iter().map(|d| d.info().logical_block).max().ok_or(Error::NotFound)?;
        let inner = Inner::open(devices, writable, degraded)?;
        BtrfsFs::with_root(inner, logical_block, writable)
    }

    /// The ID of the Btrfs filesystem on `device`, which each of its disks
    /// has in its superblock (its `fsid`).
    ///
    /// Fails with [`Error::UnknownFilesystem`] when `device` holds no
    /// Btrfs, and as reading it fails.
    pub fn id_of(device: &DeviceRef) -> Result<[u8; 16]> {
        Ok(crate::volume::read_superblock(device)?.0.fsid)
    }

    /// How many disks the filesystem has, and how many of them are not
    /// there: missing at the mount, or failed since (ADR 0153). Disks
    /// added and removed since the mount count as they are now.
    pub fn disks(&self) -> (usize, usize) {
        let volume = &self.inner.volume;
        (volume.disks().iter().filter(|d| !d.gone()).count(), volume.missing())
    }

    /// The change that failed half made, if one did, to whoever asks first:
    /// nothing is written since, and the disks keep the last commit until
    /// the filesystem is mounted again.
    pub fn broken_off(&self) -> Option<Broken> {
        let broken = self.inner.reading()?.writer.broken()?;
        (!self.inner.broken_told.swap(true, Ordering::Relaxed)).then_some(broken)
    }

    /// The device IDs of the disks that are not there, by which a replace
    /// takes them.
    pub fn missing_disks(&self) -> impl Iterator<Item = u64> {
        let disks = self.inner.volume.disks().iter();
        disks.filter(|d| !d.present() && !d.gone()).map(|d| d.devid)
    }

    /// How many of its disks there missed changes, and are read last
    /// until a scrub has caught them up (ADR 0153).
    pub fn behind(&self) -> usize {
        self.inner.volume.disks().iter().filter(|d| d.present() && d.behind()).count()
    }

    /// The profiles of its chunks, for each kind of block group.
    pub fn profiles(&self) -> Profiles {
        self.inner.volume.with_chunks(|map| Profiles::of(map.chunks().iter().map(|c| c.kind)))
    }

    /// Whether `device` is one of its disks, there now.
    pub fn has_disk(&self, device: &DeviceRef) -> bool {
        let disks = self.inner.volume.disks().iter();
        disks.filter_map(|d| d.device()).any(|d| DeviceRef::ptr_eq(d, device))
    }

    /// Whether it was mounted to write.
    pub fn writable(&self) -> bool {
        self.inner.tx.is_some()
    }

    /// Holds the transaction, as a change in progress does.
    #[cfg(test)]
    pub(crate) fn hold_transaction(&self) -> Option<HeldTxn<'_>> {
        self.inner.reading()
    }

    /// What its nodes share.
    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Inner {
        &self.inner
    }

    /// How many nodes are kept after their last use (ADR 0772).
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.inner.kept()
    }

    /// Lets go of every node kept after its last use.
    #[cfg(test)]
    pub(crate) fn let_go_of_kept(&self) {
        self.inner.unkeep_where(|_| true);
    }

    /// Has the data written from now on compressed with zstd, or not:
    /// Linux's `compress=zstd:1` mount option (ADR 0134). Files without
    /// checksums, or marked not to be compressed, are written as they
    /// are; a file marked to be compressed is, either way.
    pub fn set_compress(&self, on: bool) {
        self.inner.compress.store(on, Ordering::Relaxed);
    }

    fn mount_with(device: DeviceRef, writable: bool) -> Result<KArc<BtrfsFs>> {
        BtrfsFs::mount_disks(&[device], writable, false)
    }

    /// The filesystem of `inner`, at its default subvolume. A frame of its
    /// own, apart from [`Inner::open`]'s deep reads: a mount runs in a
    /// system call, on a 16 KiB stack.
    #[inline(never)]
    fn with_root(inner: KArc<Inner>, logical_block: u32, writable: bool) -> Result<KArc<BtrfsFs>> {
        let volume = &inner.volume;
        let sectorsize = volume.superblock().sectorsize;
        if sectorsize as usize != PAGE_SIZE || logical_block > sectorsize {
            return Err(Error::NotSupported);
        }
        let subvol = default_subvolume(volume)?;
        let (top, dir, read_only) = volume.subvolume(subvol)?.ok_or(Error::Corrupt)?;
        let root = Inner::node_for(&inner, subvol, top, dir, read_only)?;
        if root.kind() != Kind::Directory {
            return Err(Error::Corrupt);
        }
        if writable {
            inner.clean_orphans()?;
        }
        Ok(mem::arc(BtrfsFs { inner, root })?)
    }

    /// The volume.
    pub fn volume(&self) -> &Volume {
        &self.inner.volume
    }

    /// The bytes that the changes no disk has yet take beside the pages of
    /// files: the trees' blocks of the running transaction, and the nodes
    /// kept for the next sync.
    pub(crate) fn held(&self) -> usize {
        let nodes = self.inner.dirty.lock().held.bytes();
        nodes + self.inner.volume.blocks().unwritten()
    }
}

/// The subvolume mounted when none is asked for: the one the root tree's
/// `default` entry names, the top one when there is no such entry.
pub(crate) fn default_subvolume(volume: &Volume) -> Result<u64> {
    const NAME: &[u8] = b"default";
    let key = Key::new(tree::ROOT_TREE_DIR, item::DIR_ITEM, name_hash(NAME));
    let cursor = Cursor::seek(volume, &volume.root_tree(), &key)?;
    let Some((found, data)) = cursor.get() else { return Ok(tree::FS) };
    if found != key {
        return Ok(tree::FS);
    }
    for entry in Entries::of(data) {
        let entry = entry?;
        if entry.name == NAME {
            return Ok(entry.location.objectid);
        }
    }
    Ok(tree::FS)
}

impl Inner {
    /// Opens the volume on `device`, in a frame of its own. The writer
    /// reads every block group, the deepest calls of a mount: they come
    /// before the frame that builds the rest.
    /// A log of fsyncs Linux left is replayed and committed first, on a
    /// read-only mount too, as Linux's mount does (ADR 0151).
    #[inline(never)]
    fn open(devices: &[DeviceRef], writable: bool, degraded: bool) -> Result<KArc<Inner>> {
        let volume = Volume::open_disks(devices)?;
        if volume.missing() > 0 && !(degraded && volume.readable()) {
            return Err(Error::NoDevice);
        }
        Inner::start(volume, writable)
    }

    /// What [`Inner::open`] makes of `volume`, once open: in a frame of
    /// its own, with nothing but the transaction's box on it, so that the
    /// volume's reads beneath it stay shallow. The checksum tree is found
    /// after the replay, which changes it.
    #[inline(never)]
    fn start(volume: KBox<Volume>, writable: bool) -> Result<KArc<Inner>> {
        let log = volume.superblock().log_root != 0;
        let mut txn = if writable || log { Some(Inner::txn(&volume)?) } else { None };
        if txn.is_some() {
            Inner::quotas(&volume)?;
        }
        if log && let Some(txn) = txn.as_mut() {
            Inner::replay(&volume, txn)?;
        }
        let csums = Inner::checksums(&volume)?;
        Inner::of(volume, csums, if writable { txn } else { None })
    }

    /// A transaction of `volume`, in a frame of its own, on the heap.
    #[inline(never)]
    fn txn(volume: &Volume) -> Result<KBox<Txn>> {
        if !volume.superblock().has(incompat::NO_HOLES) {
            return Err(Error::NotSupported);
        }
        Ok(mem::boxed(Txn { writer: Writer::new(volume)?, next_ino: mem::vec() })?)
    }

    /// Loads the quotas of `volume`, which the replay and a writable
    /// mount's changes count, in a frame of its own (ADR 0170).
    #[inline(never)]
    fn quotas(volume: &Volume) -> Result<()> {
        crate::quota::start(volume)
    }

    /// Replays the log of fsyncs `volume` holds in `txn`, and commits it,
    /// in a frame of its own.
    #[inline(never)]
    fn replay(volume: &Volume, txn: &mut Txn) -> Result<()> {
        crate::replay::replay(volume, txn)?;
        txn.writer.commit(volume)?;
        // The mount's changes look their inode numbers up afresh.
        txn.next_ino = mem::vec();
        Ok(())
    }

    /// The root of `volume`'s checksum tree, in a frame of its own.
    #[inline(never)]
    fn checksums(volume: &Volume) -> Result<Option<Root>> {
        volume.tree(tree::CSUM)
    }

    /// What the nodes of `volume` share, on the heap, in a frame of its
    /// own, with its checksum tree `csums`; `txn` writes it on a writable
    /// mount.
    #[inline(never)]
    fn of(
        volume: KBox<Volume>,
        csums: Option<Root>,
        txn: Option<KBox<Txn>>,
    ) -> Result<KArc<Inner>> {
        let tx = txn.map(|txn| Mutex::new(*txn));
        Ok(mem::arc(Inner {
            volume,
            csums,
            nodes: Nodes::new(),
            kept: Mutex::new(Kept { nodes: mem::vec(), next: 0, closed: false }),
            received: Mutex::new(mem::vec()),
            any_received: AtomicBool::new(false),
            workspaces: Mutex::new([None, None]),
            compress: AtomicBool::new(false),
            packers: Mutex::new(mem::vec()),
            tx,
            syncing: Mutex::new(()),
            dirty: Mutex::new(Waiting { nodes: mem::vec(), held: Held::new() }),
            reap: Mutex::new(mem::vec()),
            sockets: Mutex::new(mem::vec()),
            since: AtomicU64::new(0),
            data_reserved: AtomicU64::new(0),
            data_room: AtomicU64::new(0),
            may_wait: AtomicU64::new(0),
            broken_told: AtomicBool::new(false),
        })?)
    }

    /// Whether the mount writes.
    pub(crate) fn writable(&self) -> bool {
        self.tx.is_some()
    }

    /// Holds the transaction, on a writable mount, while the trees are
    /// read: a change edits its blocks in place.
    pub(crate) fn reading(&self) -> Option<HeldTxn<'_>> {
        self.tx.as_ref().map(HeldTxn::lock)
    }

    /// Runs the change `f` in the running transaction, once metadata has
    /// room for it (ADR 0131) beside what the data that waits needs; fails
    /// with [`Error::ReadOnly`] on a read-only mount, and with
    /// [`Error::NoSpace`] before it starts when there is no room.
    pub(crate) fn change<R>(&self, f: impl FnOnce(&mut Txn) -> Result<R>) -> Result<R> {
        self.change_with(Wants::Change, f)
    }

    /// Runs the change `f`, which writes back what was accepted before: it
    /// may use the room that every other change left for it (ADR 1262).
    pub(crate) fn write_back<R>(&self, f: impl FnOnce(&mut Txn) -> Result<R>) -> Result<R> {
        self.change_with(Wants::WriteBack, f)
    }

    /// Runs the change `f`, which frees more than it takes (removing,
    /// cutting): it may use the room kept for commits, so a full
    /// filesystem can be made less full.
    pub(crate) fn freeing<R>(&self, f: impl FnOnce(&mut Txn) -> Result<R>) -> Result<R> {
        self.change_with(Wants::Free, f)
    }

    /// Has room made for what is wanted, beside what the data that waits
    /// now needs.
    fn make_room(&self, txn: &mut Txn, wants: Wants) -> Result<()> {
        txn.writer.waiting = self.data_reserved.load(Ordering::Acquire);
        txn.writer.make_room(&self.volume, wants)
    }

    fn change_with<R>(&self, wants: Wants, f: impl FnOnce(&mut Txn) -> Result<R>) -> Result<R> {
        let tx = self.tx.as_ref().ok_or(Error::ReadOnly)?;
        let mut txn = HeldTxn::lock(tx);
        self.make_room(&mut txn, wants)?;
        self.touch();
        let result = f(&mut txn);
        self.count_data_room(&mut txn);
        result
    }

    /// Runs the change `f` in a transaction of its own, committed before
    /// and after it, as making a snapshot or removing a subvolume is: the
    /// trees it shares or drops are as the disk has them, and it is on
    /// the disk when it returns.
    pub(crate) fn alone<R>(
        &self,
        freeing: bool,
        f: impl FnOnce(&mut Txn) -> Result<R>,
    ) -> Result<R> {
        let tx = self.tx.as_ref().ok_or(Error::ReadOnly)?;
        let mut txn = HeldTxn::lock(tx);
        self.commit_locked(&mut txn)?;
        self.make_room(&mut txn, if freeing { Wants::Free } else { Wants::Change })?;
        self.touch();
        let result = f(&mut txn);
        self.count_data_room(&mut txn);
        let result = result?;
        self.commit_locked(&mut txn)?;
        Ok(result)
    }

    /// Whether a node of subvolume `subvol` is in use. Those only kept
    /// are let go of first.
    pub(crate) fn in_use(&self, subvol: u64) -> bool {
        self.unkeep_where(|node| node.subvol == subvol);
        self.nodes.lock().any(|(other, _)| other == subvol)
    }

    /// Counts again the bytes data has room for, and those that may wait.
    fn count_data_room(&self, txn: &mut Txn) {
        self.data_room.store(txn.writer.data_room(&self.volume), Ordering::Release);
        self.may_wait.store(txn.writer.may_wait(&self.volume), Ordering::Release);
    }

    /// Writes back the data that waits when it is half of what may, so that
    /// the room it holds in metadata, which is more than it will take, does
    /// not have the change that comes next fail (ADR 1262). It makes a
    /// metadata chunk instead where the device has room for one. The caller
    /// holds no lock.
    pub(crate) fn make_way(&self) {
        let Some(tx) = &self.tx else { return };
        let is_much = || {
            let waits = self.data_reserved.load(Ordering::Acquire);
            waits > self.may_wait.load(Ordering::Acquire) / 2
        };
        if !is_much() {
            return;
        }
        {
            let mut txn = HeldTxn::lock(tx);
            let waits = self.data_reserved.load(Ordering::Acquire).min(AHEAD_MAX);
            // Without a chunk the count says so.
            let _ = self.make_room(&mut txn, Wants::Wait(2 * waits));
            self.count_data_room(&mut txn);
        }
        if is_much() {
            // What cannot be written now is tried again, and told, at the
            // next sync.
            let _ = self.sync();
        }
    }

    /// Whether `total` bytes of data have room, and their items.
    fn has_room(&self, total: u64) -> bool {
        total <= self.data_room.load(Ordering::SeqCst)
            && total <= self.may_wait.load(Ordering::Acquire)
    }

    /// Takes room for `bytes` of data that dirty pages of subvolume
    /// `subvol` will need when they are written back; fails with
    /// [`Error::NoSpace`] when data has no room for them or metadata none
    /// for their items, as Linux's `write` does, and with
    /// [`Error::QuotaExceeded`] when they would take the subvolume's quota
    /// group past a limit (ADR 0170).
    /// Read-only mounts write nothing back.
    pub(crate) fn reserve_data(&self, subvol: u64, bytes: u64) -> Result<()> {
        let Some(tx) = &self.tx else { return Ok(()) };
        crate::quota::reserve(&self.volume, subvol, bytes)?;
        let total = self.data_reserved.fetch_add(bytes, Ordering::SeqCst) + bytes;
        if self.has_room(total) {
            return Ok(());
        }
        // The room counted may be old: count it again, once data and
        // metadata have the chunks that they may lack.
        let made = {
            let mut txn = HeldTxn::lock(tx);
            // What was written back meanwhile waits no more, and chunks are
            // made only for what does.
            let waits = total.min(self.data_reserved.load(Ordering::SeqCst));
            txn.writer.waiting = waits;
            let made = txn.writer.make_room(&self.volume, Wants::Wait(waits));
            self.count_data_room(&mut txn);
            // Under the lock still: a write-back takes its room before it
            // says that its data waits no more.
            if self.has_room(waits) {
                return Ok(());
            }
            made
        };
        self.data_reserved.fetch_sub(bytes, Ordering::AcqRel);
        crate::quota::release(&self.volume, subvol, bytes);
        Err(made.err().unwrap_or(Error::NoSpace))
    }

    /// The bytes of data that hold room, or ask for it now.
    #[cfg(test)]
    pub(crate) fn reserved(&self) -> u64 {
        self.data_reserved.load(Ordering::SeqCst)
    }

    /// Makes sure data has room for `len` bytes more than those that wait to
    /// be written back, for what takes data space without having waited: the
    /// copies a balance makes, or none when it closed a block group. Makes
    /// chunks for it if it must; fails with [`Error::NoSpace`] when there is
    /// no place for them. Pages just written back may count for a moment
    /// still, so on a disk nearly full a second try may find the room.
    pub(crate) fn spare_data(&self, txn: &mut Txn, len: u64) -> Result<()> {
        loop {
            let room = txn.writer.data_room(&self.volume);
            // Writes take room without the transaction's lock: those that
            // did not see what is left of it now are among those that wait.
            self.data_room.store(room.saturating_sub(len), Ordering::SeqCst);
            if self.data_reserved.load(Ordering::SeqCst) + len <= room {
                return Ok(());
            }
            // One that holds an extent whole, if there is a place for it.
            match txn.writer.new_chunk(&self.volume, kind::DATA, len) {
                Err(Error::NoSpace) if len > 0 => {
                    txn.writer.new_chunk(&self.volume, kind::DATA, 0)?;
                }
                made => made?,
            }
        }
    }

    /// Gives back the room [`Inner::reserve_data`] took for `bytes` of
    /// subvolume `subvol`.
    pub(crate) fn release_data(&self, subvol: u64, bytes: u64) {
        crate::quota::release(&self.volume, subvol, bytes);
        let _ = self
            .data_reserved
            .try_update(Ordering::AcqRel, Ordering::Acquire, |r| Some(r.saturating_sub(bytes)));
    }

    /// Notes that the disk lacks a change made now.
    fn touch(&self) {
        let now = radix_vfs::now().max(1);
        let _ = self.since.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
    }

    /// The checksum tree's root, as the running transaction has it.
    pub(crate) fn csums(&self) -> Result<Option<Root>> {
        if self.writable() { self.volume.tree(tree::CSUM) } else { Ok(self.csums) }
    }

    /// Keeps `node` until the next sync: its data or inode waits for it.
    pub(crate) fn pin(&self, node: KArc<BtrfsNode>) -> core::result::Result<(), KArc<BtrfsNode>> {
        self.touch();
        let mut dirty = self.dirty.lock();
        if dirty.nodes.try_reserve(1).is_err() {
            return Err(node);
        }
        let _ = dirty.nodes.push_within_capacity(node);
        dirty.held.add(NODE_BYTES);
        Ok(())
    }

    /// Takes `node`, of a file whose last name is going, out of the nodes
    /// kept for the next sync when nothing else holds it: no one has it
    /// open (the caller's is the other reference) and the sync has not
    /// taken it, so its pages are never written. The caller holds the
    /// transaction, so no lookup finds the node meanwhile; the node table's
    /// lock keeps a shrink from taking it.
    pub(crate) fn take_idle(&self, node: &KArc<BtrfsNode>) -> bool {
        let _nodes = self.nodes.lock();
        let mut dirty = self.dirty.lock();
        if KArc::strong_count(node) != 2 {
            return false;
        }
        let Some(i) = dirty.nodes.iter().rposition(|kept| KArc::ptr_eq(kept, node)) else {
            return false;
        };
        // The caller's reference stays, so this drops nothing.
        drop(dirty.nodes.remove(i));
        dirty.held.less(NODE_BYTES);
        node.unpinned();
        true
    }

    /// Notes that the last node of inode `ino` of subvolume `subvol`, which
    /// has no names left, went: its items go at the next sync. Without
    /// the memory to note it, its orphan item has them go at the next
    /// writable mount.
    pub(crate) fn reaped(&self, subvol: u64, ino: u64) {
        let mut reap = self.reap.lock();
        if reap.try_reserve(1).is_ok() {
            let _ = reap.push_within_capacity((subvol, ino));
        }
    }

    /// What the socket named by inode `ino` of subvolume `subvol` holds,
    /// if one was named there since the mount.
    pub(crate) fn socket(&self, subvol: u64, ino: u64) -> Option<SocketBinding> {
        let sockets = self.sockets.lock();
        let i = sockets.binary_search_by_key(&(subvol, ino), |(k, _)| *k).ok()?;
        Some(sockets[i].1.clone())
    }

    /// Notes that inode `ino` of subvolume `subvol` names a socket that
    /// holds `binding`, or that it no longer does.
    pub(crate) fn set_socket(
        &self,
        subvol: u64,
        ino: u64,
        binding: Option<SocketBinding>,
    ) -> Result<()> {
        let mut sockets = self.sockets.lock();
        match (sockets.binary_search_by_key(&(subvol, ino), |(k, _)| *k), binding) {
            (Ok(i), Some(binding)) => sockets[i].1 = binding,
            (Ok(i), None) => drop(sockets.remove(i)),
            (Err(i), Some(binding)) => mem::insert(&mut sockets, i, ((subvol, ino), binding))?,
            (Err(_), None) => {}
        }
        Ok(())
    }

    /// The node of inode `ino` of subvolume `subvol`, if one is in use. A
    /// node only kept is let go of, and is not: a change to the inode
    /// finds what holds it as it would were nothing kept, and a removed
    /// file no one has open goes with its last name.
    pub(crate) fn live(&self, subvol: u64, ino: u64) -> Option<KArc<BtrfsNode>> {
        let node = self.nodes.find((subvol, ino))?;
        self.unkeep(&node);
        (KArc::strong_count(&node) > 1).then_some(node)
    }

    /// Keeps `node`, just looked up, until about [`KEPT`] others are: the
    /// one it replaces goes after the lock, as that may be its last
    /// reference.
    fn keep(&self, node: &KArc<BtrfsNode>) {
        if node.kept.load(Ordering::Relaxed) {
            return;
        }
        let oldest = {
            let mut kept = self.kept.lock();
            if kept.closed || node.kept.load(Ordering::Relaxed) {
                return;
            }
            let oldest = if kept.nodes.len() < KEPT {
                if mem::push(&mut kept.nodes, node.clone()).is_err() {
                    return;
                }
                None
            } else {
                let at = kept.next;
                kept.next = (at + 1) % KEPT;
                let oldest = core::mem::replace(&mut kept.nodes[at], node.clone());
                oldest.kept.store(false, Ordering::Relaxed);
                Some(oldest)
            };
            node.kept.store(true, Ordering::Relaxed);
            oldest
        };
        drop(oldest);
    }

    /// Lets go of `node`, if it is kept, after the lock.
    fn unkeep(&self, node: &KArc<BtrfsNode>) {
        if !node.kept.load(Ordering::Relaxed) {
            return;
        }
        let taken = {
            let mut kept = self.kept.lock();
            let Some(i) = kept.nodes.iter().position(|other| KArc::ptr_eq(other, node)) else {
                return;
            };
            let taken = kept.nodes.swap_remove(i);
            taken.kept.store(false, Ordering::Relaxed);
            taken
        };
        drop(taken);
    }

    /// Lets go of the kept nodes `going` picks, a few at a time, each
    /// batch after the lock.
    fn unkeep_where(&self, going: impl Fn(&BtrfsNode) -> bool) {
        loop {
            let mut taken: [Option<KArc<BtrfsNode>>; 16] = Default::default();
            let mut count = 0;
            {
                let mut kept = self.kept.lock();
                let mut i = 0;
                while i < kept.nodes.len() && count < taken.len() {
                    if going(&kept.nodes[i]) {
                        let node = kept.nodes.swap_remove(i);
                        node.kept.store(false, Ordering::Relaxed);
                        taken[count] = Some(node);
                        count += 1;
                    } else {
                        i += 1;
                    }
                }
            }
            if count < taken.len() {
                return;
            }
        }
    }

    /// Keeps nothing from now on, and lets go of what is kept: each node
    /// holds what the filesystem's nodes share, so the filesystem would
    /// otherwise never go.
    fn close(&self) {
        self.kept.lock().closed = true;
        self.unkeep_where(|_| true);
    }

    /// How many nodes are kept.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.kept.lock().nodes.len()
    }

    /// Frees the files a crash left removed but open: those with orphan
    /// items, in every subvolume.
    fn clean_orphans(&self) -> Result<()> {
        self.freeing(|txn| {
            let volume = &self.volume;
            let mut key = Key::first(tree::FS, item::ROOT_ITEM);
            loop {
                let subvol = {
                    let cursor = Cursor::seek(volume, &volume.root_tree(), &key)?;
                    match cursor.key() {
                        Some(found) if found.objectid < crate::files::object::LAST_FREE => found,
                        _ => break,
                    }
                };
                key = Key::first(subvol.objectid + 1, item::ROOT_ITEM);
                if subvol.kind != item::ROOT_ITEM
                    || (subvol.objectid != tree::FS && subvol.objectid < tree::FIRST_FREE)
                {
                    continue;
                }
                let mut files = txn.files(volume, subvol.objectid);
                loop {
                    let orphans = files.orphans(64)?;
                    if orphans.is_empty() {
                        break;
                    }
                    for ino in orphans {
                        files.whole(|f| f.free_inode(ino, true))?;
                    }
                }
            }
            Ok(())
        })?;
        // Nothing may have changed.
        if let Some(tx) = &self.tx
            && !HeldTxn::lock(tx).writer.is_dirty()
        {
            self.since.store(0, Ordering::Release);
        }
        Ok(())
    }

    /// Writes every node's data and inode, frees the files removed and
    /// closed, and commits.
    pub(crate) fn sync(&self) -> Result<()> {
        let Some(tx) = &self.tx else { return Ok(()) };
        // Another sync may have taken the nodes this one must wait for and
        // be writing them still: a snapshot taken when this returned would
        // then hold those files without their data.
        let _syncing = self.syncing.lock();
        let (pinned, held) = {
            let mut dirty = self.dirty.lock();
            (core::mem::replace(&mut dirty.nodes, mem::vec()), dirty.held.take())
        };
        let mut failed = None;
        for node in &pinned {
            node.unpinned();
            if let Err(err) = node.flush() {
                failed.get_or_insert(err);
                // It stays dirty, to be tried again.
                node.pin();
            }
        }
        // Nodes go here, with no lock held: a removed one is reaped.
        let count = pinned.len();
        drop(pinned);
        self.nodes.let_go(count);
        drop(held);
        let reap = core::mem::replace(&mut *self.reap.lock(), mem::vec());
        {
            let mut txn = HeldTxn::lock(tx);
            for &(subvol, ino) in &reap {
                txn.files(&self.volume, subvol).whole(|f| f.free_inode(ino, true))?;
            }
            self.commit_locked(&mut txn)?;
        }
        match failed {
            Some(err) => {
                // What failed is tried again a commit's time from now, not
                // at each look of the writeback thread.
                if self.since.load(Ordering::Acquire) != 0 {
                    self.since.store(radix_vfs::now().max(1), Ordering::Release);
                }
                Err(err)
            }
            None => Ok(()),
        }
    }

    /// Makes file `ino` of subvolume `subvol` durable, with the log of
    /// fsyncs when it can, with a commit otherwise (ADR 0154).
    pub(crate) fn sync_file(&self, subvol: u64, ino: u64) -> Result<()> {
        let Some(tx) = &self.tx else { return Ok(()) };
        let mut txn = HeldTxn::lock(tx);
        match txn.writer.log_file(&self.volume, subvol, ino) {
            Ok(true) => Ok(()),
            Ok(false) | Err(Error::NoSpace | Error::NoMemory) => self.commit_locked(&mut txn),
            Err(e) => Err(e),
        }
    }

    /// Commits the running transaction.
    pub(crate) fn commit(&self) -> Result<()> {
        let Some(tx) = &self.tx else { return Ok(()) };
        self.commit_locked(&mut HeldTxn::lock(tx))
    }

    pub(crate) fn commit_locked(&self, txn: &mut Txn) -> Result<()> {
        txn.writer.commit(&self.volume)?;
        // What waits for the next sync keeps the commit due, from the time
        // of the oldest change: a commit of an fsync or a snapshot does not
        // write the pages that wait, so taking the time anew at each would
        // keep them from the disk as long as such commits came within
        // [`COMMIT_NS`] of each other.
        let waiting = !self.dirty.lock().nodes.is_empty() || !self.reap.lock().is_empty();
        if waiting {
            self.touch();
        } else {
            self.since.store(0, Ordering::Release);
        }
        Ok(())
    }

    /// Runs `f` with the workspace of compressed reads, made if need be.
    pub(crate) fn with_workspace<R>(
        &self,
        f: impl FnOnce(&mut Workspace) -> Result<R>,
    ) -> Result<R> {
        self.with_workspaces(false, |workspace, _| f(workspace))
    }

    /// Runs `f` with the workspace of compressed reads, made if need be,
    /// and, when `two` and `radix_vfs::join` may use another CPU, the
    /// second, for the half of a run that CPU uncompresses: made if there
    /// is memory for it, or else `None`.
    pub(crate) fn with_workspaces<R>(
        &self,
        two: bool,
        f: impl FnOnce(&mut Workspace, Option<&mut Workspace>) -> Result<R>,
    ) -> Result<R> {
        let mut slots = self.workspaces.lock();
        let [first, second] = &mut *slots;
        let first = match first {
            Some(workspace) => workspace,
            empty => empty.insert(Workspace::boxed()?),
        };
        let two = two && radix_vfs::joins();
        if two && second.is_none() {
            *second = Workspace::boxed().ok();
        }
        f(first, if two { second.as_deref_mut() } else { None })
    }

    /// Whether data written is compressed.
    pub(crate) fn compress(&self) -> bool {
        self.compress.load(Ordering::Relaxed)
    }

    /// Runs `f` with up to `want` of the packers of compressed writes,
    /// made if need be: the first always, the others when
    /// `radix_vfs::join` may use another CPU and there is memory for them.
    /// It gets one, two, or [`PACKERS`].
    pub(crate) fn with_packers<R>(
        &self,
        want: usize,
        f: impl FnOnce(&mut [KBox<Packer>]) -> Result<R>,
    ) -> Result<R> {
        let mut packers = self.packers.lock();
        let want = if radix_vfs::joins() { want.clamp(1, PACKERS) } else { 1 };
        while packers.len() < want {
            let made = Packer::boxed().and_then(|packer| Ok(mem::push(&mut packers, packer)?));
            match made {
                Ok(()) => {}
                Err(err) if packers.is_empty() => return Err(err),
                Err(_) => break,
            }
        }
        // Two to a side: three are used as two.
        let got = match packers.len().min(want) {
            3 => 2,
            n => n,
        };
        f(&mut packers[..got])
    }

    /// Drops the packers of compressed writes, unless a write is under
    /// way.
    fn drop_packers(&self, wanted: &mut Wanted) {
        let Some(mut packers) = wanted.hold(&self.packers) else { return };
        wanted.count(packers.iter().map(|packer| packer.held()).sum());
        packers.clear();
    }

    /// Drops the workspaces of compressed reads, unless a read is under
    /// way.
    fn drop_workspace(&self, wanted: &mut Wanted) {
        let Some(mut slots) = wanted.hold(&self.workspaces) else { return };
        let taken = slots.iter_mut().filter_map(Option::take);
        wanted.count(taken.map(|workspace| workspace.pages()).sum());
    }

    /// The node of inode `ino` of subvolume `subvol`, whose tree is
    /// `tree`: the one in use, or a new one.
    pub(crate) fn node_for(
        this: &KArc<Inner>,
        subvol: u64,
        tree: Root,
        ino: u64,
        read_only: bool,
    ) -> Result<KArc<BtrfsNode>> {
        let key = (subvol, ino);
        if let Some(node) = this.nodes.find(key) {
            this.keep(&node);
            return Ok(node);
        }
        let node = mem::arc(BtrfsNode::load(this.clone(), subvol, tree, ino, read_only)?)?;
        BtrfsNode::placed(&node);
        let mut nodes = this.nodes.lock();
        if let Some(other) = nodes.find(key) {
            // Another lookup read it first: the new node goes, after the
            // lock.
            drop(nodes);
            this.keep(&other);
            return Ok(other);
        }
        nodes.put(key, &node)?;
        drop(nodes);
        this.keep(&node);
        Ok(node)
    }

    /// Notes that subvolume `subvol` was received, and nothing in it may
    /// change from now on, as its root item says: nodes of it loaded
    /// before were loaded writable (ADR 0462).
    pub(crate) fn note_received(&self, subvol: u64) -> Result<()> {
        let mut received = self.received.lock();
        if !received.contains(&subvol) {
            mem::push(&mut received, subvol)?;
        }
        self.any_received.store(true, Ordering::Release);
        Ok(())
    }

    /// Forgets that subvolume `subvol` was received, as it is removed: a
    /// subvolume made after it may be given its number, as Linux numbers
    /// them, and may change.
    pub(crate) fn forget_received(&self, subvol: u64) {
        self.received.lock().retain(|&s| s != subvol);
    }

    /// Whether subvolume `subvol` was received while mounted, and so is
    /// read-only, whatever its nodes loaded before say.
    pub(crate) fn received(&self, subvol: u64) -> bool {
        self.any_received.load(Ordering::Acquire) && self.received.lock().contains(&subvol)
    }
}

impl FileSystem for BtrfsFs {
    fn kind(&self) -> FsKind {
        FsKind::Btrfs
    }

    fn root(&self) -> NodeRef {
        self.root.clone()
    }

    /// What its files can fill and what of that is free, each byte counted
    /// once however many copies the profile of its data keeps, as Linux's
    /// `df` counts them: a mirror's size is what its smaller disk holds.
    fn info(&self) -> FsInfo {
        let volume = &self.inner.volume;
        let sb = volume.superblock();
        let sector = u64::from(sb.sectorsize);
        let (free, flags) = match &self.inner.tx {
            // What a file may still take, as Linux's `df` counts what is
            // available: data's room, less what dirty pages will take.
            Some(tx) => {
                let mut tx = HeldTxn::lock(tx);
                let room = tx.writer.free_for_data(volume).unwrap_or(0);
                let free = room.saturating_sub(self.inner.data_reserved.load(Ordering::Acquire));
                (Some(free), tx.writer.space.flags_for(kind::DATA))
            }
            None => (None, volume.data_flags()),
        };
        let size = crate::grow::capacity(volume, flags.unwrap_or(0));
        let size = size.unwrap_or_else(|_| volume.total_bytes());
        let free = free.unwrap_or_else(|| size.saturating_sub(sb.bytes_used));
        FsInfo {
            block_size: sb.sectorsize,
            // While a balance converts the data, some of it may still have
            // the profile that takes less.
            blocks: size.max(free) / sector,
            free: free / sector,
            ..FsInfo::default()
        }
    }

    fn read_only(&self) -> bool {
        !self.inner.writable()
    }

    fn sync(&self) -> Result<()> {
        self.inner.sync()
    }

    fn scrub(&self, repair: bool) -> Result<radix_vfs::Scrub> {
        crate::scrub::scrub(&self.inner, repair)
    }

    fn replace_disk(&self, devid: u64, device: DeviceRef) -> Result<radix_vfs::Scrub> {
        crate::replace::replace(&self.inner, devid, &device)
    }

    fn trim(&self, minimum: u64) -> Result<u64> {
        crate::trim::trim(&self.inner, minimum)
    }

    fn add_disk(&self, device: DeviceRef) -> Result<u64> {
        crate::balance::add_disk(&self.inner, &device)
    }

    fn remove_disk(&self, devid: u64) -> Result<()> {
        crate::balance::remove_disk(&self.inner, devid)
    }

    fn resize_disk(&self, devid: u64, size: u64) -> Result<u64> {
        crate::balance::resize_disk(&self.inner, devid, size)
    }

    fn balance(&self, plan: &radix_vfs::Balance) -> Result<radix_vfs::Balanced> {
        crate::balance::balance(&self.inner, plan)
    }

    fn quota(&self, enable: bool) -> Result<()> {
        let volume = &*self.inner.volume;
        // Off, the quota tree goes: room is made, never taken.
        self.inner.alone(!enable, |txn| {
            if enable {
                txn.writer.enable_quotas(volume)
            } else {
                txn.writer.disable_quotas(volume)
            }
        })
    }

    fn qgroups(&self) -> Result<KVec<radix_vfs::Qgroup>> {
        crate::quota::qgroups(&self.inner.volume, self.inner.writable())
    }

    fn limit_qgroup(&self, id: u64, max_referenced: u64, max_exclusive: u64) -> Result<()> {
        let volume = &*self.inner.volume;
        self.inner.change(|txn| txn.writer.limit_qgroup(volume, id, max_referenced, max_exclusive))
    }

    /// Whether the disk lacks a change: a change since the last commit, a
    /// page or node waiting for the next sync, or a file to free.
    /// Powering off syncs it then, however new the change.
    fn is_dirty(&self) -> bool {
        self.inner.since.load(Ordering::Acquire) != 0
            || self.inner.data_reserved.load(Ordering::Acquire) != 0
            || !self.inner.dirty.lock().nodes.is_empty()
            || !self.inner.reap.lock().is_empty()
    }

    fn is_syncing(&self) -> bool {
        self.inner.syncing.try_lock().is_none()
    }

    /// Whether a commit is due: the oldest change the disk lacks is
    /// [`COMMIT_NS`] old, or more than [`DIRTY_PAGES_MAX`] pages wait, of
    /// files or of what is kept beside them.
    fn is_due(&self) -> bool {
        let since = self.inner.since.load(Ordering::Acquire);
        if since == 0 {
            return false;
        }
        if radix_vfs::now().saturating_sub(since) >= COMMIT_NS {
            return true;
        }
        // Each dirty page holds the room it reserved, so the room counts
        // them without a lock: summing the files' counts under the dirty
        // list's lock took each file's state after the list, which a sync
        // takes in the other order (the file's state, the transaction,
        // then the list).
        let most = DIRTY_PAGES_MAX * PAGE_SIZE;
        self.inner.data_reserved.load(Ordering::Acquire) > most as u64 || self.held() > most
    }

    fn label(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        match self.inner.volume.superblock().label() {
            Some(label) => out.write_str(label),
            None => Ok(()),
        }
    }

    fn shrink(&self, wanted: &mut Wanted) {
        self.inner.nodes.forget_ended(wanted);
        self.inner.volume.shrink(wanted);
        self.inner.drop_workspace(wanted);
        self.inner.drop_packers(wanted);
        self.inner.nodes.shrink(wanted, BtrfsNode::shrink);
    }

    /// A node holds only memory: nothing is written when it goes, and a
    /// removed one's items go at the next sync.
    fn light_drops(&self) -> bool {
        true
    }
}
