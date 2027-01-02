// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mount table and path resolution.
//!
//! The [`Vfs`] joins filesystems into one tree: each [`Mount`] puts a
//! filesystem's root over a directory of another mount (its *mount
//! point*), and the root mount is the tree's root. A place in the tree is
//! a [`Location`]: a mount and a node of its filesystem. Directory
//! capabilities hold one, and every path is resolved beneath one
//! ([`Vfs::resolve`]).
//!
//! Resolution walks the path's components from the location, keeping the
//! chain of locations it passed: a name looks the next node up, and moves
//! onto the root of whatever is mounted there; `..` steps back along the
//! chain, so it never leaves the location the walk began at (an attempt
//! is [`Error::Outside`]); `.` stays. A path with no `..`, the common
//! case, needs no chain: the walk then holds only where it is, and takes
//! no references to the places it passes.
//!
//! Mount points are told by the node's address: every filesystem keeps
//! one node per file while it is referenced, and the mount keeps its
//! mount point referenced. Each mount also keeps a filter of the nodes
//! mounted on (a bit for each, chosen by address, as in a Bloom filter),
//! so that a walk past a node whose bit is clear knows, without the mount
//! table or its lock, that nothing is mounted there; Linux marks mount
//! points in its directory cache for the same reason (`DCACHE_MOUNTED`).
//!
//! A view ([`crate::view`], ADR 0215) is a mount in no tree, of
//! directories the kernel makes, with places of the tree attached to some
//! of their names: a walk crosses onto what is attached as onto a mount's
//! root, through the same filter.

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_sync::cpu_ref::{CpuCount, CpuCounted, CpuRef};
use radix_sync::{Mutex, rcu};

use crate::attributes::{self, Inherited};
use crate::mem::{self, KArc, KVec};
use crate::named;
use crate::owners;
use crate::path::{self, Component};
use crate::writes::Writer;
use crate::{
    Access, Error, FsRef, Kind, ListFn, MAX_LINKS, Node, NodeRef, PATH_MAX, Result, Stat, TreeItem,
    TreeRange, Wanted, Who, address, mode, want,
};

/// A filesystem mounted on a directory.
pub struct Mount {
    /// Its number, unique since boot.
    pub id: u64,
    /// The filesystem.
    pub fs: FsRef,
    /// What its filesystem's [`crate::FileSystem::light_drops`] and
    /// [`crate::FileSystem::quiet_opens`] say, asked once here rather than
    /// through `fs` at every close and open (ADR 1010).
    light_drops: bool,
    quiet_opens: bool,
    root: NodeRef,
    /// Where it is mounted: the mount and directory it covers; none for
    /// the root mount.
    on: Option<(MountRef, NodeRef)>,
    /// Whether it was mounted read-only.
    read_only: bool,
    /// Where it is in the tree, from the root, for `/processes/mounts`.
    path: KVec<u8>,
    /// Whether it is in no tree ([`Mount::detached`]).
    detached: bool,
    /// What it was mounted from: a device's name, or the filesystem's.
    source: KVec<u8>,
    /// Whether the disk it was mounted from is gone ([`Vfs::lose`]).
    lost: AtomicBool,
    /// The filter of its nodes that something is mounted on: bit
    /// [`filter_bit`] of each is set. Changed only under the table's lock;
    /// a bit is set before its mount is in the table, and cleared after it
    /// has left. A view's are those of its attached places, set under its
    /// own lock.
    covered: [AtomicU64; FILTER_WORDS],
    /// What it attaches, if it is a view's.
    pub(crate) view: Option<crate::view::View>,
    /// How its references are counted: on each CPU while it is in the
    /// tree (ADR 0404), by its `Arc` otherwise.
    count: CpuCount,
}

impl CpuCounted for Mount {
    fn cpu_count(&self) -> &CpuCount {
        &self.count
    }
}

/// How often an open that makes a file looks again for one that another
/// made first: past that, its directory refuses a name it does not show.
const MAX_LOOKS: u32 = 16;

/// The words of a mount's filter of mount points: 128 bits, enough that
/// the root, with a dozen mounts on it, rarely sends a walk to the table.
const FILTER_WORDS: usize = 2;

/// The bit of a mount's filter that stands for the node at `address`:
/// Fibonacci hashing of the address, whose low bits are the same for
/// every node of a type.
fn filter_bit(address: usize) -> (usize, u64) {
    let hash = (address as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 57;
    ((hash >> 6) as usize % FILTER_WORDS, 1 << (hash & 63))
}

/// A mount, shared. While the mount is in the tree its references are
/// counted on each CPU, as every file opened on it holds one (ADR 0404):
/// [`Vfs::unmount`] pauses that to see whether any but its own are left.
pub type MountRef = CpuRef<Mount, mem::Alloc>;

impl Mount {
    /// A mount of `fs` that is in no tree, for files that live outside
    /// it, such as pipes: a [`Location`] needs a mount, and nothing is
    /// ever resolved through this one.
    pub fn detached(fs: FsRef, source: &str) -> Result<MountRef> {
        let root = fs.root();
        Ok(MountRef::new(mem::arc(Mount {
            id: crate::next_id(),
            light_drops: fs.light_drops(),
            quiet_opens: fs.quiet_opens(),
            fs,
            root,
            on: None,
            read_only: false,
            path: mem::vec(),
            detached: true,
            source: mem::copy(source.as_bytes())?,
            lost: AtomicBool::new(false),
            covered: [const { AtomicU64::new(0) }; FILTER_WORDS],
            view: None,
            count: CpuCount::new(),
        })?))
    }

    /// A mount of `fs` in no tree that walks go through, for a filesystem
    /// a capability alone reaches, as the `/processes` of a resource
    /// domain (ADR 0473) that a view attaches: unlike
    /// [`Mount::detached`], a view takes its root.
    pub fn apart(fs: FsRef, source: &str) -> Result<MountRef> {
        let root = fs.root();
        Ok(MountRef::new(mem::arc(Mount {
            id: crate::next_id(),
            light_drops: fs.light_drops(),
            quiet_opens: fs.quiet_opens(),
            fs,
            root,
            on: None,
            read_only: false,
            path: mem::vec(),
            detached: false,
            source: mem::copy(source.as_bytes())?,
            lost: AtomicBool::new(false),
            covered: [const { AtomicU64::new(0) }; FILTER_WORDS],
            view: None,
            count: CpuCount::new(),
        })?))
    }

    /// A view's mount of `fs`, in no tree and read-only to everything but
    /// the view's own calls ([`crate::view`]).
    pub(crate) fn of_view(fs: FsRef, view: crate::view::View) -> Result<MountRef> {
        let root = fs.root();
        Ok(MountRef::new(mem::arc(Mount {
            id: crate::next_id(),
            light_drops: fs.light_drops(),
            quiet_opens: fs.quiet_opens(),
            fs,
            root,
            on: None,
            read_only: true,
            path: mem::vec(),
            detached: true,
            source: mem::copy(b"view")?,
            lost: AtomicBool::new(false),
            covered: [const { AtomicU64::new(0) }; FILTER_WORDS],
            view: Some(view),
            count: CpuCount::new(),
        })?))
    }

    /// Whether letting go of the last reference to one of its nodes only
    /// frees memory ([`crate::FileSystem::light_drops`]).
    pub fn light_drops(&self) -> bool {
        self.light_drops
    }

    /// Whether an open of one of its nodes need not call it
    /// ([`crate::FileSystem::quiet_opens`]).
    pub fn quiet_opens(&self) -> bool {
        self.quiet_opens
    }

    /// Whether nothing on it may change.
    pub fn read_only(&self) -> bool {
        self.read_only || self.fs.read_only()
    }

    /// The id of the view it is, if it is a view's ([`crate::view`]).
    pub fn view_id(&self) -> Option<u64> {
        self.view.as_ref().map(crate::view::View::id)
    }

    /// The id of the user map that owns the view it is, if it is a view's
    /// ([`crate::view`]): 0 for the machine's.
    pub fn view_owner(&self) -> Option<u64> {
        self.view.as_ref().map(crate::view::View::owner)
    }

    /// Where it is in the tree, from the root: `""` for the root mount.
    pub fn path(&self) -> &str {
        core::str::from_utf8(&self.path).unwrap_or("?")
    }

    /// What it was mounted from.
    pub fn source(&self) -> &str {
        core::str::from_utf8(&self.source).unwrap_or("?")
    }

    /// Whether its disk is gone ([`Vfs::lose`]) and never saw changes it
    /// still holds.
    pub fn is_cut_short(&self) -> bool {
        self.lost.load(Ordering::Acquire) && self.fs.is_dirty()
    }

    /// Whether something may be mounted on its node at `address`: false
    /// means nothing is.
    fn may_cover(&self, address: usize) -> bool {
        let (word, bit) = filter_bit(address);
        self.covered[word].load(Ordering::Acquire) & bit != 0
    }

    /// Whether it is in no tree ([`Mount::detached`]).
    pub(crate) fn is_detached(&self) -> bool {
        self.detached
    }

    /// Marks its node at `address` as one something may be on.
    /// Whether it is mounted on a directory of `mount`.
    fn is_on(&self, mount: &MountRef) -> bool {
        self.on.as_ref().is_some_and(|(on, _)| MountRef::ptr_eq(on, mount))
    }

    pub(crate) fn cover(&self, address: usize) {
        let (word, bit) = filter_bit(address);
        self.covered[word].fetch_or(bit, Ordering::Release);
    }
}

/// What may not be done at a place, and at every place beneath it, for the
/// way it was reached: through a view's entry, or a capability made so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bars(u8);

impl Bars {
    /// Nothing is written (ADR 0215).
    pub(crate) const WRITES: Bars = Bars(1);
    /// No socket is reached by its name (ADR 1482).
    pub(crate) const SOCKETS: Bars = Bars(2);

    /// [`Bars::WRITES`] if `read_only`.
    pub(crate) fn read_only(read_only: bool) -> Bars {
        if read_only { Bars::WRITES } else { Bars::default() }
    }

    pub(crate) fn has(self, one: Bars) -> bool {
        self.0 & one.0 != 0
    }
}

impl core::ops::BitOr for Bars {
    type Output = Bars;

    fn bitor(self, other: Bars) -> Bars {
        Bars(self.0 | other.0)
    }
}

impl core::ops::BitOrAssign for Bars {
    fn bitor_assign(&mut self, other: Bars) {
        *self = *self | other;
    }
}

/// A place in the tree.
#[derive(Clone)]
pub struct Location {
    /// The mount it is on.
    pub mount: MountRef,
    /// The node.
    pub node: NodeRef,
    /// What the way here bars, at every place beneath it too.
    pub(crate) bars: Bars,
}

/// Where a walk from a base ended ([`Vfs::reach`]), but for what it
/// shares with the base: the mount once the walk crossed onto another,
/// and the node once it moved, with its kind where the walk learned it.
struct Reached {
    mount: Option<MountRef>,
    node: Option<NodeRef>,
    kind: Option<Kind>,
    bars: Bars,
}

impl From<Location> for Reached {
    fn from(at: Location) -> Reached {
        Reached { mount: Some(at.mount), node: Some(at.node), kind: None, bars: at.bars }
    }
}

impl Location {
    /// `node` of `mount`.
    pub fn new(mount: MountRef, node: NodeRef) -> Location {
        Location { mount, node, bars: Bars::default() }
    }

    /// The node `node` beneath it, on its mount, with what it bars.
    pub(crate) fn beneath(&self, node: NodeRef) -> Location {
        Location { mount: self.mount.clone(), node, bars: self.bars }
    }

    /// The same place, where no socket is reached by its name, nor at any
    /// place reached through it (ADR 1482).
    pub fn without_sockets(&self) -> Location {
        Location { bars: self.bars | Bars::SOCKETS, ..self.clone() }
    }

    /// Fails with [`Error::Denied`] if the way here reaches no socket by its
    /// name.
    pub fn reaches_sockets(&self) -> Result<()> {
        if self.bars.has(Bars::SOCKETS) { Err(Error::Denied) } else { Ok(()) }
    }

    /// Whether `node`, here, would be a way to a socket in `target` that it is
    /// not here: one, or a directory that may hold some. Neither gets a name
    /// there.
    fn keeps_from(&self, target: &Location, node: &dyn Node) -> bool {
        self.bars.has(Bars::SOCKETS)
            && !target.bars.has(Bars::SOCKETS)
            && matches!(node.kind(), Kind::Socket | Kind::Directory)
    }

    /// Whether nothing may be written here: its mount is read-only, or it
    /// was reached through a view's read-only entry.
    pub fn read_only(&self) -> bool {
        self.bars.has(Bars::WRITES) || self.mount.read_only()
    }

    /// Whether it is a view's own directory or file, not a place one
    /// attaches (ADR 0215).
    pub fn in_view(&self) -> bool {
        self.mount.view.is_some()
    }

    /// Whether it is a view's root.
    pub fn is_view_root(&self) -> bool {
        self.in_view() && address(&self.node) == address(&self.mount.root)
    }

    /// The directory under it when it is a view's folder with one (ADR
    /// 0640): the folder shows its status, owner and times, and a change
    /// of them is the directory's. It bars what this does.
    #[inline]
    pub fn under(&self) -> Option<Location> {
        let below = crate::view::under(&self.mount, &self.node)?;
        Some(Location { bars: below.bars | self.bars, ..below })
    }

    /// Whether it is the same place as `other`.
    pub fn same(&self, other: &Location) -> bool {
        MountRef::ptr_eq(&self.mount, &other.mount) && address(&self.node) == address(&other.node)
    }

    /// Its path from the tree's root if it is the root of a mount in the
    /// tree, whose path the tree keeps: `""` for the tree's root. A view's
    /// root is `""` too, as it is `/` to a program whose root it is, which
    /// sees real paths beneath it (ADR 0215).
    pub fn mount_path(&self) -> Option<&[u8]> {
        (address(&self.node) == address(&self.mount.root)
            && (!self.mount.detached || self.in_view()))
        .then_some(&self.mount.path[..])
    }

    /// Fails with [`Error::ReadOnly`] if its mount, or the node itself, is
    /// read-only.
    pub fn writable(&self) -> Result<()> {
        if self.read_only() || self.node.read_only() { Err(Error::ReadOnly) } else { Ok(()) }
    }

    /// What every change of a file's contents or size makes first, once it
    /// may be made: for one through a capability with a user map, if
    /// `mapped`, the file loses what would run it with more than its writer
    /// has ([`owners::remove_privileges`]).
    ///
    /// # Errors
    ///
    /// As [`owners::remove_privileges`].
    #[inline]
    pub fn contents_change(&self, mapped: bool) -> Result<()> {
        if mapped { owners::remove_privileges(&*self.node) } else { Ok(()) }
    }
}

/// What a node of `kind` that `who` makes in directory `dir` with
/// `access` gets, and what it takes of the directory's default access
/// list, to set once it is made ([`Made::finish`]). Its mode loses the
/// bits of `who`'s file mode mask, unless the directory has a default
/// list, which the mode is masked with in its place, as Linux's
/// `posix_acl_create` has it (ADR 0256); a symbolic link's mode stays
/// 0777. In a directory with the set-group-ID bit, as POSIX lets Linux
/// have it, it takes the directory's group, and a directory that bit
/// too, so that a shared folder's files all take its group.
///
/// Through a capability with a user map ([`owners`], ADR 0632), the mode
/// so made and the caller's inside ids go in the node's owner record
/// ([`owners::InsideWho::made`]), and the node itself gets
/// [`owners::forced_mode`]'s mode and no access lists, so that the person
/// it truly belongs to can always read and write it. The map's maker
/// standing as themselves ([`owners::InsideWho::is_maker`]) makes their own
/// file, as outside, with no record (ADR 1157).
pub fn made_with(who: &Who, dir: &Location, access: Access, kind: Kind) -> Result<Made> {
    let parent = dir.node.access();
    let mut access = access;
    let mut inherited = Inherited::default();
    if kind != Kind::Symlink {
        match attributes::default_list(&*dir.node)? {
            Some(default) => {
                let (mode, takes) = Inherited::from(&default, kind, access.mode)?;
                access.mode = mode;
                inherited = takes;
            }
            None => access.mode &= !(who.file_mask & 0o777),
        }
    }
    if let Some(inside) = who.inside.as_ref().filter(|inside| !inside.is_maker()) {
        let record = inside.made(&*dir.node, kind, access.mode);
        let mode = owners::forced_mode(kind, access.mode);
        let group = if parent.mode & mode::SET_GROUP != 0 { parent.group } else { access.group };
        let access = Access { group, mode, ..access };
        return Ok(Made { access, inherited: Inherited::default(), record: Some(record) });
    }
    if parent.mode & mode::SET_GROUP != 0 {
        let extra = if kind == Kind::Directory { mode::SET_GROUP } else { 0 };
        access = Access { group: parent.group, mode: access.mode | extra, ..access };
    }
    Ok(Made { access, inherited, record: None })
}

/// What [`made_with`] gives a node about to be made: its access, what it
/// takes of its directory's default access list, and the owner record
/// it gets.
pub struct Made {
    /// Its owner, group and mode.
    pub access: Access,
    inherited: Inherited,
    record: Option<owners::OwnerRecord>,
}

impl Made {
    /// Sets on `node`, just made as `name` in `dir`, the access lists it
    /// takes and its owner record. If that fails the node goes again, as
    /// Linux makes none it cannot give its lists: without them its group
    /// bits, which are the list's mask, would be its group's, and without
    /// its record it would show the wrong owner.
    pub fn finish(&self, dir: &dyn crate::Node, name: &str, node: &NodeRef) -> Result<()> {
        if let Some(record) = &self.record {
            owners::write_made(&**node, record).inspect_err(|_| {
                let _ = dir.remove(name);
            })?;
        }
        if self.inherited.is_empty() {
            return Ok(());
        }
        self.inherited.apply(&**node).inspect_err(|_| {
            let _ = dir.remove(name);
        })
    }
}

/// Whether `who` may look names up in `node`, of `kind` where the caller
/// knows it: search it, if it is a directory. In anything else the lookup
/// fails with not-a-directory, as on Linux, whatever its mode.
#[inline]
fn may_search(who: &Who, node: &dyn crate::Node, kind: Option<Kind>) -> Result<()> {
    if who.bypass {
        return Ok(());
    }
    let kind = kind.unwrap_or_else(|| node.kind());
    if kind != Kind::Directory {
        return Ok(());
    }
    who.check_as(node, kind, want::EXECUTE)
}

/// The directory under `at`, a view's folder, for a name the folder does
/// not have (ADR 0640), read-only if `at` is: [`Error::NotFound`] if it
/// has none. `who` must be able to search it, as any directory a walk
/// looks in.
#[cold]
fn under_of(who: &Who, at: &Location) -> Result<Location> {
    let below = at.under().ok_or(Error::NotFound)?;
    may_search(who, &*below.node, None)?;
    Ok(below)
}

/// Makes `at`, a view's folder that `name` is in, the directory under
/// it, if it has one, when the folder does not have `name`: a name the
/// directory's, or a new one, made there (ADR 0640). Out of line, as only
/// a view's folder has one.
#[cold]
#[inline(never)]
fn parent_in_view(who: &Who, at: &mut Location, name: &str) -> Result<()> {
    if !matches!(at.node.lookup(name), Err(Error::NotFound)) {
        return Ok(());
    }
    match under_of(who, at) {
        Ok(below) => *at = below,
        Err(Error::NotFound) => {}
        Err(err) => return Err(err),
    }
    Ok(())
}

/// `name` in the directory under `here`, a view's folder that does not
/// have it (ADR 0640), as a walk steps to it: [`Error::NotFound`] if
/// `here` has none or the directory lacks it too.
#[cold]
#[inline(never)]
fn step_under(who: &Who, here: &Location, name: &str) -> Result<Location> {
    let below = under_of(who, here)?;
    let node = below.node.lookup(name)?;
    Ok(below.beneath(node))
}

/// `name` in the directory under `here` of `mount` (or `base` while it
/// is none), a view's folder that does not have it (ADR 0640), as
/// [`Vfs::reach`] steps to it: the walk goes on on the directory's
/// mount, read-only if it is. [`Error::NotFound`] if `here` has none or
/// the directory lacks it too.
#[cold]
#[inline(never)]
fn lookup_under(
    who: &Who,
    mount: &mut Option<MountRef>,
    base: &Mount,
    here: &NodeRef,
    name: &str,
    bars: &mut Bars,
) -> Result<NodeRef> {
    let below =
        crate::view::under(mount.as_deref().unwrap_or(base), here).ok_or(Error::NotFound)?;
    may_search(who, &*below.node, None)?;
    let found = below.node.lookup(name)?;
    *bars |= below.bars;
    *mount = Some(below.mount);
    Ok(found)
}

/// Whether the place a walk is at, the last of `chain`, is a directory,
/// in which `.`, `..` and a `/` after its name may follow.
fn in_directory(chain: &[Step]) -> bool {
    chain.last().is_some_and(|(at, _)| at.node.kind() == Kind::Directory)
}

/// Fails `path` with [`Error::NotDirectory`] when a `/` follows its last
/// name and `node`, the entry of that name, which is not followed if it
/// is a symbolic link, is not a directory, as Linux's `unlink`, `rmdir`
/// and `rename` do.
fn slash_is_a_directory(path: &str, node: &dyn crate::Node) -> Result<()> {
    if path::ends_in_slash(path) && node.kind() != Kind::Directory {
        return Err(Error::NotDirectory);
    }
    Ok(())
}

/// Fails the new entry `path`, which is not a directory, with
/// [`Error::NotFound`] when a `/` follows its name: it asks for a
/// directory that is not there, as Linux's `link`, `symlink` and `mknod`
/// have it.
fn new_name_takes_no_slash(path: &str) -> Result<()> {
    if path::ends_in_slash(path) {
        return Err(Error::NotFound);
    }
    Ok(())
}

/// Whether `who` may change the entries of the directory at `dir`: write
/// and search it.
fn may_change(who: &Who, dir: &Location) -> Result<()> {
    who.check(&*dir.node, want::WRITE | want::EXECUTE)
}

/// Whether `who` may remove `node` from the directory at `dir`: change
/// the directory, and in a sticky one, own the node or the directory, as
/// POSIX has it (ADR 0214).
fn may_remove(who: &Who, dir: &Location, node: &dyn crate::Node) -> Result<()> {
    may_change(who, dir)?;
    if let Some(inside) = &who.inside {
        inside.may_remove(&*dir.node, node)?;
    }
    if who.bypass {
        return Ok(());
    }
    let parent = dir.node.access();
    if parent.mode & mode::STICKY != 0 && !who.owns(parent) && !who.owns(node.access()) {
        return Err(Error::NotPermitted);
    }
    Ok(())
}

/// How `open` opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenFlags {
    /// Make the file if it is not there, with this owner, group and mode
    /// ([`made_with`]); a directory there fails with
    /// [`Error::IsDirectory`].
    pub create: Option<Access>,
    /// With `create`: fail if it is there.
    pub exclusive: bool,
    /// Cut the file to nothing; a directory fails with
    /// [`Error::IsDirectory`].
    pub truncate: bool,
    /// Fail unless it is a directory.
    pub directory: bool,
    /// Fail with [`Error::Loop`] if the last name is a symbolic link,
    /// rather than follow it.
    pub no_follow: bool,
    /// What the opener will do with a file that is there, as [`want`]'s
    /// bits, which the second gate checks (ADR 0214).
    pub want: u16,
}

/// The tree of mounted filesystems.
pub struct Vfs {
    root: Location,
    mounts: Mutex<KVec<MountRef>>,
    /// The filesystems of `mounts`, each once, for [`Vfs::shrink`]. An
    /// unmount holds the mounts while it syncs, for seconds on a slow
    /// disk; this lock is held for moments, never while memory is taken,
    /// and the list changes only with the mounts, under their lock.
    filesystems: Mutex<KVec<FsRef>>,
}

/// One step of a resolution: where it is, and where in the walk's names
/// is the name that led there.
type Step = (Location, core::ops::Range<usize>);

impl Vfs {
    /// A tree whose root is `fs`'s root, mounted from `source`.
    pub fn new(fs: FsRef, source: &str) -> Result<Vfs> {
        let root = fs.root();
        let mount = MountRef::new(mem::arc(Mount {
            id: crate::next_id(),
            light_drops: fs.light_drops(),
            quiet_opens: fs.quiet_opens(),
            fs,
            root: root.clone(),
            on: None,
            read_only: false,
            path: mem::vec(),
            detached: false,
            source: mem::copy(source.as_bytes())?,
            lost: AtomicBool::new(false),
            covered: [const { AtomicU64::new(0) }; FILTER_WORDS],
            view: None,
            count: CpuCount::new(),
        })?);
        let mut mounts = mem::vec();
        mounts.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let mut filesystems = mem::vec_with_capacity(1)?;
        let _ = filesystems.push_within_capacity(mount.fs.clone());
        // In the tree: counted on each CPU from now on.
        MountRef::count_on_cpus(&mount);
        let _ = mounts.push_within_capacity(mount.clone());
        Ok(Vfs {
            root: Location::new(mount, root),
            mounts: Mutex::new(mounts),
            filesystems: Mutex::new(filesystems),
        })
    }

    /// The root of the tree.
    pub fn root(&self) -> Location {
        self.root.clone()
    }

    /// What is mounted on `node` of `mount`, if anything.
    fn mounted_on(&self, mount: &Mount, node: &NodeRef) -> Option<MountRef> {
        let node = address(node);
        if !mount.may_cover(node) {
            return None;
        }
        let mounts = self.mounts.lock();
        mounts
            .iter()
            .find(|m| {
                m.on.as_ref().is_some_and(|(on, covered)| {
                    core::ptr::eq(MountRef::as_ptr(on), mount) && address(covered) == node
                })
            })
            .cloned()
    }

    /// The root of what is mounted on `node` of `mount`, and so on up a
    /// stack of mounts; none if nothing is.
    fn mounted_root(&self, mount: &Mount, node: &NodeRef) -> Option<Location> {
        let mut top = self.mounted_on(mount, node)?;
        while let Some(next) = self.mounted_on(&top, &top.root) {
            top = next;
        }
        Some(Location::new(top.clone(), top.root.clone()))
    }

    /// What is on `node` of `mount`: the root of what is mounted there,
    /// and so on up a stack of mounts; or, on a view's, the place it
    /// attached there, with what it was attached to bar, or what is mounted
    /// on that place since. None if nothing is.
    fn over(&self, mount: &Mount, node: &NodeRef) -> Option<Location> {
        let Some(view) = &mount.view else {
            return self.mounted_root(mount, node);
        };
        if !mount.may_cover(address(node)) {
            return None;
        }
        let attached = view.attached(address(node))?;
        Some(match self.mounted_root(&attached.mount, &attached.node) {
            Some(top) => Location { bars: attached.bars, ..top },
            None => attached,
        })
    }

    /// `at`, or what is on it ([`Vfs::over`]), with what `at` bars.
    pub(crate) fn cross(&self, at: Location) -> Location {
        match self.over(&at.mount, &at.node) {
            Some(top) => Location { bars: top.bars | at.bars, ..top },
            None => at,
        }
    }

    /// Walks `path` from `base`, calling `f` with the chain of steps: the
    /// places it passed, each with the name that led there. A symbolic
    /// link on the way is followed, as is one that is the last name when
    /// `follow` is set or a `/` follows it: the path goes on from the
    /// link's directory with the link's target in its place, or, for a
    /// target that starts with `/`, from `base`, as if `base` were the
    /// root, unless `who.absolute_links_leave`, which fails with
    /// [`Error::Outside`] as a `..` above `base` does (ADR 0498). At most
    /// [`MAX_LINKS`] are followed. `..` steps back along the chain; at
    /// `base` it stays there when `base` is the tree's root or a view's,
    /// as `/..` is `/`, and is refused anywhere else. Each directory it
    /// looks in must let `who` search it (ADR 0214).
    fn walk<T>(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
        f: impl FnOnce(&[Step], &[u8]) -> Result<T>,
    ) -> Result<T> {
        let mut chain: KVec<Step> = mem::vec_with_capacity(8)?;
        let mut names: KVec<u8> = mem::vec();
        mem::push(&mut chain, (base.clone(), 0..0))?;
        let at_root = base.same(&self.root) || base.is_view_root();
        // The path left to walk, once a link has replaced what was walked.
        let mut owned: Option<KVec<u8>> = None;
        let mut links = 0;
        'walk: loop {
            let text = match &owned {
                // Built from the path and links' targets, which are text.
                Some(bytes) => core::str::from_utf8(bytes).map_err(|_| Error::BadName)?,
                None => path,
            };
            let mut components = path::components(text);
            while let Some(component) = components.next() {
                let component = component?;
                if let Some((here, _)) = chain.last() {
                    may_search(who, &*here.node, None)?;
                }
                match component {
                    // `.` and `..` are a directory's entries, as names are:
                    // after a file, they are not there.
                    Component::Current | Component::Parent if !in_directory(&chain) => {
                        return Err(Error::NotDirectory);
                    }
                    Component::Current => {}
                    Component::Parent if chain.len() == 1 && at_root => {}
                    Component::Parent if chain.len() == 1 => return Err(Error::Outside),
                    Component::Parent => {
                        if let Some((_, name)) = chain.pop() {
                            names.truncate(name.start);
                        }
                    }
                    Component::Name(name) => {
                        let Some((here, _)) = chain.last() else { return Err(Error::Outside) };
                        let next = match here.node.lookup(name) {
                            Ok(node) => here.beneath(node),
                            Err(Error::NotFound) => step_under(who, here, name)?,
                            Err(err) => return Err(err),
                        };
                        let last = components.at_end();
                        if next.node.kind() == Kind::Symlink
                            && (!last || follow || components.trailing_slash())
                        {
                            links += 1;
                            if links > MAX_LINKS {
                                return Err(Error::Loop);
                            }
                            let target = crate::link_target(&*next.node)?;
                            let rest = components.rest().as_bytes();
                            if target.len() + rest.len() > PATH_MAX {
                                return Err(Error::NameTooLong);
                            }
                            let mut next = mem::vec_with_capacity(target.len() + rest.len())?;
                            mem::extend(&mut next, &target)?;
                            mem::extend(&mut next, rest)?;
                            if target.first() == Some(&b'/') {
                                if who.absolute_links_leave {
                                    return Err(Error::Outside);
                                }
                                chain.truncate(1);
                                names.clear();
                            }
                            owned = Some(next);
                            continue 'walk;
                        }
                        let next = self.cross(next);
                        let start = names.len();
                        mem::extend(&mut names, name.as_bytes())?;
                        mem::push(&mut chain, (next, start..names.len()))?;
                    }
                }
            }
            // A `/` after the last name makes it a directory's.
            if components.trailing_slash() && !in_directory(&chain) {
                return Err(Error::NotDirectory);
            }
            return f(&chain, &names);
        }
    }

    /// Where `path` leads from `base`, following symbolic links ([`walk`]),
    /// for `who`.
    ///
    /// [`walk`]: Vfs::walk
    pub fn resolve(&self, who: &Who, base: &Location, path: &str) -> Result<Location> {
        self.resolve_as(who, base, path, true)
    }

    /// Where `path` leads from `base`, following symbolic links but for
    /// one that is its last name (unless a `/` follows it): what `lstat`
    /// and `readlink` look at.
    pub fn resolve_link(&self, who: &Who, base: &Location, path: &str) -> Result<Location> {
        self.resolve_as(who, base, path, false)
    }

    fn resolve_as(&self, who: &Who, base: &Location, path: &str, follow: bool) -> Result<Location> {
        self.resolve_kind(who, base, path, follow).map(|(at, _)| at)
    }

    /// [`Vfs::resolve_as`], with the kind of the node it leads to where
    /// the walk learned it, which an open needs and need not ask again.
    fn resolve_kind(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
    ) -> Result<(Location, Option<Kind>)> {
        self.reach(who, base, path, follow, |reached| {
            let at = Location {
                mount: reached.mount.unwrap_or_else(|| base.mount.clone()),
                node: reached.node.unwrap_or_else(|| base.node.clone()),
                bars: reached.bars,
            };
            (at, reached.kind)
        })
    }

    /// What `f` makes of the node `path` leads to from `base` for `who`,
    /// and of its mount: the place [`resolve`] finds, or [`resolve_link`]
    /// unless `follow`. A walk that stays on `base`'s mount takes no
    /// reference to the mount, which a stat needs no more than this.
    ///
    /// [`resolve`]: Vfs::resolve
    /// [`resolve_link`]: Vfs::resolve_link
    pub fn look_at<T>(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
        f: impl FnOnce(&Mount, &NodeRef) -> T,
    ) -> Result<T> {
        self.reach(who, base, path, follow, |reached| {
            let mount = reached.mount.as_deref().unwrap_or(&base.mount);
            let node = reached.node.as_ref().unwrap_or(&base.node);
            // A view's folder shows the directory under it (ADR 0640).
            let below = crate::view::under(mount, node);
            let (mount, node) = match &below {
                Some(below) => (&*below.mount, &below.node),
                None => (mount, node),
            };
            f(mount, node)
        })
    }

    /// What `end` makes of where `path` leads from `base`, as
    /// [`Vfs::resolve_as`] finds it, given only what is not `base`'s own.
    /// Inline in its two callers, with `end` inline where the walk ends:
    /// handing back what it found through memory instead cost an open
    /// some 50 instructions.
    #[inline(always)]
    fn reach<T>(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
        end: impl FnOnce(Reached) -> T,
    ) -> Result<T> {
        // `.` alone is `base` itself, as a descriptor's own directory is
        // to fstat(2): it needs no search of it.
        if path == "." {
            let reached = Reached { mount: None, node: None, kind: None, bars: base.bars };
            return Ok(end(reached));
        }
        // Where the walk is, when it has left `base`: a name moves the
        // node on, and a mount there the mount too; what a view's entry
        // bars, it bars for the rest. The node's kind, once a name has
        // moved it, is what the look for a link found, which each step
        // after uses rather than ask the node again.
        let mut mount: Option<MountRef> = None;
        let mut node: Option<NodeRef> = None;
        let mut kind: Option<Kind> = None;
        let mut bars = base.bars;
        let mut components = path::components(path);
        while let Some(component) = components.next() {
            let component = component?;
            let here = node.as_ref().unwrap_or(&base.node);
            may_search(who, &**here, kind)?;
            match component {
                Component::Current if kind.unwrap_or_else(|| here.kind()) != Kind::Directory => {
                    return Err(Error::NotDirectory);
                }
                Component::Current => {}
                // Only `..` and symbolic links need the chain: `..` to
                // step back along, and a link to start again from.
                Component::Parent => {
                    return self.walk_to_end(who, base, path, follow).map(|at| end(at.into()));
                }
                Component::Name(name) => {
                    let (found, found_kind) = match here.lookup_kind(name) {
                        // A view's folder may have a directory under it,
                        // whose names it does not have (ADR 0640): off
                        // the hot path, as only a view's mount has one.
                        Err(Error::NotFound) => {
                            let found =
                                lookup_under(who, &mut mount, &base.mount, here, name, &mut bars)?;
                            let kind = found.kind();
                            (found, kind)
                        }
                        found => found?,
                    };
                    if found_kind == Kind::Symlink
                        && (!components.at_end() || follow || components.trailing_slash())
                    {
                        return self.walk_to_end(who, base, path, follow).map(|at| end(at.into()));
                    }
                    match self.over(mount.as_ref().unwrap_or(&base.mount), &found) {
                        Some(top) => {
                            bars |= top.bars;
                            mount = Some(top.mount);
                            node = Some(top.node);
                            kind = None;
                        }
                        None => {
                            node = Some(found);
                            kind = Some(found_kind);
                        }
                    }
                }
            }
        }
        // A `/` after the last name makes it a directory's; a symbolic link
        // there was followed, by the walk.
        if components.trailing_slash()
            && let Some(node) = &node
            && kind.unwrap_or_else(|| node.kind()) != Kind::Directory
        {
            return Err(Error::NotDirectory);
        }
        Ok(end(Reached { mount, node, kind, bars }))
    }

    /// Where the walk of `path` from `base` ends.
    fn walk_to_end(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
    ) -> Result<Location> {
        self.walk(who, base, path, follow, |chain, _| {
            chain.last().map(|(at, _)| at.clone()).ok_or(Error::Outside)
        })
    }

    /// The directory `path`'s last name is in, and that name. `who` must
    /// be able to search that directory, as each one before it, since
    /// every caller looks the name up there: without search, what the
    /// name leads to, and whether it is there at all, are not `who`'s to
    /// learn, as on Linux (ADR 0214).
    pub fn resolve_parent<'p>(
        &self,
        who: &Who,
        base: &Location,
        path: &'p str,
    ) -> Result<(Location, &'p str)> {
        let (dir, name) = path::split_last(path)?;
        let mut at = self.resolve(who, base, dir)?;
        if at.node.kind() != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        may_search(who, &*at.node, Some(Kind::Directory))?;
        if at.in_view() {
            parent_in_view(who, &mut at, name)?;
        }
        Ok((at, name))
    }

    /// The directory the new entry `path` goes in, and its name, as
    /// [`Vfs::resolve_parent`] finds them, for the operations that make
    /// one. A path whose last component is `.` or `..` leads to a
    /// directory that is there, and fails with [`Error::Exists`] when it
    /// does, as Linux's `mkdir`, `link`, `symlink` and `mknod` do, or as
    /// its walk fails.
    fn resolve_new<'p>(
        &self,
        who: &Who,
        base: &Location,
        path: &'p str,
    ) -> Result<(Location, &'p str)> {
        if path::ends_in_dot(path) {
            self.resolve(who, base, path)?;
            return Err(Error::Exists);
        }
        self.resolve_parent(who, base, path)
    }

    /// Opens `path` beneath `base` for `who`, following symbolic links
    /// unless `flags.no_follow` says not to follow one that is the last
    /// name. A file made through a symbolic link is made where the link
    /// points, as POSIX has it. With `flags.create`, a path, or a link's
    /// target, with a `/` after its last name fails with
    /// [`Error::IsDirectory`], whether or not the name exists, as does
    /// one whose last component is `.` or `..`. One that is there must let `who` do what
    /// `flags.want` asks, and write it to truncate it, and if that is
    /// nothing, be a plain file or a directory ([`Error::Denied`]
    /// otherwise); one the open makes
    /// is `who`'s whatever its mode, and its directory must let `who`
    /// change it. A writer the open takes ([`Vfs::open_file`]) goes as it
    /// returns: this is for an open that writes nothing after it.
    pub fn open(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        flags: OpenFlags,
    ) -> Result<Location> {
        self.open_file(who, base, path, flags).map(|(at, ..)| at)
    }

    /// As [`Vfs::open`], with the kind of what it opened, and the
    /// [`Writer`] of a file that `flags` open to write or to cut, which the
    /// handle that writes keeps: the open fails with [`Error::TextBusy`]
    /// while programs share the file's pages ([`crate::writes`]), before
    /// it cuts anything.
    pub fn open_file(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        flags: OpenFlags,
    ) -> Result<(Location, Kind, Option<Writer>)> {
        let mut made = false;
        let (at, kind) = if let Some(access) = flags.create {
            // The path again with the link's target for its last name,
            // once a link stood there.
            let mut owned: Option<KVec<u8>> = None;
            let mut links = 0;
            let mut looks = 0;
            loop {
                let text = match &owned {
                    Some(bytes) => core::str::from_utf8(bytes).map_err(|_| Error::BadName)?,
                    None => path,
                };
                // A name an open makes has no `/` after it, in the path or
                // in a link's target. Linux fails such a path with EISDIR
                // before it looks the name up, whether or not it exists.
                if path::ends_in_slash(text) {
                    return Err(Error::IsDirectory);
                }
                // `.` and `..` are a directory, which an open neither makes
                // nor cuts, if the walk finds one there.
                if path::ends_in_dot(text) {
                    self.resolve(who, base, text)?;
                    return Err(Error::IsDirectory);
                }
                let (dir, name) = self.resolve_parent(who, base, text)?;
                match dir.node.lookup(name) {
                    Ok(_) if flags.exclusive => return Err(Error::Exists),
                    Ok(node) if node.kind() != Kind::Symlink => {
                        break (self.cross(dir.beneath(node)), None);
                    }
                    Ok(node) => {
                        links += 1;
                        if flags.no_follow || links > MAX_LINKS {
                            return Err(Error::Loop);
                        }
                        let target = crate::link_target(&*node)?;
                        if target.first() == Some(&b'/') && who.absolute_links_leave {
                            return Err(Error::Outside);
                        }
                        owned = Some(replace_last(text, &target)?);
                    }
                    Err(Error::NotFound) => {
                        dir.writable()?;
                        who.check(&*dir.node, want::WRITE | want::EXECUTE)?;
                        let made_as = made_with(who, &dir, access, Kind::File)?;
                        let node = match dir.node.create(name, Kind::File, made_as.access) {
                            // Another open made it since the look, and the
                            // next look finds it.
                            Err(Error::Exists) if !flags.exclusive && looks < MAX_LOOKS => {
                                looks += 1;
                                continue;
                            }
                            made => made?,
                        };
                        made_as.finish(&*dir.node, name, &node)?;
                        made = true;
                        break (dir.beneath(node), Some(Kind::File));
                    }
                    Err(err) => return Err(err),
                }
            }
        } else {
            self.resolve_kind(who, base, path, !flags.no_follow)?
        };
        let kind = kind.unwrap_or_else(|| at.node.kind());
        if kind == Kind::Symlink {
            return Err(Error::Loop);
        }
        // Open neither makes nor cuts a directory, as POSIX has it.
        if kind == Kind::Directory && (flags.create.is_some() || flags.truncate) {
            return Err(Error::IsDirectory);
        }
        if flags.directory && kind != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        // A device a record shows opens as on a `nodev` mount: containers
        // get theirs bound in from outside (ADR 0632).
        if who.inside.is_some()
            && let Some(record) = at.node.owner_record()
            && matches!(record.kind, Some(Kind::BlockDevice | Kind::CharDevice))
        {
            return Err(Error::Denied);
        }
        // A directory is listed and changed through, each checked then.
        let asked = flags.want | if flags.truncate { want::WRITE } else { 0 };
        if !made && kind != Kind::Directory && asked != 0 {
            who.check_as(&*at.node, kind, asked)?;
        }
        if flags.truncate && kind == Kind::File {
            at.writable()?;
        }
        // A socket's name is connected through, never opened, on every
        // filesystem, as on Linux (ENXIO).
        if kind == Kind::Socket {
            return Err(Error::NoDevice);
        }
        // An open that asks for nothing names a file or a directory, whose
        // every later use has a check of its own. What an open alone does
        // something to, as it takes an end of a pipe or a terminal's side,
        // it does not get unasked (ADR 1346).
        if asked == 0 && !matches!(kind, Kind::File | Kind::Directory) {
            return Err(Error::Denied);
        }
        // Its filesystem's say before it is cut, which a refusal leaves
        // as it was.
        let quiet = asked == 0 || at.mount.quiet_opens();
        let opened = if quiet { None } else { at.node.open(asked)? };
        if let (Some(node), Some(inside)) = (&opened, &who.inside)
            && node.made_by_open()
            && !inside.is_maker()
        {
            let record = inside.made(&*at.node, kind, node.access().mode);
            owners::write_made(&**node, &record)?;
        }
        // The writer before the cut, which it refuses while programs
        // share the file's pages.
        let writer = if kind == Kind::File && asked & want::WRITE != 0 {
            Writer::of(&at.node)?
        } else {
            None
        };
        if flags.truncate && kind == Kind::File {
            at.contents_change(who.inside.is_some())?;
            at.node.set_size(0)?;
        }
        let node = opened.unwrap_or(at.node);
        Ok((Location { mount: at.mount, node, bars: at.bars }, kind, writer))
    }

    /// Makes a symbolic link `path` beneath `base` that points to
    /// `target`: any text of at most [`PATH_MAX`] bytes but the empty one,
    /// which is not looked at until the link is followed. It belongs to
    /// `access`'s owner and group, and its mode is 0777.
    pub fn make_link(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        target: &str,
        access: Access,
    ) -> Result<()> {
        if target.is_empty() || target.contains('\0') {
            return Err(Error::BadName);
        }
        if target.len() > PATH_MAX {
            return Err(Error::NameTooLong);
        }
        let (dir, name) = self.resolve_new(who, base, path)?;
        // In Linux's order of errors, so `mkdir -p` passes what is there.
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        new_name_takes_no_slash(path)?;
        dir.writable()?;
        may_change(who, &dir)?;
        let made = made_with(who, &dir, Access { mode: 0o777, ..access }, Kind::Symlink)?;
        let node = dir.node.make_link(name, target, made.access)?;
        made.finish(&*dir.node, name, &node)
    }

    /// Makes `to` beneath `to_base` another name of the file `path`
    /// beneath `base` ([`crate::Node::link`]): of the link itself when it
    /// is a symbolic link, unless `follow`, as `linkat` has it. Each side
    /// is resolved for its own name, `who` and `to_who`, as each directory
    /// capability acts for its own; `who` must own the file or may read
    /// and write it, as Linux's `fs.protected_hardlinks` has it, and
    /// `to_who` change the directory the new name goes in. A file reached
    /// through a place that is read-only gets no other name, and a socket's
    /// name none that reaches it where it did not.
    #[allow(clippy::too_many_arguments)]
    pub fn link(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        to_who: &Who,
        to_base: &Location,
        to: &str,
        follow: bool,
    ) -> Result<()> {
        let from = self.resolve_as(who, base, path, follow)?;
        let (dir, name) = self.resolve_new(to_who, to_base, to)?;
        // In Linux's order of errors.
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        new_name_takes_no_slash(to)?;
        dir.writable()?;
        // A place attached for reading alone is a mount of its own on Linux.
        // Here it may be of the new name's mount, and a second name would
        // then write what this one only reads (ADR 1214).
        if !MountRef::ptr_eq(&from.mount, &dir.mount) || from.read_only() {
            return Err(Error::CrossMount);
        }
        if from.keeps_from(&dir, &*from.node) {
            return Err(Error::CrossMount);
        }
        may_change(to_who, &dir)?;
        if from.node.kind() == Kind::Directory {
            return Err(Error::IsDirectory);
        }
        if !who.bypass {
            let access = from.node.access();
            let usable = from.node.kind() == Kind::File
                && who.check(&*from.node, want::READ | want::WRITE).is_ok();
            if !who.owns(access) && !usable {
                return Err(Error::NotPermitted);
            }
        }
        if let Some(inside) = &who.inside {
            inside.may_link(&*from.node)?;
        }
        dir.node.link(name, &from.node)
    }

    /// Makes `path` beneath `base` a node of `kind` that stands for
    /// device number `device` ([`crate::Node::make_node`]), with `access`.
    pub fn make_node(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        kind: Kind,
        device: u64,
        access: Access,
    ) -> Result<()> {
        let (dir, name) = self.resolve_new(who, base, path)?;
        // In Linux's order of errors, so `mkdir -p` passes what is there.
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        new_name_takes_no_slash(path)?;
        dir.writable()?;
        may_change(who, &dir)?;
        let made = made_with(who, &dir, access, kind)?;
        let node = dir.node.make_node(name, kind, device, made.access)?;
        made.finish(&*dir.node, name, &node)
    }

    /// Makes a socket's name `path` beneath `base`, which holds `binding`
    /// ([`crate::Node::make_socket`]), with `access`.
    pub fn make_socket(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        binding: crate::SocketBinding,
        access: Access,
    ) -> Result<()> {
        let (dir, name) = self.resolve_new(who, base, path)?;
        // In Linux's order of errors, so `mkdir -p` passes what is there.
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        new_name_takes_no_slash(path)?;
        dir.writable()?;
        may_change(who, &dir)?;
        let made = made_with(who, &dir, access, Kind::Socket)?;
        let node = dir.node.make_socket(name, binding, made.access)?;
        made.finish(&*dir.node, name, &node)
    }

    /// Reads where the symbolic link `path` beneath `base` points into
    /// `out`; returns the target's length, more than `out` holds when it
    /// was cut short.
    pub fn read_link(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        out: &mut dyn crate::Out,
    ) -> Result<usize> {
        self.resolve_link(who, base, path)?.node.read_link(out)
    }

    /// Writes where `path` beneath `base` leads into `out`: the names
    /// from `base` that the walk took, every symbolic link followed and
    /// `.` and `..` worked out, joined by `/` (`.` for `base` itself), as
    /// realpath(3) wants. Returns its length, which is more than `out`
    /// holds if it was cut short.
    pub fn real_path(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        out: &mut dyn crate::Out,
    ) -> Result<usize> {
        self.real_path_of(who, base, path, true, out)
    }

    /// [`Vfs::real_path`], leaving the last name as it is when it is a
    /// symbolic link and `follow` is not set (unless a `/` follows it): the
    /// path Linux's lookup of a name for `umount2` with `UMOUNT_NOFOLLOW`
    /// takes.
    pub fn real_path_of(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        follow: bool,
        out: &mut dyn crate::Out,
    ) -> Result<usize> {
        self.walk(who, base, path, follow, |chain, names| put_real_path(chain, names, out))
    }

    /// [`Vfs::real_path`] for `who` to go into the directory `path` leads
    /// to, as chdir(2) does: it must be a directory (`NotDirectory`) that
    /// `who` may search (`Denied`), as stat(2) and access(2) with X_OK
    /// would find, in that order. One walk does what took three.
    pub fn enter(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        out: &mut dyn crate::Out,
    ) -> Result<usize> {
        self.walk(who, base, path, true, |chain, names| {
            let (at, _) = chain.last().ok_or(Error::Outside)?;
            if at.node.kind() != Kind::Directory {
                return Err(Error::NotDirectory);
            }
            who.check(&*at.node, want::EXECUTE)?;
            put_real_path(chain, names, out)
        })
    }

    /// Makes the directory `path` beneath `base`, with `access`.
    pub fn make_directory(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        access: Access,
    ) -> Result<()> {
        let (dir, name) = self.resolve_new(who, base, path)?;
        // In Linux's order of errors, so `mkdir -p` passes what is there,
        // a place attached to a view among them.
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        dir.writable()?;
        may_change(who, &dir)?;
        let made = made_with(who, &dir, access, Kind::Directory)?;
        let node = dir.node.create(name, Kind::Directory, made.access)?;
        made.finish(&*dir.node, name, &node)
    }

    /// Removes the file or empty directory `path` beneath `base`.
    pub fn remove(&self, who: &Who, base: &Location, path: &str) -> Result<()> {
        let (dir, name) = self.resolve_parent(who, base, path)?;
        dir.writable()?;
        let node = dir.node.lookup(name)?;
        slash_is_a_directory(path, &*node)?;
        may_remove(who, &dir, &*node)?;
        let mounted = self.mounted_on(&dir.mount, &node).is_some();
        // Let go of it first: held here, a file no one has open would look
        // open to its filesystem, which keeps an open file past its last
        // name rather than freeing it.
        drop(node);
        if mounted {
            return Err(Error::InUse);
        }
        dir.node.remove(name)
    }

    /// Makes `path` beneath `base` a new, empty subvolume
    /// ([`crate::Node::make_subvolume`]), whose top directory is `who`'s,
    /// mode 0755, as Linux makes it, and as a directory made there would
    /// be: its group the directory's if that sets its group, its mode less
    /// the mask, and the record of an owner inside a user map. It goes
    /// again if it cannot be given them.
    pub fn make_subvolume(&self, who: &Who, base: &Location, path: &str) -> Result<()> {
        let (dir, name) = self.resolve_new(who, base, path)?;
        dir.writable()?;
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        may_change(who, &dir)?;
        let wanted = Access { owner: who.user, group: who.group, mode: 0o755 };
        let made = made_with(who, &dir, wanted, Kind::Directory)?;
        dir.node.make_subvolume(name)?;
        let change = crate::AccessChange {
            owner: Some(made.access.owner),
            group: Some(made.access.group),
            mode: Some(made.access.mode),
            drop_set_ids: false,
        };
        let top = dir.node.lookup(name)?;
        let given = top.set_access(&change).and_then(|()| made.finish(&*dir.node, name, &top));
        if given.is_err() {
            // A subvolume in use is not removed.
            drop(top);
            let _ = dir.node.remove_subvolume(name);
        }
        given
    }

    /// Makes `to` beneath `to_base` a snapshot of the subvolume whose top
    /// `source` beneath `base` is, read-only if `read_only`
    /// ([`crate::Node::snapshot`]). `who` must own `source`, as on Linux,
    /// and `to_who` change the directory the snapshot goes in.
    #[allow(clippy::too_many_arguments)]
    pub fn snapshot(
        &self,
        who: &Who,
        base: &Location,
        source: &str,
        to_who: &Who,
        to_base: &Location,
        to: &str,
        read_only: bool,
    ) -> Result<()> {
        let from = self.resolve(who, base, source)?;
        let (dir, name) = self.resolve_new(to_who, to_base, to)?;
        if dir.node.lookup(name).is_ok() {
            return Err(Error::Exists);
        }
        dir.writable()?;
        may_change(to_who, &dir)?;
        if !who.owns(from.node.access()) {
            return Err(Error::NotPermitted);
        }
        // The top of a directory with only some names would take the
        // rest with it (ADR 0473).
        if crate::named::is_named(&*from.node) {
            return Err(Error::NotPermitted);
        }
        // On one filesystem, through whichever mounts of it, as Linux has
        // it: the filesystem checks.
        dir.node.snapshot(name, &from.node, read_only)
    }

    /// Compares the subvolume whose top `path` beneath `base` is with the
    /// one whose top `parent` is, or with nothing, as [`Node::compare`]
    /// does (ADR 0462). The items hold every file's names, owner and data,
    /// so `who` must pass the second gate, as Linux's `btrfs send` needs
    /// `CAP_SYS_ADMIN`.
    pub fn compare(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        parent: Option<&Location>,
        range: &TreeRange,
        each: &mut dyn FnMut(&TreeItem<'_>) -> bool,
    ) -> Result<bool> {
        if !who.bypass {
            return Err(Error::NotPermitted);
        }
        let at = self.resolve(who, base, path)?;
        if parent.is_some_and(|parent| crate::named::is_named(&*parent.node)) {
            return Err(Error::NotPermitted);
        }
        at.node.compare(parent.map(|parent| &parent.node), range, each)
    }

    /// Marks the subvolume whose top directory is `path` beneath `base`
    /// received, as [`Node::mark_received`] does (ADR 0462); `who` must
    /// own it, as Linux's `BTRFS_IOC_SET_RECEIVED_SUBVOL` asks.
    pub fn mark_received(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        uuid: &[u8; 16],
        sent_transaction: u64,
        sent: u64,
    ) -> Result<()> {
        let at = self.resolve(who, base, path)?;
        at.writable()?;
        if !who.owns(at.node.access()) {
            return Err(Error::NotPermitted);
        }
        at.node.mark_received(uuid, sent_transaction, sent)
    }

    /// Removes the subvolume `path` beneath `base`, with everything in it
    /// ([`crate::Node::remove_subvolume`]). `who` must be able to remove
    /// it from its directory, and to write and search it, as Linux's
    /// `user_subvol_rm_allowed` has it.
    pub fn remove_subvolume(&self, who: &Who, base: &Location, path: &str) -> Result<()> {
        let (dir, name) = self.resolve_parent(who, base, path)?;
        dir.writable()?;
        let node = dir.node.lookup(name)?;
        slash_is_a_directory(path, &*node)?;
        may_remove(who, &dir, &*node)?;
        who.check(&*node, want::WRITE | want::EXECUTE)?;
        let mounted = self.mounted_on(&dir.mount, &node).is_some();
        // Let go of it first: held here, the subvolume would be in use.
        drop(node);
        if mounted {
            return Err(Error::InUse);
        }
        dir.node.remove_subvolume(name)
    }

    /// Moves `from` beneath `base` to `to` beneath `to_base`, on one
    /// filesystem, each side resolved for its own name. `who` must be able
    /// to remove it from its directory, and to write a directory it moves
    /// to another, for its `..`, and `to_who` to remove what it replaces
    /// from the other, or to change it, as on Linux.
    pub fn rename(
        &self,
        who: &Who,
        base: &Location,
        from: &str,
        to_who: &Who,
        to_base: &Location,
        to: &str,
    ) -> Result<()> {
        self.move_name((who, base, from), (to_who, to_base, to), true)
    }

    /// As [`Vfs::rename`], but `to` must not be there: one that is fails
    /// with [`Error::Exists`], a name made while this runs too (ADR 1236).
    pub fn rename_new(
        &self,
        who: &Who,
        base: &Location,
        from: &str,
        to_who: &Who,
        to_base: &Location,
        to: &str,
    ) -> Result<()> {
        self.move_name((who, base, from), (to_who, to_base, to), false)
    }

    /// Moves the name of the first side to the second's, each a path with
    /// whom it is resolved for and beneath what.
    fn move_name(
        &self,
        (who, base, from): (&Who, &Location, &str),
        (to_who, to_base, to): (&Who, &Location, &str),
        replace: bool,
    ) -> Result<()> {
        let (source, from_name) = self.resolve_parent(who, base, from)?;
        let (target, to_name) = if replace {
            self.resolve_parent(to_who, to_base, to)?
        } else {
            self.resolve_new(to_who, to_base, to)?
        };
        if !MountRef::ptr_eq(&source.mount, &target.mount) {
            return Err(Error::CrossMount);
        }
        // A view's places have rights of their own on one filesystem, so each
        // side is asked (ADR 1214).
        source.writable()?;
        target.writable()?;
        let moving = source.node.lookup(from_name)?;
        let replaced = target.node.lookup(to_name).ok();
        // Before any other reason not to, as on Linux. The same file is
        // the filesystem's to tell: another name of it is in the way, its
        // own in another case is not.
        if !replace && replaced.as_ref().is_some_and(|there| address(there) != address(&moving)) {
            return Err(Error::Exists);
        }
        // A `/` after either name is a directory's: only a directory
        // moves with one, as on Linux.
        slash_is_a_directory(from, &*moving)?;
        slash_is_a_directory(to, &*moving)?;
        // As if the places were mounts of their own, which programs know
        // from Linux: they copy then (ADR 1482).
        if source.keeps_from(&target, &*moving) {
            return Err(Error::CrossMount);
        }
        if self.mounted_on(&source.mount, &moving).is_some() {
            return Err(Error::InUse);
        }
        if let Some(replaced) = &replaced
            && self.mounted_on(&target.mount, replaced).is_some()
        {
            return Err(Error::InUse);
        }
        if !(who.bypass && to_who.bypass) {
            may_remove(who, &source, &*moving)?;
            match &replaced {
                Some(replaced) => may_remove(to_who, &target, &**replaced)?,
                None => may_change(to_who, &target)?,
            }
            if moving.kind() == Kind::Directory && address(&source.node) != address(&target.node) {
                who.check(&*moving, want::WRITE)?;
            }
        }
        drop((moving, replaced));
        // A directory with only some names: `to_name` must be one, and its
        // filesystem gets the directory itself (ADR 0473).
        let to_dir = crate::named::unwrap_dir(&*target.node, to_name)?;
        source.node.move_entry(from_name, to_dir, to_name, replace)
    }

    /// What `path` beneath `base` is.
    pub fn stat(&self, who: &Who, base: &Location, path: &str) -> Result<Stat> {
        self.look_at(who, base, path, true, |_, node| node.stat())
    }

    /// What `path` beneath `base` is, the link itself if it is a symbolic
    /// link.
    pub fn stat_link(&self, who: &Who, base: &Location, path: &str) -> Result<Stat> {
        self.look_at(who, base, path, false, |_, node| node.stat())
    }

    /// Lists the directory at `at` from `cursor`, which `who` must be able
    /// to read, up to `end`, where [`Vfs::list_end`] said that it ends when
    /// the listing began.
    pub fn list(
        &self,
        who: &Who,
        at: &Location,
        cursor: u64,
        end: u64,
        f: ListFn<'_>,
    ) -> Result<()> {
        if let Some(below) = crate::view::under(&at.mount, &at.node) {
            return crate::view::list_over(who, at, &below, (cursor, end), f);
        }
        who.check(&*at.node, want::READ)?;
        at.node.list(cursor, &mut |after, name, kind| after <= end && f(after, name, kind))
    }

    /// Where a listing of the directory at `at` that begins now ends: the
    /// names added to it later are not in it.
    pub fn list_end(&self, at: &Location) -> Result<u64> {
        match crate::view::under(&at.mount, &at.node) {
            Some(below) => below.node.list_end(),
            None => at.node.list_end(),
        }
    }

    /// Mounts `fs` on the directory `path` beneath `base`.
    pub fn mount(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        fs: FsRef,
        source: &str,
        read_only: bool,
    ) -> Result<MountRef> {
        let root = fs.root();
        self.mount_at(who, base, path, fs, root, source, read_only)
    }

    /// Mounts the directory `from` on the directory `path` beneath `base`,
    /// as Linux's bind mounts do: the same files, from another place. The
    /// mount is read-only if `read_only`, or if `from`'s is.
    pub fn bind(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        from: &Location,
        read_only: bool,
    ) -> Result<MountRef> {
        if from.node.kind() != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        // A mount bars no sockets, which one of a place that does would
        // reach.
        if from.in_view() || from.bars.has(Bars::SOCKETS) {
            return Err(Error::NotSupported);
        }
        let read_only = read_only || from.read_only();
        let (fs, root) = (from.mount.fs.clone(), from.node.clone());
        let mount = self.mount_at(who, base, path, fs, root, from.mount.source(), read_only)?;
        if from.mount.lost.load(Ordering::Acquire) {
            mount.lost.store(true, Ordering::Release);
        }
        Ok(mount)
    }

    /// Mounts `fs`, its directory `root` at the top, on the directory
    /// `path` beneath `base`.
    #[allow(clippy::too_many_arguments)]
    fn mount_at(
        &self,
        who: &Who,
        base: &Location,
        path: &str,
        fs: FsRef,
        root: NodeRef,
        source: &str,
        read_only: bool,
    ) -> Result<MountRef> {
        // A view's places are the tree's, which a view does not change.
        if base.in_view() {
            return Err(Error::NotSupported);
        }
        let (at, where_) = self.walk(who, base, path, true, |chain, names| {
            let at = chain.last().map(|(at, _)| at.clone()).ok_or(Error::Outside)?;
            let mut where_ = mem::vec();
            prefix_of(base, &mut where_)?;
            for (_, name) in &chain[1..] {
                if !where_.is_empty() {
                    mem::push(&mut where_, b'/')?;
                }
                mem::extend(&mut where_, &names[name.clone()])?;
            }
            Ok((at, where_))
        })?;
        if at.node.kind() != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        let mount = MountRef::new(mem::arc(Mount {
            id: crate::next_id(),
            light_drops: fs.light_drops(),
            quiet_opens: fs.quiet_opens(),
            fs,
            root,
            on: Some((at.mount.clone(), at.node.clone())),
            read_only,
            path: where_,
            detached: false,
            source: mem::copy(source.as_bytes())?,
            lost: AtomicBool::new(false),
            covered: [const { AtomicU64::new(0) }; FILTER_WORDS],
            view: None,
            count: CpuCount::new(),
        })?);
        let mut mounts = self.mounts.lock();
        // `at` is what is on top already, so a second mount on the same
        // directory stacks on the first, as on Linux; nothing is ever
        // mounted twice on one node.
        let taken = mounts.iter().any(|m| {
            m.on.as_ref().is_some_and(|(on, covered)| {
                MountRef::ptr_eq(on, &at.mount) && address(covered) == address(&at.node)
            })
        });
        if taken {
            return Err(Error::InUse);
        }
        mounts.try_reserve(1).map_err(|_| Error::NoMemory)?;
        self.add_filesystem(&mount.fs)?;
        // The bit first: a walk that sees it clear has not seen the mount
        // either, and one that sees it set looks in the table.
        let (word, bit) = filter_bit(address(&at.node));
        at.mount.covered[word].fetch_or(bit, Ordering::Release);
        // In the tree: counted on each CPU from now on.
        MountRef::count_on_cpus(&mount);
        let _ = mounts.push_within_capacity(mount.clone());
        Ok(mount)
    }

    /// Marks each mount from a device `gone` says is gone as lost: its
    /// disk is, and nothing it holds can be written any more, so a sync
    /// that fails no longer keeps it mounted ([`Vfs::unmount`]), as
    /// Linux's umount does not keep a filesystem whose disk was pulled
    /// out. Returns how many there were.
    pub fn lose(&self, gone: impl Fn(&str) -> bool) -> usize {
        let mounts = self.mounts.lock();
        Self::lose_in(&mounts, gone)
    }

    /// [`Vfs::lose`], without waiting for the mount table: `None` while
    /// another holds it, as an unmount does while it syncs what it
    /// unmounts. For a disk's driver whose thread serves the disks the
    /// sync may be waiting for, and so must not wait for the sync (ADR
    /// 0430).
    pub fn try_lose(&self, gone: impl Fn(&str) -> bool) -> Option<usize> {
        let mounts = self.mounts.try_lock()?;
        Some(Self::lose_in(&mounts, gone))
    }

    /// Marks each of `mounts` that `gone` says is from a device gone as
    /// lost; returns how many there were.
    fn lose_in(mounts: &[MountRef], gone: impl Fn(&str) -> bool) -> usize {
        let mut lost = 0;
        for mount in mounts.iter().filter(|m| gone(m.source())) {
            mount.lost.store(true, Ordering::Release);
            lost += 1;
        }
        lost
    }

    /// Syncs `mount` before it is unmounted: a lost one ([`Vfs::lose`])
    /// is unmounted whether or not what it held could be written.
    fn sync_before_unmount(mount: &Mount) -> Result<()> {
        match mount.fs.sync() {
            Err(_) if mount.lost.load(Ordering::Acquire) => Ok(()),
            done => done,
        }
    }

    /// Unmounts the filesystem whose root `path` beneath `base` is, after
    /// syncing it. Fails with [`Error::InUse`] while anything is mounted
    /// on it or any handle holds a place on it, and with the sync's error
    /// if it fails. A mount whose disk is gone ([`Vfs::lose`]) leaves the
    /// tree in spite of its handles and of the sync: its name is free, and
    /// the last handle to go drops the filesystem (ADR 1263).
    pub fn unmount(&self, who: &Who, base: &Location, path: &str) -> Result<()> {
        if base.in_view() {
            return Err(Error::NotSupported);
        }
        let at = self.resolve(who, base, path)?;
        if at.mount.on.is_none() || address(&at.node) != address(&at.mount.root) {
            return Err(Error::NotFound);
        }
        let mount = at.mount.clone();
        drop(at);
        let mut mounts = self.mounts.lock();
        if mounts.iter().any(|m| m.is_on(&mount)) {
            return Err(Error::InUse);
        }
        // Its references, exactly: none can be made from the table while
        // its lock is held, and once the counting on the CPUs is paused
        // and every clone and drop that began before has ended, each one
        // counts where `references` adds them up.
        MountRef::pause(&mount);
        rcu::synchronize();
        // The table and `mount` hold it; anything more is a handle.
        if MountRef::references(&mount) > 2 && !mount.lost.load(Ordering::Acquire) {
            MountRef::resume(&mount);
            return Err(Error::InUse);
        }
        if let Err(err) = Self::sync_before_unmount(&mount) {
            MountRef::resume(&mount);
            return Err(err);
        }
        mounts.retain(|m| !MountRef::ptr_eq(m, &mount));
        self.forget_filesystems(&mounts);
        MountRef::stop(&mount);
        if let Some((on, _)) = &mount.on {
            refilter(&mounts, on);
        }
        Ok(())
    }

    /// Unmounts the filesystem whose root `path` beneath `base` is and
    /// every filesystem mounted beneath it, after syncing each: what the
    /// kernel's fuzz test does with the tree it let programs mount things
    /// in, once they have gone. Fails with [`Error::InUse`], unmounting
    /// none, while any handle holds a place on one of them.
    pub fn unmount_tree(&self, who: &Who, base: &Location, path: &str) -> Result<()> {
        if base.in_view() {
            return Err(Error::NotSupported);
        }
        let at = self.resolve(who, base, path)?;
        if at.mount.on.is_none() || address(&at.node) != address(&at.mount.root) {
            return Err(Error::NotFound);
        }
        let top = at.mount.clone();
        drop(at);
        let mut mounts = self.mounts.lock();
        let beneath = |mount: &MountRef| {
            let mut at = mount;
            loop {
                if MountRef::ptr_eq(at, &top) {
                    return true;
                }
                match &at.on {
                    Some((on, _)) => at = on,
                    None => return false,
                }
            }
        };
        let mut doomed = mem::vec_with_capacity(mounts.len())?;
        for mount in mounts.iter().filter(|m| beneath(m)) {
            let _ = doomed.push_within_capacity(mount.clone());
        }
        // Their references, exactly, as `unmount` counts them: one grace
        // period for all.
        for mount in &doomed {
            MountRef::pause(mount);
        }
        rcu::synchronize();
        let resume = || {
            for mount in &doomed {
                MountRef::resume(mount);
            }
        };
        // Each is held by the table, by `doomed`, by every mount on it,
        // and `top` by `top` too; anything more is a handle.
        for mount in &doomed {
            let on_it = doomed.iter().filter(|m| m.is_on(mount)).count();
            let expected = 2 + on_it + usize::from(MountRef::ptr_eq(mount, &top));
            if MountRef::references(mount) > expected {
                resume();
                return Err(Error::InUse);
            }
        }
        for mount in &doomed {
            if let Err(err) = Self::sync_before_unmount(mount) {
                resume();
                return Err(err);
            }
        }
        mounts.retain(|m| !doomed.iter().any(|d| MountRef::ptr_eq(m, d)));
        self.forget_filesystems(&mounts);
        for mount in &doomed {
            MountRef::stop(mount);
        }
        if let Some((on, _)) = &top.on {
            refilter(&mounts, on);
        }
        Ok(())
    }

    /// Calls `f` with every mount, the root first.
    pub fn mounts(&self, mut f: impl FnMut(&Mount)) {
        let mounts = self.mounts.lock();
        for mount in mounts.iter() {
            f(mount);
        }
    }

    /// [`Vfs::mounts`], without waiting for the mount table: `None`, and
    /// `f` not called, while another holds it ([`Vfs::try_lose`]).
    pub fn try_mounts(&self, mut f: impl FnMut(&Mount)) -> Option<()> {
        let mounts = self.mounts.try_lock()?;
        for mount in mounts.iter() {
            f(mount);
        }
        Some(())
    }

    /// Syncs every filesystem with changes, as the machine powers off;
    /// returns the first error.
    pub fn sync_all(&self) -> Result<()> {
        self.sync_where(has_changes)
    }

    /// Syncs what a program's *sync* of directory `dir` asks for
    /// (radix-files(7)): every filesystem with changes, for the tree's
    /// root, as sync(2) from a program whose root it is means them all;
    /// those a view shows, for a view's directory ([`Vfs::sync_view`]);
    /// `dir`'s own filesystem otherwise, as syncfs(2) on Linux. Returns the
    /// first error.
    pub fn sync_at(&self, dir: &Location) -> Result<()> {
        if dir.in_view() {
            self.sync_view(dir)
        } else if dir.mount_path().is_some_and(<[u8]>::is_empty) {
            self.sync_all()
        } else {
            dir.mount.fs.sync()
        }
    }

    /// Syncs every filesystem whose changes are due
    /// ([`crate::FileSystem::is_due`]), as the writeback thread does every few
    /// seconds; returns the first error.
    pub fn sync_due(&self) -> Result<()> {
        self.sync_where(|fs| fs.is_due())
    }

    fn sync_where(&self, wanted: impl Fn(&FsRef) -> bool) -> Result<()> {
        let mut first = Ok(());
        for fs in &self.of_mounts()? {
            if wanted(fs)
                && let Err(err) = fs.sync()
                && first.is_ok()
            {
                first = Err(err);
            }
        }
        first
    }

    /// Drops pages that filesystems can read again, as many as are `wanted`.
    pub fn shrink(&self, wanted: &mut Wanted) {
        for at in 0.. {
            if wanted.left() == 0 {
                break;
            }
            let Some(fs) = self.filesystems.lock().get(at).cloned() else { break };
            fs.shrink(wanted);
        }
    }

    /// The filesystems a program sees through the `places` of the tree: each
    /// place's own, and those mounted within one, directly or on another
    /// that is. One is named more than once if several places show it.
    pub(crate) fn shown_through(&self, places: &[Location]) -> Result<KVec<FsRef>> {
        /// Where `fs`, or what it is mounted within, is mounted on the mount
        /// of the place numbered `place`: `path`, from that mount's top, led
        /// to the directory at address `covered` then.
        struct Spot {
            fs: FsRef,
            place: usize,
            path: KVec<u8>,
            covered: usize,
        }
        let mut spots = mem::vec();
        {
            let mounts = self.mounts.lock();
            for mount in mounts.iter() {
                let mut at = mount;
                while let Some((on, covered)) = &at.on {
                    if let Some(place) = places.iter().position(|p| MountRef::ptr_eq(&p.mount, on))
                    {
                        let path = at.path.strip_prefix(&on.path[..]).unwrap_or(&at.path);
                        let path = mem::copy(path)?;
                        let (fs, covered) = (mount.fs.clone(), address(covered));
                        mem::push(&mut spots, Spot { fs, place, path, covered })?;
                    }
                    at = on;
                }
            }
        }
        let mut shown = mem::vec_with_capacity(places.len() + spots.len())?;
        for place in places {
            let _ = shown.push_within_capacity(place.mount.fs.clone());
        }
        // Without the table's lock, as finding a name may read the disk.
        for Spot { fs, place, path, covered } in spots {
            let on = &places[place].mount;
            if is_within(on, &path, covered, places) {
                let _ = shown.push_within_capacity(fs);
            }
        }
        Ok(shown)
    }

    /// Adds `fs` to the filesystems that [`Vfs::shrink`] looks in, unless it
    /// is one of them. The caller holds the mounts.
    fn add_filesystem(&self, fs: &FsRef) -> Result<()> {
        let count = self.filesystems.lock().len();
        let mut more = mem::vec_with_capacity(count + 1)?;
        let mut filesystems = self.filesystems.lock();
        if !filesystems.iter().any(|other| is_same(other, fs)) {
            for fs in filesystems.iter().chain([fs]) {
                let _ = more.push_within_capacity(fs.clone());
            }
            core::mem::swap(&mut *filesystems, &mut more);
        }
        Ok(())
    }

    /// Takes out what [`Vfs::add_filesystem`] put in for a mount that is no
    /// longer one of `mounts`. The caller holds them, and the mount, whose
    /// filesystem so does not end here.
    fn forget_filesystems(&self, mounts: &[MountRef]) {
        self.filesystems.lock().retain(|fs| mounts.iter().any(|mount| is_same(&mount.fs, fs)));
    }

    /// The filesystem of each mount, copied out of the table so that syncing
    /// does not hold it.
    fn of_mounts(&self) -> Result<KVec<FsRef>> {
        let mounts = self.mounts.lock();
        let mut out = mem::vec_with_capacity(mounts.len())?;
        for mount in mounts.iter() {
            let _ = out.push_within_capacity(mount.fs.clone());
        }
        Ok(out)
    }
}

/// Whether `fs` has changes that its disk may lack: some that wait, or, asked
/// second, some that another sync has taken and is writing.
pub(crate) fn has_changes(fs: &FsRef) -> bool {
    fs.is_dirty() || fs.is_syncing()
}

/// Whether `one` and `other` are the same filesystem.
pub(crate) fn is_same(one: &FsRef, other: &FsRef) -> bool {
    core::ptr::addr_eq(KArc::as_ptr(one), KArc::as_ptr(other))
}

impl Drop for Vfs {
    /// Takes the mounts still in the tree out of counting on the CPUs, as
    /// an unmount does, so that the last reference to each frees it: for
    /// a tree dropped with mounts in it, as the tests drop theirs.
    fn drop(&mut self) {
        let mounts = self.mounts.get_mut();
        for mount in mounts.iter() {
            MountRef::pause(mount);
        }
        rcu::synchronize();
        for mount in mounts.iter() {
            MountRef::stop(mount);
        }
    }
}

/// Puts what of `bytes` fits in `out` at `at`.
/// Writes the names a walk took from its base, `chain` past its first
/// step, into `out`, joined by `/` (`.` for the base itself); returns
/// their length, more than `out` holds when it was cut short.
fn put_real_path(chain: &[Step], names: &[u8], out: &mut dyn crate::Out) -> Result<usize> {
    let steps = &chain[1..];
    if steps.is_empty() {
        put_within(out, 0, b".")?;
        return Ok(1);
    }
    let mut len = 0;
    for (i, (_, name)) in steps.iter().enumerate() {
        if i > 0 {
            put_within(out, len, b"/")?;
            len += 1;
        }
        put_within(out, len, &names[name.clone()])?;
        len += name.len();
    }
    Ok(len)
}

fn put_within(out: &mut dyn crate::Out, at: usize, bytes: &[u8]) -> Result<()> {
    let room = out.len().saturating_sub(at).min(bytes.len());
    if room > 0 { out.put(at, &bytes[..room]) } else { Ok(()) }
}

/// `path` with its last name replaced by `target`, the target of the
/// symbolic link that name is: the directory's path and the target, or
/// the target alone when it starts with `/`.
fn replace_last(path: &str, target: &[u8]) -> Result<KVec<u8>> {
    let dir = match path.trim_end_matches('/').rfind('/') {
        Some(at) if target.first() != Some(&b'/') => &path[..=at],
        _ => "",
    };
    if dir.len() + target.len() > PATH_MAX {
        return Err(Error::NameTooLong);
    }
    let mut out = mem::vec_with_capacity(dir.len() + target.len())?;
    mem::extend(&mut out, dir.as_bytes())?;
    mem::extend(&mut out, target)?;
    Ok(out)
}

/// Whether `path`, from the top of `mount`, leads to one of `places` or
/// through it. One that leads elsewhere by now than to the directory at
/// address `covered`, as a folder on the way was renamed, counts as one that
/// does: one sync too many costs time, one too few loses data.
fn is_within(mount: &MountRef, path: &[u8], covered: usize, places: &[Location]) -> bool {
    let is_place = |node: &NodeRef| {
        places.iter().any(|p| {
            MountRef::ptr_eq(&p.mount, mount) && address(named::whole(&p.node)) == address(node)
        })
    };
    let mut names = path.split(|&byte| byte == b'/').filter(|name| !name.is_empty());
    let mut node = mount.root.clone();
    while !is_place(&node) {
        let Some(name) = names.next() else { return address(&node) != covered };
        match core::str::from_utf8(name).ok().and_then(|name| node.lookup(name).ok()) {
            Some(next) => node = next,
            None => return true,
        }
    }
    true
}

/// Sets `mount`'s filter of mount points from the table, `mounts`, after
/// mounts on it have left: each word is computed whole and then stored, so
/// a walk never sees a bit clear that a mount still in the table needs.
fn refilter(mounts: &[MountRef], mount: &MountRef) {
    let mut words = [0u64; FILTER_WORDS];
    for m in mounts {
        if let Some((on, covered)) = &m.on
            && MountRef::ptr_eq(on, mount)
        {
            let (word, bit) = filter_bit(address(covered));
            words[word] |= bit;
        }
    }
    for (filter, word) in mount.covered.iter().zip(words) {
        filter.store(word, Ordering::Release);
    }
}

/// Puts the path from the root to `base`, when it is known: the root, or
/// the root of a mount.
fn prefix_of(base: &Location, out: &mut KVec<u8>) -> Result<()> {
    if address(&base.node) == address(&base.mount.root) {
        for &byte in &base.mount.path {
            mem::push(out, byte)?;
        }
        Ok(())
    } else {
        for &byte in b"?" {
            mem::push(out, byte)?;
        }
        Ok(())
    }
}

impl fmt::Debug for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Location(mount {}, node {:#x})", self.mount.id, address(&self.node))
    }
}
