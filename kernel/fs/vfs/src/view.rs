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
//! place beneath it. Nothing is ever detached: a view goes when the last
//! capability to it does.
//!
//! A folder of the view may lie over a directory of the tree (ADR 0640),
//! as a container's root lies over its root filesystem: a name the view
//! does not have there is the directory's, new names are made in the
//! directory, and the folder shows the directory's status. The view's own
//! names come first, as mounts lie on top on Linux.
//!
//! [`Vfs::walk`]: crate::mount::Vfs

use radix_sync::Mutex;

use crate::mem::{self, KVec};
use crate::mount::{Location, Mount, Vfs};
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

/// What a view attaches, and the name it acts for.
pub struct View {
    /// The id its maker gave it: the kernel's, from the count of its
    /// spaces' ids, which a Linux program whose root it is sees as its
    /// mount namespace's (ADR 0634).
    id: u64,
    /// The user, group and other groups of the name it acts for.
    user: u32,
    group: u32,
    groups: KVec<u32>,
    /// Whether it was made with the bypass right.
    bypass: bool,
    /// The places attached, each with the view's node it is on: kept so
    /// that the node, whose address finds it, stays while the view does.
    attached: Mutex<KVec<(NodeRef, Location)>>,
    /// The directories under the view's folders, each with its folder
    /// (ADR 0640). Taken after `attached` when both are.
    unders: Mutex<KVec<(NodeRef, Location)>>,
}

impl View {
    /// The id its maker gave it.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The place attached on the view's node at `address`, if any.
    pub(crate) fn attached(&self, address_of: usize) -> Option<Location> {
        let attached = self.attached.lock();
        attached.iter().find(|(on, _)| address(on) == address_of).map(|(_, at)| at.clone())
    }

    /// The directory under the view's folder at `address_of`, if any.
    pub(crate) fn under(&self, address_of: usize) -> Option<Location> {
        let unders = self.unders.lock();
        unders.iter().find(|(on, _)| address(on) == address_of).map(|(_, at)| at.clone())
    }

    /// Whether `who` acts for the name the view does.
    fn same_name(&self, who: &Who) -> bool {
        who.user == self.user && who.group == self.group && who.groups == &self.groups[..]
    }
}

impl crate::mount::Vfs {
    /// Makes an empty view acting for `who`'s name, and with the bypass
    /// right if `who` has it, whose id is `id`; returns its root.
    pub fn make_view(&self, who: &Who, id: u64) -> Result<Location> {
        let fs: FsRef = Tmpfs::new(VIEW_BYTES, VIEW_FILES, 0o555)?;
        let mut groups = mem::vec_with_capacity(who.groups.len())?;
        for &group in who.groups {
            let _ = groups.push_within_capacity(group);
        }
        let view = View {
            id,
            user: who.user,
            group: who.group,
            groups,
            bypass: who.bypass,
            attached: Mutex::new(mem::vec()),
            unders: Mutex::new(mem::vec()),
        };
        let mount = Mount::of_view(fs, view)?;
        let root = mount.fs.root();
        Ok(Location::new(mount, root))
    }

    /// Attaches `what`, a directory, a file or a device node, at `path`
    /// beneath `dir`, a directory of a view, making the view's directories
    /// on the way: read-only if `read_only`. `who` is the name `what` was
    /// reached for, which must be the view's, with the bypass right if the
    /// view has it ([`Error::NotPermitted`]). Fails with
    /// [`Error::NotSupported`] if `dir` is not a view's or `what` cannot
    /// be attached (a view's own, a pipe's or a socket's, a link),
    /// [`Error::Exists`] if the name is taken, and [`Error::InUse`] if the
    /// path goes through a place attached already.
    pub fn attach(
        &self,
        dir: &Location,
        path: &str,
        what: &Location,
        who: &Who,
        read_only: bool,
    ) -> Result<()> {
        attach_as(self, dir, path, what, who, read_only, None)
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
        read_only: bool,
        names: &[&str],
    ) -> Result<()> {
        attach_as(self, dir, path, what, who, read_only, Some(names))
    }

    /// Puts the directory `what` under the view's folder at `path` beneath
    /// `dir`, a directory of a view, making it and the folders on the way,
    /// or under `dir` itself for `.` (ADR 0640): a name the folder does
    /// not have is then the directory's, new names are made in it, and
    /// the folder shows its status. Read-only if `read_only`. The same
    /// rules as [`Vfs::attach`] hold for `who`. Fails with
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
        read_only: bool,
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
        let attached = view.attached.lock();
        let mut unders = view.unders.lock();
        let folder = if path::components(path).all(|c| matches!(c, Ok(Component::Current))) {
            if attached.iter().any(|(on, _)| address(on) == address(&dir.node)) {
                return Err(Error::InUse);
            }
            dir.node.clone()
        } else {
            place(self, &attached, &mut unders, dir, path, |at, name| {
                at.create(name, Kind::Directory, Access { owner: 0, group: 0, mode: 0o555 })
            })?
        };
        if unders.iter().any(|(on, _)| address(on) == address(&folder)) {
            return Err(Error::Exists);
        }
        unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
        let mut at = what.clone();
        at.read_only = at.read_only || read_only;
        let _ = unders.push_within_capacity((folder, at));
        Ok(())
    }

    /// Syncs the filesystem of each place attached to the view `dir` is
    /// in, as sync(2) on a program whose root is a view means them;
    /// returns the first error.
    pub fn sync_view(&self, dir: &Location) -> Result<()> {
        let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
        // Copied out: a sync takes long, and the lock is the view's.
        let places = {
            let attached = view.attached.lock();
            let mut places = mem::vec_with_capacity(attached.len())?;
            for (_, at) in attached.iter() {
                let _ = places.push_within_capacity(at.mount.clone());
            }
            places
        };
        let mut first = Ok(());
        for (i, mount) in places.iter().enumerate() {
            // Each filesystem once, however many places are on it.
            if places[..i].iter().any(|m| crate::KArc::ptr_eq(&m.fs, &mount.fs)) {
                continue;
            }
            let synced = mount.fs.sync();
            if first.is_ok() {
                first = synced;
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
        let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
        if target.is_empty() || target.contains('\0') {
            return Err(Error::BadName);
        }
        if target.len() > crate::PATH_MAX {
            return Err(Error::NameTooLong);
        }
        let attached = view.attached.lock();
        let mut unders = view.unders.lock();
        place(self, &attached, &mut unders, dir, path, |at, name| {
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
/// `cursor`: the directory's names that the folder does not have, then
/// the folder's own, whose cursors start at [`OWN`] (ADR 0640). `who`
/// must be able to read the directory, as the folder shows its status.
pub(crate) fn list_over(
    who: &Who,
    at: &Location,
    under: &Location,
    cursor: u64,
    f: ListFn<'_>,
) -> Result<()> {
    who.check(&*under.node, want::READ)?;
    if cursor < OWN {
        // Copied out, so that the folder's lock is not held while the
        // directory lists: each name and a NUL.
        let mut own: KVec<u8> = mem::vec();
        let mut short = false;
        at.node.list(0, &mut |_, name, _| {
            short =
                mem::extend(&mut own, name.as_bytes()).is_err() || mem::push(&mut own, 0).is_err();
            !short
        })?;
        if short {
            return Err(Error::NoMemory);
        }
        let mut stopped = false;
        under.node.list(cursor, &mut |after, name, kind| {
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
    read_only: bool,
    names: Option<&[&str]>,
) -> Result<()> {
    let view = dir.mount.view.as_ref().ok_or(Error::NotSupported)?;
    let kind @ (Kind::Directory | Kind::File | Kind::CharDevice | Kind::BlockDevice) =
        what.node.kind()
    else {
        return Err(Error::NotSupported);
    };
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
    let mode = if kind == Kind::Directory { 0o555 } else { 0o444 };
    let mut attached = view.attached.lock();
    let mut unders = view.unders.lock();
    attached.try_reserve(1).map_err(|_| Error::NoMemory)?;
    let on = place(vfs, &attached, &mut unders, dir, path, |at, name| {
        let access = Access { owner: 0, group: 0, mode };
        match kind {
            // A device's place is a node of its kind with no device:
            // were it ever opened rather than crossed, no_device.
            Kind::CharDevice | Kind::BlockDevice => at.make_node(name, kind, 0, access),
            _ => at.create(name, kind, access),
        }
    })?;
    let mut at = what.clone();
    at.node = node;
    at.read_only = at.read_only || read_only;
    // The bit first, as for a mount: a walk that finds it clear has
    // not seen the place either.
    dir.mount.cover(address(&on));
    let _ = attached.push_within_capacity((on, at));
    Ok(())
}

/// Makes the last name of `path` beneath `dir` with `make`, and the
/// view's directories before it, under the view's locks, whose lists of
/// places and of directories under its folders `attached` and `unders`
/// are. A folder made in one with a directory under it gets that
/// directory's of the same name under it, if it has one (ADR 0640).
/// Returns the node made.
fn place(
    vfs: &Vfs,
    attached: &[(NodeRef, Location)],
    unders: &mut KVec<(NodeRef, Location)>,
    dir: &Location,
    path: &str,
    make: impl FnOnce(&NodeRef, &str) -> Result<NodeRef>,
) -> Result<NodeRef> {
    let is_place = |node: &NodeRef| attached.iter().any(|(on, _)| address(on) == address(node));
    let mut here = dir.node.clone();
    if is_place(&here) {
        return Err(Error::InUse);
    }
    let mut components = path::components(path).peekable();
    let mut last = None;
    while let Some(component) = components.next() {
        match component? {
            Component::Current => {}
            Component::Parent => return Err(Error::BadName),
            Component::Name(name) if components.peek().is_none() => last = Some(name),
            Component::Name(name) => {
                here = match here.lookup(name) {
                    Ok(node) if is_place(&node) => return Err(Error::InUse),
                    Ok(node) if node.kind() == Kind::Directory => node,
                    Ok(_) => return Err(Error::NotDirectory),
                    Err(Error::NotFound) => {
                        let below = unders
                            .iter()
                            .find(|(on, _)| address(on) == address(&here))
                            .map(|(_, at)| at.clone());
                        let below = match below.map(|at| (at.node.lookup(name), at)) {
                            Some((Ok(node), at)) if node.kind() == Kind::Directory => {
                                unders.try_reserve(1).map_err(|_| Error::NoMemory)?;
                                Some(vfs.cross(at.beneath(node)))
                            }
                            _ => None,
                        };
                        let made = here.create(
                            name,
                            Kind::Directory,
                            Access { owner: 0, group: 0, mode: 0o555 },
                        )?;
                        if let Some(below) = below {
                            let _ = unders.push_within_capacity((made.clone(), below));
                        }
                        made
                    }
                    Err(err) => return Err(err),
                };
            }
        }
    }
    let name = last.ok_or(Error::BadName)?;
    if here.lookup(name).is_ok() {
        return Err(Error::Exists);
    }
    make(&here, name)
}
