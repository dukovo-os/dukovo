// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `mount`, `umount2`, `pivot_root` and `chroot` for a program in a view
//! (ADR 0639): each reads its paths, checks Linux's privilege rules and
//! calls the views' own cores in the kernel's memory (`radix_vfs::view`),
//! as radix-directory(2)'s `attach_over`, `detach` and `copy_view` do,
//! which the root's capability needs the control right for and a
//! container's program does not hold.
//!
//! A path is looked up as Linux's lookup does, from the process's root, or
//! from its working directory's path if relative, and what it leads to is
//! named by the canonical path it has in the view ([`canonical`]): every
//! symbolic link followed on the way (at most 40, ELOOP), `..` taken after
//! the link before it, ENOENT or ENOTDIR as a lookup gives them. So a bind
//! onto `/lib/modules` attaches at `usr/lib/modules` where `/lib` is a link
//! to `usr/lib`. The last name is not followed for `umount2` with
//! `UMOUNT_NOFOLLOW`. A mount at the root of the view itself is EBUSY.
//!
//! The caller needs CAP_SYS_ADMIN over the user map that owns its mount
//! namespace (`super::namespaces::mount_owner`), which is its own for a
//! container's program, and no process outside every map has any: EPERM,
//! after the lookup of the target and `MS_NOUSER`'s EINVAL, and before
//! anything else is checked, as Linux's `may_mount` is.

use alloc::sync::Arc;
use alloc::vec::Vec;

use radix_abi::directory::PathFlags;
use radix_abi::startup::SLOT_ROOT;
use radix_cap::Rights;
use radix_linux::credentials::CAP_SYS_CHROOT;
use radix_linux::errno::{
    EACCES, EBUSY, EINVAL, ELOOP, ENAMETOOLONG, ENOENT, ENOMEM, ENOTDIR, EPERM,
};
use radix_linux::mounts::{self, FsType, Op};
use radix_mm::Kmalloc;
use radix_vfs::mount::Location;
use radix_vfs::view::AttachFlags;
use radix_vfs::{Kind, PATH_MAX, SliceMut, Who, want};

use super::namespaces::{self, mount_errno};
use super::{Error, Result, fail, kmalloc, paths};
use crate::fs::{self, FileObject, FileRef};
use crate::user::UserRef;
use crate::user::files::{resolve, usable_rights, vfs, who};
use crate::user::memberships::MountSpace;
use crate::user::objects;
use crate::user::users::Caller;

/// The longest a filesystem type's name may be.
const TYPE_MAX: usize = 4095;

/// The root of a process: its capability's rights that the caller may use,
/// and the directory.
struct Root {
    rights: Rights,
    file: FileRef,
}

fn root(user: &UserRef) -> Result<Root> {
    let (cap, file) =
        objects::directory(user.cspace, SLOT_ROOT, Rights::NONE).map_err(Error::Native)?;
    Ok(Root { rights: usable_rights(&cap, &file), file })
}

/// An error of a view call, as the errno it stands for.
fn refused(err: radix_vfs::Error) -> Error {
    Error::Errno(mount_errno(err))
}

/// The canonical path in the view of the path `raw`, as given to a call
/// (relative to the working directory unless it starts with `/`): the names
/// from the root, joined by `/` (none for the root itself), as the view's
/// lookup leads to it for `who` ([`radix_vfs::mount::Vfs::real_path_of`]),
/// with the last name's link followed if `follow`.
fn canonical(
    user: &UserRef,
    root: &Root,
    who: &Who,
    raw: &[u8],
    follow: bool,
) -> Result<Vec<u8, Kmalloc>> {
    if raw.is_empty() {
        return fail(ENOENT);
    }
    let place = paths::place(user, paths::AT_FDCWD, raw, false)?;
    let mut out =
        radix_mm::bytes::zeroed(PATH_MAX + 1, kmalloc()).map_err(|_| Error::Errno(ENOMEM))?;
    let found = vfs()
        .map_err(Error::Native)?
        .real_path_of(who, &root.file.at, text(&place.path)?, follow, &mut SliceMut(&mut out))
        .map_err(|err| Error::Native(fs::status(err)))?;
    if found > PATH_MAX {
        return fail(ENAMETOOLONG);
    }
    // The root itself is `.`.
    out.truncate(if out[..found] == *b"." { 0 } else { found });
    Ok(out)
}

/// [`canonical`] of the path the string at `address` holds.
fn path_at(
    user: &UserRef,
    root: &Root,
    who: &Who,
    address: u64,
    follow: bool,
) -> Result<Vec<u8, Kmalloc>> {
    canonical(user, root, who, &paths::read(address)?, follow)
}

/// `path` as the views take it.
fn text(path: &[u8]) -> Result<&str> {
    core::str::from_utf8(path).map_err(|_| Error::Errno(ENOENT))
}

/// The place `path` leads to, links followed unless `no_follow`: ENOENT,
/// ENOTDIR and ELOOP as a walk has them. The root for an empty path.
fn find(root: &Root, who: &Who, path: &[u8], no_follow: bool) -> Result<Location> {
    let path = if path.is_empty() { "." } else { text(path)? };
    let flags = if no_follow { PathFlags::NO_FOLLOW } else { PathFlags::NONE };
    resolve(who, &root.file.at, path, flags).map_err(Error::Native)
}

/// Whether the caller may mount: CAP_SYS_ADMIN over the user map that owns
/// its mount namespace.
fn may_mount(user: &UserRef) -> Result<()> {
    let owner = namespaces::mount_owner(&user.process).map_err(|()| Error::Errno(EPERM))?;
    if namespaces::admin_over(user, owner.as_ref()) { Ok(()) } else { fail(EPERM) }
}

/// Whether `path` is `at` or lies beneath it.
fn within(path: &[u8], at: &[u8]) -> bool {
    path.starts_with(at) && (path.len() == at.len() || path[at.len()] == b'/')
}

/// The string at `address`, if it is not 0: at most `TYPE_MAX` bytes.
fn string(address: u64) -> Result<Option<Vec<u8, Kmalloc>>> {
    if address == 0 {
        return Ok(None);
    }
    paths::read_string(address, TYPE_MAX).map(Some)
}

/// `mount(source, target, fstype, flags, data)`: what `flags` ask
/// ([`mounts::classify_mount`]), at `target`, which must exist.
///
/// - A bind (`MS_BIND`, `MS_REC`) attaches what `source` leads to over
///   the target; EINVAL if the source is empty or, for a plain bind, a
///   place with locked attachments beneath it.
/// - `MS_REMOUNT | MS_BIND` makes the attachment at the target read-only
///   or writable again (EINVAL if it is none; EPERM for a locked
///   read-only one, or one bound from a read-only place, made writable);
///   `MS_REMOUNT` alone, which changes a filesystem's own flags, is EPERM.
/// - `MS_SHARED`, `MS_PRIVATE`, `MS_SLAVE` and `MS_UNBINDABLE` are taken
///   at the root of the view or an attachment, and do nothing: no mount
///   propagates here.
/// - `MS_MOVE` attaches the tree at `source`, an attachment that is not
///   locked, at the target and takes it from where it was; ELOOP for a
///   target within the source.
/// - Otherwise `fstype`, which is EINVAL if missing: `tmpfs` is a memory
///   filesystem of its own; `proc`, `sysfs` and `cgroup2` are the process's
///   own `/proc`, `/sys` and `/sys/fs/cgroup` as its view shows them, as
///   linuxd serves them (EPERM when it shows none, or when attachments over
///   it are locked, which a fresh mount would show past: Linux's
///   `mount_too_revealing`); any other type, `mqueue` and block devices
///   among them, is EPERM. The data is not read.
pub fn mount(
    user: &UserRef,
    source: u64,
    target: u64,
    fstype: u64,
    flags: u64,
    _data: u64,
) -> Result<u64> {
    let source = string(source)?;
    let fstype = string(fstype)?;
    let root = root(user)?;
    let me = Caller::new();
    let who = who(&me, root.rights, &root.file).map_err(Error::Native)?;
    let at = path_at(user, &root, &who, target, true)?;
    let place = find(&root, &who, &at, false)?;
    // In `path_mount`'s order: `MS_NOUSER`, then the privilege, then what
    // the other flags ask.
    mounts::check_flags(flags).map_err(Error::Errno)?;
    may_mount(user)?;
    let op = mounts::classify_mount(flags).map_err(Error::Errno)?;
    let view = &root.file.at;
    let vfs = vfs().map_err(Error::Native)?;
    let path = text(&at)?;
    match op {
        Op::Propagation => {
            // Linux asks for the root of a mount: of the view itself, or an
            // attachment's.
            if !at.is_empty() {
                vfs.attachment_state(view, path).map_err(|_| Error::Errno(EINVAL))?;
            }
        }
        Op::Remount => {
            if !at.is_empty() {
                vfs.attachment_state(view, path).map_err(|_| Error::Errno(EINVAL))?;
            }
            return fail(EPERM);
        }
        Op::Reconfigure { read_only } => {
            vfs.remount(view, path, read_only).map_err(refused)?;
        }
        Op::Bind { recursive } => {
            let from = source_place(user, &root, &who, source)?;
            if at.is_empty() {
                return fail(EBUSY);
            }
            let flags = AttachFlags::default();
            if recursive {
                vfs.rbind_over(view, path, &from, &who, flags)
            } else {
                vfs.bind_over(view, path, &from, &who, flags)
            }
            .map_err(refused)?;
        }
        Op::Move => move_attachment(user, &root, &who, source, &at)?,
        Op::New { read_only } => {
            let kind = fstype.ok_or(Error::Errno(EINVAL))?;
            if place.node.kind() != Kind::Directory {
                return fail(ENOTDIR);
            }
            if at.is_empty() {
                return fail(EBUSY);
            }
            let flags = AttachFlags { read_only, locked: false };
            match mounts::fs_type(&kind) {
                FsType::Tmpfs => {
                    let domain = user.process.account().domain().clone();
                    let (node, mount) =
                        fs::shm::apart(0, domain).map_err(|err| Error::Native(fs::status(err)))?;
                    let made = Location::new(mount, node);
                    vfs.attach_over(view, path, &made, &who, flags).map_err(refused)?;
                }
                FsType::Proc => served(&root, &who, "proc", path, flags)?,
                FsType::Sysfs => served(&root, &who, "sys", path, flags)?,
                FsType::Cgroup2 => served(&root, &who, "sys/fs/cgroup", path, flags)?,
                FsType::Mqueue | FsType::Other => return fail(EPERM),
            }
        }
    }
    Ok(0)
}

/// The place `source`, a path as the program gave it, leads to: EINVAL for
/// none.
fn source_place(
    user: &UserRef,
    root: &Root,
    who: &Who,
    source: Option<Vec<u8, Kmalloc>>,
) -> Result<Location> {
    let source = source.filter(|source| !source.is_empty()).ok_or(Error::Errno(EINVAL))?;
    find(root, who, &canonical(user, root, who, &source, true)?, false)
}

/// Mounts at `path` what the process's view shows at `served`, `/proc`,
/// `/sys` or `/sys/fs/cgroup`: the filesystem its linuxd serves for them,
/// attached again.
fn served(root: &Root, who: &Who, served: &str, path: &str, flags: AttachFlags) -> Result<()> {
    // The view has none of its own to show: EPERM.
    let Ok(from) = resolve(who, &root.file.at, served, PathFlags::NONE) else {
        return fail(EPERM);
    };
    match vfs().map_err(Error::Native)?.bind_over(&root.file.at, path, &from, who, flags) {
        Ok(()) => Ok(()),
        // Attachments over it that are locked, which a new mount would show
        // past.
        Err(radix_vfs::Error::InvalidArgument) => fail(EPERM),
        Err(err) => Err(refused(err)),
    }
}

/// `mount --move`: the attachment at `source` goes to `at`. Everything
/// attached beneath it goes too.
fn move_attachment(
    user: &UserRef,
    root: &Root,
    who: &Who,
    source: Option<Vec<u8, Kmalloc>>,
    at: &[u8],
) -> Result<()> {
    let source = source.filter(|source| !source.is_empty()).ok_or(Error::Errno(EINVAL))?;
    let from_path = canonical(user, root, who, &source, true)?;
    let from = find(root, who, &from_path, false)?;
    let (view, vfs) = (&root.file.at, vfs().map_err(Error::Native)?);
    // The root of the view is no attachment's, and a mount does not move
    // into itself.
    if from_path.is_empty() {
        return fail(EINVAL);
    }
    let state = vfs.attachment_state(view, text(&from_path)?).map_err(|_| Error::Errno(EINVAL))?;
    // A locked mount stays where it is, and the lazy detach after the copy
    // would leave a locked one on top of it behind.
    if state.flags.locked || state.locked_on_top {
        return fail(EINVAL);
    }
    if at.is_empty() {
        return fail(EBUSY);
    }
    if within(at, &from_path) {
        return fail(ELOOP);
    }
    let flags = AttachFlags { read_only: state.flags.read_only, locked: false };
    vfs.rbind_over(view, text(at)?, &from, who, flags).map_err(refused)?;
    if let Err(err) = vfs.detach(view, text(&from_path)?, true) {
        // Put back what was copied: none of it is shown from two places.
        let _ = vfs.detach(view, text(at)?, true);
        return Err(refused(err));
    }
    Ok(())
}

/// `umount2(target, flags)`: takes away the attachment at `target`, in
/// Linux's order of checks (`can_umount`).
///
/// - EINVAL: a flag it does not take or `MNT_EXPIRE`
///   ([`mounts::classify_umount`]); a target that is no attachment's, which
///   the view's root is not, or is locked (Linux's `MNT_LOCKED`).
/// - EPERM: no CAP_SYS_ADMIN over the namespace's map; and then, for a
///   mount that may go, `MNT_FORCE`, which Linux asks CAP_SYS_ADMIN in the
///   machine's own map for.
/// - EBUSY: attachments lie on top of it beneath the target, unless
///   `MNT_DETACH`, which takes them too.
///
/// The root of the view is none, but for the old root `pivot_root(".",
/// ".")` left on top of the new one: `MNT_DETACH` drops it (0), and without
/// it the call is EBUSY.
pub fn umount2(user: &UserRef, target: u64, flags: u64) -> Result<u64> {
    let how = mounts::classify_umount(flags).map_err(Error::Errno)?;
    let root = root(user)?;
    let me = Caller::new();
    let who = who(&me, root.rights, &root.file).map_err(Error::Native)?;
    let at = path_at(user, &root, &who, target, !how.no_follow)?;
    may_mount(user)?;
    if at.is_empty() {
        return drop_stacked(user, how);
    }
    let vfs = vfs().map_err(Error::Native)?;
    let view = &root.file.at;
    let state = vfs.attachment_state(view, text(&at)?).map_err(|_| Error::Errno(EINVAL))?;
    // Locked: Linux says so with EINVAL, before it asks for the force.
    if state.flags.locked {
        return fail(EINVAL);
    }
    if how.force && !namespaces::admin_over(user, None) {
        return fail(EPERM);
    }
    match vfs.detach(view, text(&at)?, how.detach) {
        Ok(()) => Ok(0),
        Err(radix_vfs::Error::NotPermitted) => fail(EINVAL),
        Err(err) => Err(refused(err)),
    }
}

/// `umount2` of the root of the view: it is the old root a
/// `pivot_root(".", ".")` stacked, if one did, which only `MNT_DETACH`
/// takes (EBUSY if not); EINVAL if none did.
fn drop_stacked(user: &UserRef, how: mounts::Umount) -> Result<u64> {
    if user.process.mount_space().is_none_or(|space| space.stacked_old.is_none()) {
        return fail(EINVAL);
    }
    if how.force && !namespaces::admin_over(user, None) {
        return fail(EPERM);
    }
    if !how.detach {
        return fail(EBUSY);
    }
    user.process
        .change_memberships(|now| {
            let mut record = now.clone();
            if let Some(space) = &mut record.mount {
                space.stacked_old = None;
            }
            Ok(record)
        })
        .map_err(Error::Native)?;
    Ok(0)
}

/// Notes the working directory text a root that moved to `new` leaves the
/// caller's: a path from the old root, which is the root of the view itself
/// when empty. `put_old` is where the old root is attached beneath the new
/// one, if it is ([`mounts::directory_after`]).
fn move_directory(user: &UserRef, new: &[u8], put_old: Option<&[u8]>) -> Result<()> {
    let held = user.process.posix.lock().directory.clone();
    let cwd = held.as_ref().map_or(&b"/"[..], |held| &held[..]);
    let room = cwd.len() + put_old.map_or(0, <[u8]>::len) + 2;
    let mut out = radix_mm::bytes::zeroed(room, kmalloc()).map_err(|_| Error::Errno(ENOMEM))?;
    let len = mounts::directory_after(cwd, new, put_old, &mut out).map_err(Error::Errno)?;
    if crate::user::posix::set_directory(&user.process, &out[..len]) {
        Ok(())
    } else {
        fail(ENOMEM)
    }
}

/// `pivot_root(new_root, put_old)`: the caller's root becomes a copy of
/// the attachment at `new_root`, with the old root attached at `put_old`
/// in it, which the process and the programs it starts from now see; other
/// processes keep theirs. Its working directory's text is made right for
/// the new root ([`mounts::directory_after`]): at or beneath `new_root`
/// without its path, elsewhere beneath `put_old`, where the old tree is.
///
/// - EPERM: no CAP_SYS_ADMIN over the namespace's map, before any lookup.
/// - ENOENT, ENOTDIR, ELOOP: the paths, which must be directories.
/// - EBUSY: `new_root` is the root; the old root of a `pivot_root(".",
///   ".")` is still stacked on the root, which the process's root has to
///   be rid of first (`umount2`).
/// - EINVAL: `new_root` is no attachment's or is locked, `put_old` is not
///   at or beneath it, or the process's root is not the root of its mount
///   namespace.
///
/// With `put_old` the same place as `new_root`, as runc and crun call it
/// (`chdir(rootfs)`, `pivot_root(".", ".")`), the old root is attached
/// nowhere: it lies on top of the new one, no name reaches it, and
/// `umount2` of the root with `MNT_DETACH` lets go of it
/// ([`MountSpace::stacked_old`]).
pub fn pivot_root(user: &UserRef, new_root: u64, put_old: u64) -> Result<u64> {
    may_mount(user)?;
    let root = root(user)?;
    let me = Caller::new();
    let who = who(&me, root.rights, &root.file).map_err(Error::Native)?;
    let new = path_at(user, &root, &who, new_root, true)?;
    let old = path_at(user, &root, &who, put_old, true)?;
    let new_place = find(&root, &who, &new, false)?;
    let old_place = find(&root, &who, &old, false)?;
    for place in [&new_place, &old_place] {
        if place.node.kind() != Kind::Directory {
            return fail(ENOTDIR);
        }
    }
    if new.is_empty() {
        return fail(EBUSY);
    }
    let vfs = vfs().map_err(Error::Native)?;
    if !root.file.at.is_view_root() {
        return fail(EINVAL);
    }
    let state =
        vfs.attachment_state(&root.file.at, text(&new)?).map_err(|_| Error::Errno(EINVAL))?;
    let stacked = old == new;
    if state.flags.locked || !(stacked || within(&old, &new)) {
        return fail(EINVAL);
    }
    // One old root is on top of the root already; no second is stacked.
    if stacked && user.process.mount_space().is_some_and(|space| space.stacked_old.is_some()) {
        return fail(EBUSY);
    }
    let own = user.process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    let owner = own.as_ref().map_or(0, |map| map.id);
    let was = root.file.at.mount.view_owner().unwrap_or(0);
    let id = crate::user::memberships::next_id();
    let beneath = if stacked { None } else { Some(&old[new.len() + 1..]) };
    let made = match beneath {
        None => vfs.pivot_root_over(&root.file.at, &new_place, was != owner, id, owner),
        Some(beneath) => {
            vfs.pivot_root(&root.file.at, &new_place, text(beneath)?, was != owner, id, owner)
        }
    }
    .map_err(refused)?;
    let file = FileObject::new(made.clone(), root.file.name.clone()).ok_or(Error::Errno(ENOMEM))?;
    let space = MountSpace {
        root: made,
        owner: own,
        chroot: None,
        stacked_old: stacked.then(|| root.file.at.clone()),
    };
    namespaces::put_root(user, &file, root.rights, Some(space))?;
    move_directory(user, &new, beneath)?;
    Ok(0)
}

/// `chroot(path)`: the caller's root becomes the place at `path`, a
/// directory it may search; its mount namespace stays the one it is in,
/// and a copy of the namespace puts it at the same path
/// ([`MountSpace::chroot`]). Its working directory's text is made right for
/// the new root: at or beneath `path` without its path, and `/` elsewhere,
/// as `chdir(dir); chroot(".")` needs.
///
/// - ENOENT, ENOTDIR, ELOOP, EACCES: the walk to it, and the permission
///   to search it.
/// - EPERM without CAP_SYS_CHROOT in the user map the process is in.
pub fn chroot(user: &UserRef, path: u64) -> Result<u64> {
    let root = root(user)?;
    let me = Caller::new();
    let who = who(&me, root.rights, &root.file).map_err(Error::Native)?;
    let at = path_at(user, &root, &who, path, true)?;
    let place = find(&root, &who, &at, false)?;
    if place.node.kind() != Kind::Directory {
        return fail(ENOTDIR);
    }
    who.check(&*place.node, want::EXECUTE).map_err(|_| Error::Errno(EACCES))?;
    let own = user.process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    if !namespaces::capable_over(user, own.as_ref(), CAP_SYS_CHROOT) {
        return fail(EPERM);
    }
    let file = FileObject::new(place, root.file.name.clone()).ok_or(Error::Errno(ENOMEM))?;
    // The namespace's root is kept: the process's own is no longer it. Its
    // path is where the `chroot`s led, each from the root before it.
    let mut space =
        user.process.mount_space().unwrap_or_else(|| MountSpace::of(root.file.at.clone(), None));
    let before = space.chroot.as_deref().map_or(&[][..], |before| &before[..]);
    let led = paths::joined(before, &at)?;
    // `.` is the namespace's root itself.
    space.chroot = if led[..] == *b"." {
        None
    } else {
        Some(Arc::try_new_in(led, kmalloc()).map_err(|_| Error::Errno(ENOMEM))?)
    };
    namespaces::put_root(user, &file, root.rights, Some(space))?;
    move_directory(user, &at, None)?;
    Ok(0)
}
