// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Views (ADR 0215): directories made of attached places, as the security
//! design's view object.
//!
//! A view is a small tree of directories the kernel makes, on a mount of
//! its own that is in no tree, with places of the tree (directories and
//! files that capabilities hold) attached to some of its names and
//! symbolic links at others, as a private mount namespace of bind mounts
//! is on Linux. A walk crosses onto an attached place as onto a mount's
//! root ([`Vfs::walk`]), so a program whose root is a view sees real paths
//! (`/tmp`, `/system/libraries`) and nothing past them: `..` goes back
//! along the walk, `..` at the view's root stays there, a link's target
//! that starts with `/` starts again at the view's root, and `realpath`
//! gives the names in the view.
//!
//! A view acts for one name, the one of the capability it was made from,
//! and takes only places reached through a capability acting for the same
//! name, so that nothing in it is reached as another user; made with the
//! bypass right, it takes only places reached with it too. A place
//! attached without the write right is read-only in the view, and every
//! place beneath it.
//!
//! A folder of the view may lie over a directory of the tree (ADR 0640),
//! as a container's root lies over its root filesystem: a name the view
//! does not have there is the directory's, new names are made in the
//! directory, and the folder shows the directory's status. The view's own
//! names come first, as mounts lie on top on Linux.
//!
//! Attachments stack, as mounts do (ADR 0639): [`Vfs::attach_over`] puts a
//! place on top of what a name leads to, the walk crosses onto the newest,
//! and [`Vfs::detach`] takes it away, which shows what lay beneath it
//! again, the names of the view that it hid too. Each attachment has its
//! place in the order the view's attachments were made in (`seq`), and may
//! be locked, which no detach undoes, as Linux's MNT_LOCKED mounts are. A
//! path that goes through an attached place turns it into a folder of the
//! view with the place under it, so that something may be attached
//! anywhere. A copy of a view ([`Vfs::copy_view`]) has all of it, each
//! attachment locked when the copy is for another user map than the
//! view's owner.
//!
//! A bind of what a view's folder shows never shows what a locked
//! attachment hides. The attachments beneath a folder that were made after
//! the one it is on (the nearest at or above it) are its subtree, those a
//! later attachment hides included, as Linux keeps hidden mounts as a
//! mount's children. [`Vfs::bind_over`] attaches the folder's place alone
//! and is refused when any attachment in the subtree is locked, whether or
//! not the folder is an attachment's own; [`Vfs::rbind_over`] attaches the
//! place and copies the whole subtree after it, in order, with its locks.
//!
//! [`Vfs::walk`]: crate::mount::Vfs

use core::sync::atomic::{AtomicU64, Ordering};

use radix_sync::{Mutex, MutexGuard};

use crate::mem::{self, KVec};
use crate::mount::{Bars, Location, Mount, MountRef, Vfs, has_changes, is_same};
use crate::named::Named;
use crate::path::{self, Component};
use crate::tmpfs::Tmpfs;
use crate::{Access, Error, FsRef, Kind, ListFn, NodeRef, Result, Who, address, want};

/// The bytes a view's links' targets may take together.
const VIEW_BYTES: u64 = 64 << 10;
/// The directories, attached places and links a view may hold, its root
/// included.
const VIEW_FILES: u64 = 512;
/// The first cursor of a folder's own names when a directory lies under
/// it: the directory's own stay below, as Linux's `d_off` is signed.
const OWN: u64 = 1 << 63;
/// The parent of a node that is in the node a listing began at.
const TOP: usize = usize::MAX;
/// How many times [`Vfs::copy_view`] makes its copy again for a view that
/// changed while it was made.
const COPY_TRIES: usize = 8;

/// How a place is attached to a view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AttachFlags {
    /// Nothing may be written through the place or beneath it, though its
    /// capability may write.
    pub read_only: bool,
    /// No [`Vfs::detach`] takes the place away, and a copy of the view
    /// keeps it locked.
    pub locked: bool,
}

/// A place attached to one of a view's nodes, or put under one of its
/// folders.
#[derive(Clone)]
struct Attached {
    at: Location,
    locked: bool,
    read_only: bool,
    /// Where it is in the order the view's attachments were made in,
    /// counting from 1. 0 for the directory a folder made on the way has
    /// under it because the folder above has one: what is there already,
    /// no attachment of its own.
    seq: u64,
    /// The `seq` of the attachment whose place it is, or is in: its own,
    /// but for such a directory.
    of: u64,
}

impl Attached {
    fn made(at: Location, flags: AttachFlags, seq: u64) -> Attached {
        Attached { at, locked: flags.locked, read_only: flags.read_only, seq, of: seq }
    }

    /// `at`, a directory in this one's place, for a folder made on the way.
    fn derived(&self, at: Location) -> Attached {
        Attached { at, locked: false, read_only: self.read_only, seq: 0, of: self.of }
    }

    /// The place, read-only if it was attached so, with what the capability
    /// it was attached by bars.
    fn place(&self) -> Location {
        Location { bars: self.at.bars | Bars::read_only(self.read_only), ..self.at.clone() }
    }

    fn flags(&self) -> AttachFlags {
        AttachFlags { read_only: self.read_only, locked: self.locked }
    }
}

/// A view's nodes with an attachment on them, or a directory under them.
type Entries = KVec<(NodeRef, Attached)>;

/// What a view attaches, and the name it acts for.
pub struct View {
    /// The id its maker gave it: the kernel's, from the count of its
    /// spaces' ids, which a Linux program whose root it is sees as its
    /// mount namespace's (ADR 0634).
    id: u64,
    /// The id of the user map that owns it: 0 for the machine's. A call
    /// that changes it needs the capability over this map (ADR 0639).
    owner: u64,
    /// The user, group and other groups of the name it acts for.
    user: u32,
    group: u32,
    groups: KVec<u32>,
    /// Whether it was made with the bypass right.
    bypass: bool,
    /// The places attached, each with the view's node it is on, oldest
    /// first: a node's stack is the entries of its address, and a walk
    /// crosses onto the newest. Kept so that the node, whose address finds
    /// it, stays while the view does.
    attached: Mutex<Entries>,
    /// The directories under the view's folders, each with its folder
    /// (ADR 0640). Taken after `attached` when both are.
    unders: Mutex<Entries>,
    /// How many attachments were made: the `seq` of the newest.
    attachments: AtomicU64,
    /// How many times a call that changed the view's nodes or lists
    /// ended, so that a copy made without the locks sees whether it may
    /// keep what it made ([`Vfs::copy_view`]).
    changes: AtomicU64,
}

impl View {
    /// The id its maker gave it.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The id of the user map that owns it.
    pub fn owner(&self) -> u64 {
        self.owner
    }

    /// The place the newest attachment on the view's node at `address_of`
    /// has, if any.
    pub(crate) fn attached(&self, address_of: usize) -> Option<Location> {
        let attached = self.attached.lock();
        attached.iter().rev().find(|(on, _)| address(on) == address_of).map(|(_, a)| a.place())
    }

    /// The directory under the view's folder at `address_of`, if any.
    pub(crate) fn under(&self, address_of: usize) -> Option<Location> {
        let unders = self.unders.lock();
        unders.iter().find(|(on, _)| address(on) == address_of).map(|(_, a)| a.place())
    }

    /// Whether `who` acts for the name the view does.
    fn same_name(&self, who: &Who) -> bool {
        who.user == self.user && who.group == self.group && who.groups == &self.groups[..]
    }

    /// Whether `other` acts for the name the view does.
    fn same_name_as(&self, other: &View) -> bool {
        other.user == self.user
            && other.group == self.group
            && other.groups[..] == self.groups[..]
            && other.bypass == self.bypass
    }

    /// An empty view with the name of `who`, to put in a mount.
    fn made_for(who: &Who, id: u64, owner: u64) -> Result<View> {
        let mut groups = mem::vec_with_capacity(who.groups.len())?;
        for &group in who.groups {
            let _ = groups.push_within_capacity(group);
        }
        Ok(View::of_name(id, owner, who.user, who.group, groups, who.bypass))
    }

    fn of_name(
        id: u64,
        owner: u64,
        user: u32,
        group: u32,
        groups: KVec<u32>,
        bypass: bool,
    ) -> View {
        View {
            id,
            owner,
            user,
            group,
            groups,
            bypass,
            attached: Mutex::new(mem::vec()),
            unders: Mutex::new(mem::vec()),
            attachments: AtomicU64::new(0),
            changes: AtomicU64::new(0),
        }
    }
}

/// How a walk over a view's own nodes treats a name that is an attached
/// place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Through {
    /// Fails with [`Error::InUse`].
    Refuse,
    /// Turns it into a folder of the view with the place under it
    /// ([`Lists::open`]).
    Open,
}

/// Which of a node's two kinds of attachment an entry is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// On the node: a walk crosses onto it.
    Over,
    /// Under the node, a folder of the view: names it lacks are the
    /// place's.
    Under,
}

/// What [`Vfs::attachment_state`] says of an attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttachState {
    /// How the newest attachment at the path was made.
    pub flags: AttachFlags,
    /// Whether a locked attachment lies on top of it beneath the path.
    pub locked_on_top: bool,
}

/// A node beneath another in a view's tree, with the one it is in.
struct Beneath {
    /// Its parent's index among the nodes listed before it, or [`TOP`].
    parent: usize,
    name: KVec<u8>,
    node: NodeRef,
}

impl Beneath {
    fn name(&self) -> Result<&str> {
        core::str::from_utf8(&self.name).map_err(|_| Error::BadName)
    }
}

/// An attachment to make again somewhere else, with its path from the
/// folder it lay beneath.
struct Replay {
    rel: KVec<u8>,
    placement: Placement,
    entry: Attached,
}

/// What binding the place a view folder shows takes with it.
struct Plan {
    place: Location,
    /// Whether the place was attached locked.
    locked: bool,
    /// The attachments beneath the folder that were made after the one it
    /// is on, oldest first.
    below: KVec<Replay>,
}

/// A view's lists of attachments, both locked, `attached` first.
struct Lists<'a> {
    mount: &'a Mount,
    view: &'a View,
    attached: MutexGuard<'a, Entries>,
    unders: MutexGuard<'a, Entries>,
    /// Whether the call may change the view: it is counted when it ends.
    writes: bool,
}

impl Drop for Lists<'_> {
    fn drop(&mut self) {
        if self.writes {
            // Before the locks go, so that whoever takes them next sees it.
            self.view.changes.fetch_add(1, Ordering::Release);
        }
    }
}

impl<'a> Lists<'a> {
    /// Locks the lists of the view `mount` is of, for a call that may
    /// change them or its nodes: [`Error::NotSupported`] for a mount that
    /// is no view's.
    fn write(mount: &'a Mount) -> Result<Lists<'a>> {
        Lists::locked(mount, true)
    }

    /// Locks the lists of the view `mount` is of, for a call that only
    /// reads them.
    fn read(mount: &'a Mount) -> Result<Lists<'a>> {
        Lists::locked(mount, false)
    }

    fn locked(mount: &'a Mount, writes: bool) -> Result<Lists<'a>> {
        let view = mount.view.as_ref().ok_or(Error::NotSupported)?;
        let attached = view.attached.lock();
        let unders = view.unders.lock();
        Ok(Lists { mount, view, attached, unders, writes })
    }

    /// The newest attachment on `node`, which a walk crosses onto.
    fn top(&self, node: &NodeRef) -> Option<&Attached> {
        self.attached.iter().rev().find(|(on, _)| address(on) == address(node)).map(|(_, a)| a)
    }

    /// The directory under the folder `node`: put there, or what the
    /// folder above it has by the same name.
    fn under(&self, node: &NodeRef) -> Option<&Attached> {
        self.unders.iter().find(|(on, _)| address(on) == address(node)).map(|(_, a)| a)
    }

    /// What is attached on `node` and under it, but for a directory made
    /// on the way.
    fn entries_on<'s>(
        &'s self,
        node: &'s NodeRef,
    ) -> impl Iterator<Item = (Placement, &'s Attached)> + 's {
        let over = self
            .attached
            .iter()
            .filter(move |(on, _)| address(on) == address(node))
            .map(|(_, a)| (Placement::Over, a));
        let under = self.under(node).filter(|a| a.seq != 0).map(|a| (Placement::Under, a));
        over.chain(under)
    }

    /// The newest of them: what makes `node` what it shows.
    fn newest<'s>(&'s self, node: &'s NodeRef) -> Option<(Placement, &'s Attached)> {
        self.entries_on(node).max_by_key(|(_, a)| a.seq)
    }

    fn next_seq(&self) -> u64 {
        self.view.attachments.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Makes the last name of `path` beneath `dir` with `make`, and the
    /// view's directories before it. A folder made in one with a
    /// directory under it gets that directory's of the same name under
    /// it, if it has one (ADR 0640). Returns the node made. A failure
    /// leaves no folder it made on the way.
    fn place(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        make: impl FnOnce(&NodeRef, &str) -> Result<NodeRef>,
    ) -> Result<NodeRef> {
        let made = self.walk(vfs, dir, path, Through::Refuse).and_then(|(here, name)| {
            if here.lookup(name).is_ok() {
                return Err(Error::Exists);
            }
            make(&here, name)
        });
        if made.is_err() {
            let _ = self.prune_all();
        }
        made
    }

    /// The node the last name of `path` is in, beneath `dir`, and that
    /// name, making the view's directories on the way.
    fn walk<'p>(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &'p str,
        through: Through,
    ) -> Result<(NodeRef, &'p str)> {
        let mut here = dir.node.clone();
        if self.top(&here).is_some() {
            return Err(Error::InUse);
        }
        // Before any folder is made.
        for component in path::components(path) {
            if matches!(component?, Component::Parent) {
                return Err(Error::BadName);
            }
        }
        let mut components = path::components(path).peekable();
        let mut last = None;
        while let Some(component) = components.next() {
            match component? {
                Component::Current => {}
                Component::Parent => return Err(Error::BadName),
                Component::Name(name) if components.peek().is_none() => last = Some(name),
                Component::Name(name) => here = self.enter(vfs, &here, name, through)?,
            }
        }
        Ok((here, last.ok_or(Error::BadName)?))
    }

    /// The folder `name` of `here`, which a path goes through: made if it
    /// is not there.
    fn enter(
        &mut self,
        vfs: &Vfs,
        here: &NodeRef,
        name: &str,
        through: Through,
    ) -> Result<NodeRef> {
        match here.lookup(name) {
            Ok(node) if self.top(&node).is_some() => match through {
                Through::Refuse => Err(Error::InUse),
                Through::Open => self.open(&node).map(|()| node),
            },
            Ok(node) if node.kind() == Kind::Directory => Ok(node),
            Ok(_) => Err(Error::NotDirectory),
            Err(Error::NotFound) => self.make_folder(vfs, here, name),
            Err(err) => Err(err),
        }
    }

    /// Makes the folder `name` in `here`, with the directory of that name
    /// that the one under `here` has under it, if it has one.
    fn make_folder(&mut self, vfs: &Vfs, here: &NodeRef, name: &str) -> Result<NodeRef> {
        let above = self.under(here).cloned();
        let below = match above.map(|above| (above.at.node.lookup(name), above)) {
            Some((Ok(node), above)) if node.kind() == Kind::Directory => {
                self.unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
                Some(above.derived(vfs.cross(above.at.beneath(node))))
            }
            _ => None,
        };
        let made =
            here.create(name, Kind::Directory, Access { owner: 0, group: 0, mode: 0o555 })?;
        if let Some(below) = below {
            let _ = self.unders.push_within_capacity((made.clone(), below));
        }
        Ok(made)
    }

    /// Turns the one attachment on `node` into the view's folder with the
    /// place under it, so that names beneath `node` are the view's, and
    /// the others the place's, as for a directory put under it
    /// ([`Vfs::attach_under`]). It keeps its lock and its place in the
    /// order, and a walk no longer crosses onto it. Fails with
    /// [`Error::InUse`] if anything else is attached on `node` or under
    /// it, or the view has nodes beneath it, which the attachment hid and
    /// would show again, with [`Error::NotDirectory`] if the place is no
    /// directory, and with [`Error::NotSupported`] if it is another
    /// view's root, which has no names of the view's to put beside.
    fn open(&mut self, node: &NodeRef) -> Result<()> {
        let mut on_it =
            self.attached.iter().enumerate().filter(|(_, (on, _))| address(on) == address(node));
        let (Some((index, (_, only))), None) = (on_it.next(), on_it.next()) else {
            return Err(Error::InUse);
        };
        if only.at.node.kind() != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        if only.at.in_view() {
            return Err(Error::NotSupported);
        }
        if self.under(node).is_some() || has_children(node)? {
            return Err(Error::InUse);
        }
        self.unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let entry = self.attached.remove(index);
        // Room was made above.
        let _ = self.unders.push_within_capacity(entry);
        Ok(())
    }

    /// Attaches `at` on top of what the last name of `path` beneath `dir`
    /// leads to, making it and the view's directories on the way. A
    /// failure leaves no folder it made on the way.
    fn put_over(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        at: Location,
        flags: AttachFlags,
    ) -> Result<()> {
        let done = self.stack(vfs, dir, path, at, flags);
        if done.is_err() {
            let _ = self.prune_all();
        }
        done
    }

    fn stack(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        at: Location,
        flags: AttachFlags,
    ) -> Result<()> {
        self.attached.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let kind = at.node.kind();
        let (here, name) = self.walk(vfs, dir, path, Through::Open)?;
        let on = match here.lookup(name) {
            // A link is followed before anything on it is crossed onto.
            Ok(node) if node.kind() == Kind::Symlink => return Err(Error::Exists),
            // As on Linux, a directory is not mounted over a file, nor a
            // file over a directory.
            Ok(node) if (node.kind() == Kind::Directory) != (kind == Kind::Directory) => {
                return Err(Error::NotDirectory);
            }
            Ok(node) => node,
            Err(Error::NotFound) => placeholder(&here, name, kind)?,
            Err(err) => return Err(err),
        };
        let seq = self.next_seq();
        // The bit first, as for a mount: a walk that finds it clear has
        // not seen the place either.
        self.mount.cover(address(&on));
        // Room was made above.
        let _ = self.attached.push_within_capacity((on, Attached::made(at, flags, seq)));
        Ok(())
    }

    /// Puts the directory `at` under the view's folder at `path` beneath
    /// `dir` (`.` for `dir` itself), which it makes with the folders on
    /// the way if it is not there. What the folder has under it because
    /// the folder above does is replaced. A failure leaves no folder it
    /// made on the way.
    fn put_under(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        at: Location,
        flags: AttachFlags,
    ) -> Result<()> {
        let done = self.fit(vfs, dir, path, at, flags);
        if done.is_err() {
            let _ = self.prune_all();
        }
        done
    }

    fn fit(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        at: Location,
        flags: AttachFlags,
    ) -> Result<()> {
        self.unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let folder = if path::components(path).all(|c| matches!(c, Ok(Component::Current))) {
            if self.top(&dir.node).is_some() {
                return Err(Error::InUse);
            }
            dir.node.clone()
        } else {
            let (here, name) = self.walk(vfs, dir, path, Through::Open)?;
            self.enter(vfs, &here, name, Through::Refuse)?
        };
        let entry = Attached::made(at, flags, self.next_seq());
        match self.unders.iter_mut().find(|(on, _)| address(on) == address(&folder)) {
            Some((_, put)) if put.seq != 0 => return Err(Error::InUse),
            Some((_, put)) => *put = entry,
            // Room was made above.
            None => drop(self.unders.push_within_capacity((folder, entry))),
        }
        Ok(())
    }

    /// The chain of (node, name) pairs `path` beneath `dir` leads through
    /// among the view's own nodes, each the name of the node after it in
    /// the chain's last node: empty for `.`. Fails with
    /// [`Error::InvalidArgument`] for a name the view has no node for, or
    /// one beyond an attached place, which holds no attachment of the
    /// view's.
    fn find<'p>(&self, dir: &Location, path: &'p str) -> Result<KVec<(NodeRef, &'p str)>> {
        let mut chain = mem::vec();
        let mut here = dir.node.clone();
        for component in path::components(path) {
            match component? {
                Component::Current => {}
                Component::Parent => return Err(Error::BadName),
                Component::Name(name) => {
                    if self.top(&here).is_some() {
                        return Err(Error::InvalidArgument);
                    }
                    let next = here.lookup(name).map_err(|err| match err {
                        Error::NotFound => Error::InvalidArgument,
                        err => err,
                    })?;
                    mem::push(&mut chain, (here, name))?;
                    here = next;
                }
            }
        }
        Ok(chain)
    }

    /// Takes away the newest attachment at `path` beneath `dir`, and with
    /// `lazy` those made on top of it beneath `path`. Nothing changes
    /// unless all of that is allowed.
    fn detach(&mut self, dir: &Location, path: &str, lazy: bool) -> Result<()> {
        let chain = self.find(dir, path)?;
        let node = match chain.last() {
            Some((parent, name)) => parent.lookup(name)?,
            None => dir.node.clone(),
        };
        let (placement, newest) = self.newest(&node).ok_or(Error::InvalidArgument)?;
        if newest.locked {
            return Err(Error::NotPermitted);
        }
        let seq = newest.seq;
        let below = beneath(&node)?;
        let on_top = |(on, a): &(NodeRef, Attached)| {
            a.seq > seq && below.iter().any(|b| address(&b.node) == address(on))
        };
        let mut above = self.attached.iter().chain(self.unders.iter()).filter(|e| on_top(e));
        if above.next().is_some() && !lazy {
            return Err(Error::InUse);
        }
        self.attached.retain(|e| !on_top(e));
        self.unders.retain(|e| !on_top(e));
        let list = match placement {
            Placement::Over => &mut self.attached,
            Placement::Under => &mut self.unders,
        };
        if let Some(index) = list.iter().rposition(|(on, _)| address(on) == address(&node)) {
            list.remove(index);
        }
        self.prune(&node, &below, &chain)
    }

    /// Takes out of the view what nothing needs after a detach, so that
    /// what the names lay over shows again: the nodes `below` `top`,
    /// deepest first, then `top` and the folders above it along `chain`,
    /// while they hold nothing.
    fn prune(&mut self, top: &NodeRef, below: &[Beneath], chain: &[(NodeRef, &str)]) -> Result<()> {
        for (i, item) in below.iter().enumerate().rev() {
            self.prune_node(&parent_of(top, below, i), item.name()?, &item.node)?;
        }
        for (parent, name) in chain.iter().rev() {
            if !self.prune_node(parent, name, &parent.lookup(name)?)? {
                break;
            }
        }
        Ok(())
    }

    /// Removes `node`, the entry `name` of `parent`, if it holds nothing:
    /// no link, attachment or directory put under it, and no names.
    /// Whether it did.
    fn prune_node(&mut self, parent: &NodeRef, name: &str, node: &NodeRef) -> Result<bool> {
        let wanted = node.kind() == Kind::Symlink
            || self.top(node).is_some()
            || self.under(node).is_some_and(|a| a.seq != 0)
            || has_children(node)?;
        if wanted {
            return Ok(false);
        }
        parent.remove(name)?;
        self.unders.retain(|(on, _)| address(on) != address(node));
        Ok(true)
    }

    /// Prunes every node of the view that holds nothing.
    fn prune_all(&mut self) -> Result<()> {
        let root = self.mount.fs.root();
        let below = beneath(&root)?;
        for (i, item) in below.iter().enumerate().rev() {
            self.prune_node(&parent_of(&root, &below, i), item.name()?, &item.node)?;
        }
        Ok(())
    }

    /// What the newest attachment at `path` beneath `dir` is, and whether
    /// a locked one lies on top of it beneath `path`.
    fn state(&self, dir: &Location, path: &str) -> Result<AttachState> {
        let chain = self.find(dir, path)?;
        let node = match chain.last() {
            Some((parent, name)) => parent.lookup(name)?,
            None => dir.node.clone(),
        };
        let (_, newest) = self.newest(&node).ok_or(Error::InvalidArgument)?;
        let (seq, flags) = (newest.seq, newest.flags());
        let below = beneath(&node)?;
        let locked_on_top = self.attached.iter().chain(self.unders.iter()).any(|(on, a)| {
            a.locked && a.seq > seq && below.iter().any(|b| address(&b.node) == address(on))
        });
        Ok(AttachState { flags, locked_on_top })
    }

    /// Makes the newest attachment at `path` beneath `dir` read-only or
    /// writable again, with the directories of its place that folders made
    /// on the way have under them.
    fn remount(&mut self, dir: &Location, path: &str, read_only: bool) -> Result<()> {
        let chain = self.find(dir, path)?;
        let node = match chain.last() {
            Some((parent, name)) => parent.lookup(name)?,
            None => dir.node.clone(),
        };
        let (_, newest) = self.newest(&node).ok_or(Error::InvalidArgument)?;
        // What was attached locked and read-only stays so: it hides what a
        // writable place would show.
        if newest.locked && newest.read_only && !read_only {
            return Err(Error::NotPermitted);
        }
        // Nor does its own flag make a place writable that was read-only
        // where it was attached from: to say it did would be untrue.
        if newest.at.bars.has(Bars::WRITES) && !read_only {
            return Err(Error::NotPermitted);
        }
        let of = newest.seq;
        let all = self.attached.iter_mut().chain(self.unders.iter_mut());
        for (_, entry) in all.filter(|(_, entry)| entry.of == of) {
            entry.read_only = read_only;
        }
        Ok(())
    }

    /// The seq of the attachment `node` is on: the newest on it, or on
    /// the nearest folder above it that has one (Narrowing.tla's
    /// `OwnerSeq`); 0 if the view has none there.
    fn owner_seq(&self, node: &NodeRef) -> Result<u64> {
        let root = self.mount.fs.root();
        let mut seq = 0;
        for above in lineage(&root, node)? {
            if let Some((_, newest)) = self.newest(&above) {
                seq = newest.seq;
                break;
            }
        }
        Ok(seq)
    }

    /// The attachments beneath `top` made after the one `owner` is the
    /// seq of, those a view's hidden folders hold too, oldest first
    /// (Narrowing.tla's `Subtree`).
    fn newer_than(&self, top: &NodeRef, owner: u64) -> Result<KVec<Replay>> {
        let below = beneath(top)?;
        let mut found = mem::vec();
        for (i, item) in below.iter().enumerate() {
            for (placement, entry) in self.entries_on(&item.node).filter(|(_, a)| a.seq > owner) {
                let rel = path_of(&below, i)?;
                mem::push(&mut found, Replay { rel, placement, entry: entry.clone() })?;
            }
        }
        found.sort_unstable_by_key(|replay| replay.entry.seq);
        Ok(found)
    }

    /// What binding the place the view folder or place `from` shows takes
    /// with it. A plain bind (not `recursive`) of a view folder is
    /// refused with [`Error::InvalidArgument`] when an attachment beneath
    /// it is locked, as it would show at once what that one hides. All of
    /// it bars what the way to `from` does.
    fn plan(&self, from: &Location, recursive: bool) -> Result<Plan> {
        if !from.in_view() {
            return Ok(Plan { place: from.clone(), locked: false, below: mem::vec() });
        }
        let under = self.under(&from.node).ok_or(Error::NotSupported)?;
        let (mut place, locked) = (under.place(), under.locked);
        let owner = self.owner_seq(&from.node)?;
        let mut below = self.newer_than(&from.node, owner)?;
        place.bars |= from.bars;
        for replay in &mut below {
            replay.entry.at.bars |= from.bars;
        }
        if !recursive && below.iter().any(|replay| replay.entry.locked) {
            return Err(Error::InvalidArgument);
        }
        Ok(Plan { place, locked, below: if recursive { below } else { mem::vec() } })
    }

    /// Makes what `plan` says beneath `dir` at `path`: its place, as
    /// `placement` says, then each attachment beneath it, in its order.
    /// A failure takes away all it made.
    fn replay(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        placement: Placement,
        plan: &Plan,
        flags: AttachFlags,
    ) -> Result<()> {
        let kept = (copy_entries(&self.attached)?, copy_entries(&self.unders)?);
        let done = self.apply(vfs, dir, path, placement, plan, flags);
        if done.is_err() {
            (*self.attached, *self.unders) = kept;
            // A node that holds nothing is left in the view only if the
            // heap has no room to look for it, which shows nothing the
            // view had not shown before.
            let _ = self.prune_all();
        }
        done
    }

    fn apply(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        placement: Placement,
        plan: &Plan,
        flags: AttachFlags,
    ) -> Result<()> {
        self.put(vfs, dir, path, placement, plan.place.clone(), flags)?;
        for replay in &plan.below {
            let rel = joined(path, &replay.rel)?;
            let rel = core::str::from_utf8(&rel).map_err(|_| Error::BadName)?;
            let place = replay.entry.at.clone();
            self.put(vfs, dir, rel, replay.placement, place, replay.entry.flags())?;
        }
        Ok(())
    }

    fn put(
        &mut self,
        vfs: &Vfs,
        dir: &Location,
        path: &str,
        placement: Placement,
        at: Location,
        flags: AttachFlags,
    ) -> Result<()> {
        match placement {
            Placement::Over => self.put_over(vfs, dir, path, at, flags),
            Placement::Under => self.put_under(vfs, dir, path, at, flags),
        }
    }
}

impl crate::mount::Vfs {
    /// Makes an empty view acting for `who`'s name, and with the bypass
    /// right if `who` has it, whose id is `id`, owned by the user map
    /// `owner` (0 for the machine's); returns its root.
    pub fn make_view(&self, who: &Who, id: u64, owner: u64) -> Result<Location> {
        let fs: FsRef = Tmpfs::new(VIEW_BYTES, VIEW_FILES, 0o555)?;
        let view = View::made_for(who, id, owner)?;
        let mount = Mount::of_view(fs, view)?;
        let root = mount.fs.root();
        Ok(Location::new(mount, root))
    }

    /// Makes a view of the same nodes, links, directories under folders
    /// and attachments as the one `root` is in, each name's stack of
    /// attachments in its order, acting for the same name; its id is `id`
    /// and its owner the user map `owner`. Every attachment of the copy is
    /// locked if `lock_all`, as Linux locks the mounts of a mount
    /// namespace copied into a new user namespace (MNT_LOCKED); the
    /// others keep their locks. The original does not change. Returns the
    /// copy's root, and fails with [`Error::NotSupported`] if `root` is in
    /// no view, and with [`Error::InUse`] if the view kept changing under
    /// [`COPY_TRIES`] tries.
    ///
    /// All the copy is made of is made before the source's locks are
    /// taken, from what the source's counts said; under them its lists are
    /// copied into that room, and if the view changed since, or has grown
    /// past the room, all is made again.
    pub fn copy_view(
        &self,
        root: &Location,
        lock_all: bool,
        id: u64,
        owner: u64,
    ) -> Result<Location> {
        let source = root.mount.view.as_ref().ok_or(Error::NotSupported)?;
        for _ in 0..COPY_TRIES {
            let seen = source.changes.load(Ordering::Acquire);
            match copy_once(root, lock_all, id, owner, seen) {
                Ok(Some(copy)) => return Ok(copy),
                Ok(None) => {}
                // What it was made from may have changed under it: the
                // locks wait for a call that did, which counts itself
                // before it lets them go.
                Err(err) => {
                    let lists = Lists::read(&root.mount)?;
                    if source.changes.load(Ordering::Acquire) == seen {
                        return Err(err);
                    }
                    drop(lists);
                }
            }
        }
        Err(Error::InUse)
    }

    /// Takes away the newest attachment at `path` beneath `dir`, a
    /// directory of a view, which shows what lay beneath it again: the
    /// next attachment of that name, or the view's own entry. Fails with
    /// [`Error::NotPermitted`] if it is locked, [`Error::InUse`] if
    /// attachments were made on top of it beneath `path` and not `lazy`,
    /// [`Error::InvalidArgument`] if nothing is attached at `path`, and
    /// [`Error::NotSupported`] if `dir` is not a view's. With `lazy`, the
    /// attachments on top of it beneath `path` go too, the locked ones
    /// among them, as a lazy unmount of a mount takes the mounts of its
    /// tree that cannot be unmounted by themselves: what they show goes
    /// with the one that shows them.
    pub fn detach(&self, dir: &Location, path: &str, lazy: bool) -> Result<()> {
        Lists::write(&dir.mount)?.detach(dir, path, lazy)
    }

    /// How the newest attachment at `path` beneath `dir`, a directory of a
    /// view, was made, and whether a locked one lies on top of it beneath
    /// `path`: what a move or a remount asks before it changes anything.
    /// Fails with [`Error::InvalidArgument`] if nothing is attached at
    /// `path`, and [`Error::NotSupported`] if `dir` is not a view's.
    pub fn attachment_state(&self, dir: &Location, path: &str) -> Result<AttachState> {
        Lists::read(&dir.mount)?.state(dir, path)
    }

    /// Makes the newest attachment at `path` beneath `dir`, a directory
    /// of a view, read-only, or writable again (`mount -o remount,bind`).
    /// Fails with [`Error::NotPermitted`] for one attached locked and
    /// read-only or from a place that was read-only, which stay read-only,
    /// [`Error::InvalidArgument`] if nothing is attached at `path`, and
    /// [`Error::NotSupported`] if `dir` is not a view's.
    pub fn remount(&self, dir: &Location, path: &str, read_only: bool) -> Result<()> {
        Lists::write(&dir.mount)?.remount(dir, path, read_only)
    }

    /// Attaches `what`, a directory, a file or a device node, at `path`
    /// beneath `dir`, a directory of a view, making the view's directories
    /// on the way. `who` is the name `what` was reached for, which must be
    /// the view's, with the bypass right if the view has it
    /// ([`Error::NotPermitted`]). Fails with [`Error::NotSupported`] if
    /// `dir` is not a view's or `what` cannot be attached (a view's own, a
    /// pipe's or a socket's, a link), [`Error::Exists`] if the name is
    /// taken, and [`Error::InUse`] if the path goes through a place
    /// attached already.
    pub fn attach(
        &self,
        dir: &Location,
        path: &str,
        what: &Location,
        who: &Who,
        flags: AttachFlags,
    ) -> Result<()> {
        attach_as(self, dir, path, what, who, flags, None)
    }

    /// Attaches `what`, a directory, at `path` beneath `dir` as
    /// [`Vfs::attach`] does, but with only `names` in it ([`Named`],
    /// ADR 0473): nothing else in it is reached through the view. Fails
    /// with [`Error::NotDirectory`] if `what` is not a directory, and
    /// with [`Error::InvalidArgument`] for no names or more than
    /// [`NAMES_MAX`](crate::named::NAMES_MAX), or [`Error::BadName`] for
    /// one that is not a plain name.
    ///
    /// [`Vfs::attach`]: crate::mount::Vfs::attach
    pub fn attach_names(
        &self,
        dir: &Location,
        path: &str,
        what: &Location,
        who: &Who,
        flags: AttachFlags,
        names: &[&str],
    ) -> Result<()> {
        attach_as(self, dir, path, what, who, flags, Some(names))
    }

    /// Attaches `what` at `path` beneath `dir`, a directory of a view, on
    /// top of what is there, as a mount lies over a mount (ADR 0639): the
    /// walk crosses onto it, and [`Vfs::detach`] shows what it hid again.
    /// A path that goes through an attached place turns it into a folder
    /// of the view with the place under it, so that a place may be
    /// attached anywhere, which fails with [`Error::InUse`] if anything
    /// else is attached on that place or the view has nodes beneath it. A
    /// directory is not attached over a file, nor a file over a directory
    /// ([`Error::NotDirectory`]), and nothing is over a link
    /// ([`Error::Exists`]). The rules for `what` and `who` are
    /// [`Vfs::attach`]'s, except that `what` may be the root of another
    /// view, and never one of `dir`'s own directories, which is
    /// [`Error::InvalidArgument`].
    ///
    /// [`Vfs::attach`]: crate::mount::Vfs::attach
    pub fn attach_over(
        &self,
        dir: &Location,
        path: &str,
        what: &Location,
        who: &Who,
        flags: AttachFlags,
    ) -> Result<()> {
        let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
        attachable_kind(what)?;
        if what.in_view() {
            if MountRef::ptr_eq(&what.mount, &dir.mount) {
                return Err(Error::InvalidArgument);
            }
            let other = what.mount.view.as_ref().ok_or(Error::NotSupported)?;
            if !what.is_view_root() {
                return Err(Error::NotSupported);
            }
            if !other.same_name_as(view) {
                return Err(Error::NotPermitted);
            }
        } else if what.mount.is_detached() {
            return Err(Error::NotSupported);
        }
        if !view.same_name(who) || (view.bypass && !who.bypass) {
            return Err(Error::NotPermitted);
        }
        Lists::write(&dir.mount)?.put_over(self, dir, path, what.clone(), flags)
    }

    /// Binds what the view folder or place `from` shows at `path` beneath
    /// `dir`, a directory of a view, on top of what is there, as
    /// [`Vfs::attach_over`] does (`mount --bind`). Of a view folder it
    /// binds the directory under it, and it is refused with
    /// [`Error::InvalidArgument`] if an attachment beneath the folder is
    /// locked, hidden by a later one or not, whether the folder is an
    /// attachment's own or lies in one's: binding the place would show
    /// what that one hides. [`Error::NotSupported`] if the folder has no
    /// directory under it; the rest as [`Vfs::attach_over`].
    pub fn bind_over(
        &self,
        dir: &Location,
        path: &str,
        from: &Location,
        who: &Who,
        flags: AttachFlags,
    ) -> Result<()> {
        bind_as(self, dir, path, from, who, flags, false)
    }

    /// Binds what `from` shows with every attachment beneath it, those
    /// hidden by later ones too, in their order and with their locks
    /// (`mount --rbind`): as [`Vfs::bind_over`], but never refused for a lock
    /// beneath. Nothing is made if any of it fails.
    pub fn rbind_over(
        &self,
        dir: &Location,
        path: &str,
        from: &Location,
        who: &Who,
        flags: AttachFlags,
    ) -> Result<()> {
        bind_as(self, dir, path, from, who, flags, true)
    }

    /// Makes the view a `pivot_root` leaves a program in: a copy of the
    /// place or view folder `new`, with the attachments beneath it as
    /// [`Vfs::rbind_over`] copies them (locked all if `lock_all`, as
    /// [`Vfs::copy_view`] locks), acting for the name of `root`'s view,
    /// with `root`, the view root it leaves, attached at `old` beneath its
    /// root. Its id is `id` and its owner the user map `owner`. Returns
    /// the new view's root. Fails with [`Error::NotSupported`] if `root`
    /// is no view's root, and as [`Vfs::rbind_over`] and [`Vfs::attach_over`]
    /// do.
    pub fn pivot_root(
        &self,
        root: &Location,
        new: &Location,
        old: &str,
        lock_all: bool,
        id: u64,
        owner: u64,
    ) -> Result<Location> {
        self.pivot_root_with(root, new, Some(old), lock_all, id, owner)
    }

    /// [`Vfs::pivot_root`] for `pivot_root(".", ".")`, where the old root
    /// lies on top of the new one: it is attached nowhere. No walk from the
    /// new root reaches it, and the caller keeps `root`, which it holds
    /// still, until it lets go.
    pub fn pivot_root_over(
        &self,
        root: &Location,
        new: &Location,
        lock_all: bool,
        id: u64,
        owner: u64,
    ) -> Result<Location> {
        self.pivot_root_with(root, new, None, lock_all, id, owner)
    }

    fn pivot_root_with(
        &self,
        root: &Location,
        new: &Location,
        old: Option<&str>,
        lock_all: bool,
        id: u64,
        owner: u64,
    ) -> Result<Location> {
        let old_view = root.mount.view.as_ref().ok_or(Error::NotSupported)?;
        if !root.is_view_root() {
            return Err(Error::NotSupported);
        }
        let mut plan = if new.in_view() {
            Lists::read(&new.mount)?.plan(new, true)?
        } else {
            Plan { place: new.clone(), locked: false, below: mem::vec() }
        };
        if lock_all {
            plan.locked = true;
            for replay in &mut plan.below {
                replay.entry.locked = true;
            }
        }
        let fs: FsRef = Tmpfs::new(VIEW_BYTES, VIEW_FILES, 0o555)?;
        let mut groups = mem::vec_with_capacity(old_view.groups.len())?;
        for &group in &old_view.groups {
            let _ = groups.push_within_capacity(group);
        }
        let view = View::of_name(id, owner, old_view.user, old_view.group, groups, old_view.bypass);
        let mount = Mount::of_view(fs, view)?;
        let top = mount.fs.root();
        let made = Location::new(mount, top);
        let mut lists = Lists::write(&made.mount)?;
        let flags = AttachFlags { read_only: false, locked: plan.locked };
        lists.replay(self, &made, ".", Placement::Under, &plan, flags)?;
        if let Some(old) = old {
            lists.put_over(self, &made, old, root.clone(), AttachFlags::default())?;
        }
        drop(lists);
        Ok(made)
    }

    /// Puts the directory `what` under the view's folder at `path` beneath
    /// `dir`, a directory of a view, making it and the folders on the way,
    /// or under `dir` itself for `.` (ADR 0640): a name the folder does
    /// not have is then the directory's, new names are made in it, and
    /// the folder shows its status. Read-only if `flags` say so, and
    /// locked as [`Vfs::attach`] has it. The same rules as
    /// [`Vfs::attach`] hold for `who`. Fails with
    /// [`Error::NotDirectory`] if `what` is not a directory,
    /// [`Error::NotSupported`] if it is a view's own, and
    /// [`Error::Exists`] if the name is taken or the folder has a
    /// directory under it already. Folders the view made before keep
    /// what they had.
    ///
    /// [`Vfs::attach`]: crate::mount::Vfs::attach
    pub fn attach_under(
        &self,
        dir: &Location,
        path: &str,
        what: &Location,
        who: &Who,
        flags: AttachFlags,
    ) -> Result<()> {
        let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
        if what.in_view() || what.mount.is_detached() {
            return Err(Error::NotSupported);
        }
        if what.node.kind() != Kind::Directory {
            return Err(Error::NotDirectory);
        }
        if !view.same_name(who) || (view.bypass && !who.bypass) {
            return Err(Error::NotPermitted);
        }
        let mut lists = Lists::write(&dir.mount)?;
        let folder = if path::components(path).all(|c| matches!(c, Ok(Component::Current))) {
            if lists.top(&dir.node).is_some() {
                return Err(Error::InUse);
            }
            dir.node.clone()
        } else {
            lists.place(self, dir, path, |at, name| {
                at.create(name, Kind::Directory, Access { owner: 0, group: 0, mode: 0o555 })
            })?
        };
        if lists.under(&folder).is_some() {
            return Err(Error::Exists);
        }
        lists.unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let entry = Attached::made(what.clone(), flags, lists.next_seq());
        let _ = lists.unders.push_within_capacity((folder, entry));
        Ok(())
    }

    /// Syncs what the view `dir` is in shows, as sync(2) on a program whose
    /// root is a view means it: the filesystem of each place attached to it,
    /// and each one mounted within those places, if it has changes; returns
    /// the first error.
    pub fn sync_view(&self, dir: &Location) -> Result<()> {
        // Copied out: a sync takes long, and the locks are the view's. Only
        // the filesystems, as a handle on a mount keeps it from being
        // unmounted.
        let filesystems = {
            let mut places = mem::vec();
            {
                let lists = Lists::read(&dir.mount)?;
                for (_, entry) in lists.attached.iter().chain(lists.unders.iter()) {
                    mem::push(&mut places, entry.at.clone())?;
                }
            }
            self.shown_through(&places)?
        };
        let mut first = Ok(());
        for (i, fs) in filesystems.iter().enumerate() {
            // Each filesystem once, however many places are on it.
            let is_done = filesystems[..i].iter().any(|one| is_same(one, fs));
            if !is_done && has_changes(fs) {
                first = first.and(fs.sync());
            }
        }
        first
    }

    /// Makes a symbolic link at `path` beneath `dir`, a directory of a
    /// view, to `target`, making the view's directories on the way, as
    /// [`Vfs::attach`] does.
    ///
    /// [`Vfs::attach`]: crate::mount::Vfs::attach
    pub fn attach_link(&self, dir: &Location, path: &str, target: &str) -> Result<()> {
        if !dir.in_view() {
            return Err(Error::NotSupported);
        }
        if target.is_empty() || target.contains('\0') {
            return Err(Error::BadName);
        }
        if target.len() > crate::PATH_MAX {
            return Err(Error::NameTooLong);
        }
        Lists::write(&dir.mount)?
            .place(self, dir, path, |at, name| {
                at.make_link(name, target, Access { owner: 0, group: 0, mode: 0o777 })
            })
            .map(drop)
    }
}

/// The directory under `node` of `mount` (ADR 0640), if `mount` is a
/// view's and `node` one of its folders with one: on its own mount, as
/// an attached place is, read-only if it was attached so.
#[inline]
pub(crate) fn under(mount: &Mount, node: &NodeRef) -> Option<Location> {
    mount.view.as_ref()?.under(address(node))
}

/// Lists the view's folder `at`, with the directory `under` it, from
/// `cursor`: the directory's names that the folder does not have, up to
/// the directory's `end`, then the folder's own, whose cursors start at
/// [`OWN`] (ADR 0640). `who` must be able to read the directory, as the
/// folder shows its status.
pub(crate) fn list_over(
    who: &Who,
    at: &Location,
    under: &Location,
    (cursor, end): (u64, u64),
    f: ListFn<'_>,
) -> Result<()> {
    who.check(&*under.node, want::READ)?;
    if cursor < OWN {
        // Copied out, so that the folder's lock is not held while the
        // directory lists: each name and a NUL.
        let own = names_in(&at.node)?;
        let mut stopped = false;
        under.node.list(cursor, &mut |after, name, kind| {
            if after > end {
                return false;
            }
            if own.split(|&b| b == 0).any(|mine| mine == name.as_bytes()) {
                return true;
            }
            stopped = !f(after.min(OWN - 1), name, kind);
            !stopped
        })?;
        if stopped {
            return Ok(());
        }
    }
    at.node.list(cursor.saturating_sub(OWN), &mut |after, name, kind| f(after + OWN, name, kind))
}

/// The names in the directory `node`, each followed by a NUL.
fn names_in(node: &NodeRef) -> Result<KVec<u8>> {
    let mut names: KVec<u8> = mem::vec();
    let mut short = false;
    node.list(0, &mut |_, name, _| {
        short =
            mem::extend(&mut names, name.as_bytes()).is_err() || mem::push(&mut names, 0).is_err();
        !short
    })?;
    if short {
        return Err(Error::NoMemory);
    }
    Ok(names)
}

/// Whether the directory `node` has any names.
fn has_children(node: &NodeRef) -> Result<bool> {
    if node.kind() != Kind::Directory {
        return Ok(false);
    }
    let mut any = false;
    node.list(0, &mut |_, _, _| {
        any = true;
        false
    })?;
    Ok(any)
}

/// One try at [`Vfs::copy_view`], for a view in the state `seen` says:
/// the copy, or none if the view changed since.
fn copy_once(
    root: &Location,
    lock_all: bool,
    id: u64,
    owner: u64,
    seen: u64,
) -> Result<Option<Location>> {
    let source = root.mount.view.as_ref().ok_or(Error::NotSupported)?;
    let source_root = root.mount.fs.root();
    let (rooms_attached, rooms_unders) = {
        let lists = Lists::read(&root.mount)?;
        (lists.attached.len(), lists.unders.len())
    };
    let mut attached: Entries = mem::vec_with_capacity(rooms_attached)?;
    let mut unders: Entries = mem::vec_with_capacity(rooms_unders)?;
    let fs: FsRef = Tmpfs::new(VIEW_BYTES, VIEW_FILES, 0o555)?;
    let copy_root = fs.root();
    let below = beneath(&source_root)?;
    let copies = copy_nodes(&below, &copy_root)?;
    let mut groups = mem::vec_with_capacity(source.groups.len())?;
    for &group in &source.groups {
        let _ = groups.push_within_capacity(group);
    }
    let view = View::of_name(id, owner, source.user, source.group, groups, source.bypass);
    let mount = Mount::of_view(fs, view)?;
    let made = mount.view.as_ref().ok_or(Error::NotSupported)?;
    let copy_of = |on: &NodeRef| -> Result<NodeRef> {
        if address(on) == address(&source_root) {
            return Ok(copy_root.clone());
        }
        let index = below.iter().position(|b| address(&b.node) == address(on));
        index.map(|i| copies[i].clone()).ok_or(Error::NotFound)
    };
    let attachments;
    {
        let lists = Lists::read(&root.mount)?;
        let grown = lists.attached.len() > rooms_attached || lists.unders.len() > rooms_unders;
        if grown || source.changes.load(Ordering::Acquire) != seen {
            return Ok(None);
        }
        for (on, entry) in lists.attached.iter() {
            let locked = entry.locked || lock_all;
            let copy = (copy_of(on)?, Attached { locked, ..entry.clone() });
            mount.cover(address(&copy.0));
            // Room was made above.
            let _ = attached.push_within_capacity(copy);
        }
        for (on, entry) in lists.unders.iter() {
            // What a folder has under it because the one above does is no
            // attachment, and nothing locks it.
            let locked = entry.locked || (lock_all && entry.seq != 0);
            let _ =
                unders.push_within_capacity((copy_of(on)?, Attached { locked, ..entry.clone() }));
        }
        attachments = source.attachments.load(Ordering::Relaxed);
    }
    // After the source's locks are let go, so that no lock of one view is
    // taken while another's are held, as the lock checker orders them by
    // where they are made. Nothing else holds the copy yet, so these wait
    // for no one and make nothing.
    made.attachments.store(attachments, Ordering::Relaxed);
    *made.attached.lock() = attached;
    *made.unders.lock() = unders;
    Ok(Some(Location { mount, node: copy_root, bars: root.bars }))
}

/// A copy of the entries of one of a view's lists.
fn copy_entries(list: &Entries) -> Result<Entries> {
    let mut copy = mem::vec_with_capacity(list.len())?;
    for entry in list {
        let _ = copy.push_within_capacity(entry.clone());
    }
    Ok(copy)
}

/// The nodes beneath `top` in the view's tree, parents before their
/// children.
fn beneath(top: &NodeRef) -> Result<KVec<Beneath>> {
    let mut found = mem::vec();
    add_children(&mut found, TOP, top)?;
    let mut scanned = 0;
    while scanned < found.len() {
        let node = found[scanned].node.clone();
        add_children(&mut found, scanned, &node)?;
        scanned += 1;
    }
    Ok(found)
}

/// Adds the entries of the directory `node`, which is `parent` among
/// `found`, to `found`.
fn add_children(found: &mut KVec<Beneath>, parent: usize, node: &NodeRef) -> Result<()> {
    if node.kind() != Kind::Directory {
        return Ok(());
    }
    let names = names_in(node)?;
    for name in names.split(|&b| b == 0).filter(|name| !name.is_empty()) {
        let text = core::str::from_utf8(name).map_err(|_| Error::BadName)?;
        let child = node.lookup(text)?;
        mem::push(found, Beneath { parent, name: mem::copy(name)?, node: child })?;
    }
    Ok(())
}

/// The folder the node `i` of `below` is in, `top` for one beneath it.
fn parent_of(top: &NodeRef, below: &[Beneath], i: usize) -> NodeRef {
    match below[i].parent {
        TOP => top.clone(),
        parent => below[parent].node.clone(),
    }
}

/// The path of the node `i` of `below` from the node `below` lists.
fn path_of(below: &[Beneath], i: usize) -> Result<KVec<u8>> {
    let mut up = mem::vec();
    let mut at = i;
    loop {
        mem::push(&mut up, at)?;
        match below[at].parent {
            TOP => break,
            parent => at = parent,
        }
    }
    let mut path = mem::vec();
    for &i in up.iter().rev() {
        if !path.is_empty() {
            mem::push(&mut path, b'/')?;
        }
        mem::extend(&mut path, &below[i].name)?;
    }
    Ok(path)
}

/// `rel` beneath `path`.
fn joined(path: &str, rel: &[u8]) -> Result<KVec<u8>> {
    let mut joined = mem::copy(path.as_bytes())?;
    mem::push(&mut joined, b'/')?;
    mem::extend(&mut joined, rel)?;
    Ok(joined)
}

/// `node` and the folders above it, up to `root`: the view's nodes whose
/// attachments decide what `node` shows.
fn lineage(root: &NodeRef, node: &NodeRef) -> Result<KVec<NodeRef>> {
    let mut up = mem::vec();
    mem::push(&mut up, node.clone())?;
    if address(node) == address(root) {
        return Ok(up);
    }
    let below = beneath(root)?;
    let mut at =
        below.iter().position(|b| address(&b.node) == address(node)).ok_or(Error::NotFound)?;
    loop {
        match below[at].parent {
            TOP => {
                mem::push(&mut up, root.clone())?;
                return Ok(up);
            }
            parent => {
                mem::push(&mut up, below[parent].node.clone())?;
                at = parent;
            }
        }
    }
}

/// Makes in the tree `root` is the root of a copy of each node of
/// `below`, which lists another tree's, and returns them in the same
/// order.
fn copy_nodes(below: &[Beneath], root: &NodeRef) -> Result<KVec<NodeRef>> {
    let mut copies: KVec<NodeRef> = mem::vec_with_capacity(below.len())?;
    for item in below {
        let into = if item.parent == TOP { root.clone() } else { copies[item.parent].clone() };
        let (name, access) = (item.name()?, item.node.access());
        let copy = match item.node.kind() {
            Kind::Symlink => {
                let target = crate::link_target(&*item.node)?;
                let target = core::str::from_utf8(&target).map_err(|_| Error::BadName)?;
                into.make_link(name, target, access)?
            }
            kind @ (Kind::CharDevice | Kind::BlockDevice) => {
                into.make_node(name, kind, 0, access)?
            }
            kind => into.create(name, kind, access)?,
        };
        // Room was made above.
        let _ = copies.push_within_capacity(copy);
    }
    Ok(copies)
}

/// A view's node for the place of `kind` that is attached to the name
/// `name` of `here`: a directory of the view for a directory, and for
/// a file or a device node, a node of its kind. A device's place has no
/// device: were it ever opened rather than crossed, no_device.
fn placeholder(here: &NodeRef, name: &str, kind: Kind) -> Result<NodeRef> {
    let mode = if kind == Kind::Directory { 0o555 } else { 0o444 };
    let access = Access { owner: 0, group: 0, mode };
    match kind {
        Kind::CharDevice | Kind::BlockDevice => here.make_node(name, kind, 0, access),
        _ => here.create(name, kind, access),
    }
}

/// The kind of `what` if a view may attach it: a directory, a file or a
/// device node.
fn attachable_kind(what: &Location) -> Result<Kind> {
    match what.node.kind() {
        kind @ (Kind::Directory | Kind::File | Kind::CharDevice | Kind::BlockDevice) => Ok(kind),
        _ => Err(Error::NotSupported),
    }
}

/// [`Vfs::attach`], or with `names` [`Vfs::attach_names`].
///
/// [`Vfs::attach`]: crate::mount::Vfs::attach
/// [`Vfs::attach_names`]: crate::mount::Vfs::attach_names
fn attach_as(
    vfs: &Vfs,
    dir: &Location,
    path: &str,
    what: &Location,
    who: &Who,
    flags: AttachFlags,
    names: Option<&[&str]>,
) -> Result<()> {
    let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
    let kind = attachable_kind(what)?;
    if what.in_view() || what.mount.is_detached() {
        return Err(Error::NotSupported);
    }
    if !view.same_name(who) || (view.bypass && !who.bypass) {
        return Err(Error::NotPermitted);
    }
    // Wrapped before anything is made, so that a refusal leaves the
    // view as it was.
    let node = match names {
        Some(names) => Named::make(what.node.clone(), names)?,
        None => what.node.clone(),
    };
    let mut lists = Lists::write(&dir.mount)?;
    lists.attached.try_reserve(1).map_err(|_| Error::NoMemory)?;
    let on = lists.place(vfs, dir, path, |at, name| placeholder(at, name, kind))?;
    let mut at = what.clone();
    at.node = node;
    let seq = lists.next_seq();
    // The bit first, as for a mount: a walk that finds it clear has
    // not seen the place either.
    dir.mount.cover(address(&on));
    let _ = lists.attached.push_within_capacity((on, Attached::made(at, flags, seq)));
    Ok(())
}

/// [`Vfs::bind_over`], or with `recursive` [`Vfs::rbind_over`].
///
/// [`Vfs::bind_over`]: crate::mount::Vfs::bind_over
/// [`Vfs::rbind_over`]: crate::mount::Vfs::rbind_over
fn bind_as(
    vfs: &Vfs,
    dir: &Location,
    path: &str,
    from: &Location,
    who: &Who,
    flags: AttachFlags,
    recursive: bool,
) -> Result<()> {
    let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
    if !view.same_name(who) || (view.bypass && !who.bypass) {
        return Err(Error::NotPermitted);
    }
    // What a view takes of another's is read before this one's lists are
    // locked: two views' locks are never held together.
    let of_another = from.in_view() && !MountRef::ptr_eq(&from.mount, &dir.mount);
    let early = if of_another {
        let source = from.mount.view.as_ref().ok_or(Error::NotSupported)?;
        if !source.same_name_as(view) {
            return Err(Error::NotPermitted);
        }
        Some(Lists::read(&from.mount)?.plan(from, recursive)?)
    } else {
        None
    };
    let mut lists = Lists::write(&dir.mount)?;
    let plan = match early {
        Some(plan) => plan,
        None => lists.plan(from, recursive)?,
    };
    let kind = attachable_kind(&plan.place)?;
    if plan.place.mount.is_detached() || (kind != Kind::Directory && !plan.below.is_empty()) {
        return Err(Error::NotSupported);
    }
    lists.replay(vfs, dir, path, Placement::Over, &plan, flags)
}
