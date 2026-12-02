// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Linux program's own namespaces (ADR 0634): the ids its
//! `/proc/self/ns` links show, the files opening one gives, their
//! `ioctl`s, and `setns`.
//!
//! A namespace Dukovo keeps apart for a process shows its space's id: its
//! number space (`pid`, `pid_for_children`), its user map (`user`), the
//! host name in its SLOT_HOST (`uts`), the memory filesystem of a view's
//! own that its System V calls reach (`ipc`, `super::ipc`), the view that
//! is its root (`mnt`), and its resource domain (`cgroup`). Every other
//! shows the machine's, by Linux's fixed id for it, as the root domain,
//! `net` and `time` always do: so tools that compare a process's links
//! with process 1's tell a container's programs from the machine's.
//!
//! Opening a link gives a namespace file (`crate::fs::namespace_file`),
//! whose inode number is the id; the table answers its `NS_GET_*`
//! requests. Only the process's own links are the kernel's
//! (`super::magic`); `setns` takes the namespace the process is in.

use alloc::vec::Vec;

use radix_abi::startup::SLOT_ROOT;
use radix_cap::Rights;
use radix_linux::errno::{EACCES, EBADF, EINVAL, ENOMEM, ENOTTY, EPERM};
use radix_linux::magic::{
    LINK_MAX, NS_GET_NSTYPE, NS_GET_OWNER_UID, NS_GET_PARENT, NS_GET_USERNS, Namespace, link,
};
use radix_mm::Kmalloc;

use super::files::{self, descriptor, into_free};
use super::{Error, Result, copy_out, fail, kmalloc, paths};
use crate::fs::namespace_file;
use crate::sched::ThreadRef;
use crate::user::UserRef;
use crate::user::objects::{self, Object};

/// The id `user`'s process's namespace `namespace` shows: its own space's
/// if it is in one, and the machine's otherwise.
pub fn id(user: &UserRef, namespace: Namespace) -> u64 {
    let own = match namespace {
        Namespace::Pid | Namespace::PidForChildren => {
            user.process.numbers().map(|space| space.id())
        }
        Namespace::User => user.process.credentials().inside.as_ref().map(|inside| inside.map.id),
        Namespace::Uts => crate::user::host::held(&user.process).map(|host| host.id()),
        Namespace::Ipc => super::ipc::namespace_id(user),
        Namespace::Mnt => root_view(user),
        Namespace::Cgroup => user.process.account().domain().namespace_id(),
        Namespace::Net | Namespace::Time | Namespace::TimeForChildren => None,
    };
    own.unwrap_or(namespace.machine_id())
}

/// The id of the view that is `user`'s process's root, if its root is a
/// view's (ADR 0215), as under `linux run` and in a container.
fn root_view(user: &UserRef) -> Option<u64> {
    let (_, root) = objects::directory(user.cspace, SLOT_ROOT, Rights::NONE).ok()?;
    root.at.mount.view_id()
}

/// What `readlink` gives for link `namespace`: `kind:[id]`.
pub fn target(user: &UserRef, namespace: Namespace) -> Result<Vec<u8, Kmalloc>> {
    let mut out = [0u8; LINK_MAX];
    let len = link(namespace, id(user, namespace), &mut out);
    let mut copied = Vec::new_in(kmalloc());
    radix_mm::bytes::extend(&mut copied, &out[..len]).map_err(|_| Error::Errno(ENOMEM))?;
    Ok(copied)
}

/// Opens link `namespace` of `user`'s process into its lowest free
/// descriptor, closed by `exec` if `close_on_exec`: its slot. A namespace
/// file is read only, as Linux's are to all but root (EACCES).
pub fn open(
    user: &UserRef,
    namespace: Namespace,
    read_only: bool,
    close_on_exec: bool,
) -> Result<u32> {
    if !read_only {
        return fail(EACCES);
    }
    let id = id(user, namespace);
    into_free(user, 0, |slot| {
        namespace_file::make(user, namespace, id, slot, close_on_exec)?;
        Ok(slot)
    })
}

/// Runs `f` on the slot of a file of link `namespace`, made for it and
/// closed after: for `stat`, which looks at a descriptor.
pub fn with_file<T>(
    me: &ThreadRef,
    user: &UserRef,
    namespace: Namespace,
    f: impl FnOnce(u32) -> Result<T>,
) -> Result<T> {
    let slot = open(user, namespace, true, true)?;
    let done = f(slot);
    files::delete(me, user, slot);
    done
}

/// The namespace and id of the namespace file in `slot`, if it holds one.
fn file_in(user: &UserRef, slot: u32) -> Option<(Namespace, u64)> {
    let cap = objects::capability(user.cspace, slot).ok()?;
    let Ok(Object::File(file)) = objects::object_of(&cap) else { return None };
    namespace_file::namespace_file_of(&file.at.node).map(|file| (file.kind(), file.id()))
}

/// The `NS_GET_*` requests on descriptor `fd`: ENOTTY for a descriptor
/// that holds no namespace file, as Linux answers for any other file.
///
/// - `NS_GET_NSTYPE` gives the namespace's `CLONE_NEW*` flag.
/// - `NS_GET_OWNER_UID`, of a user namespace, writes its owner's id as
///   the caller sees it: the inside id its map gives the map's maker, or 0
///   for the machine's; EINVAL for any other kind.
/// - `NS_GET_USERNS` gives a new descriptor of the caller's own user
///   namespace, which owns every other namespace it has; of a user
///   namespace it is EPERM, as the one that owns it is outside the
///   caller's (the machine's has none).
/// - `NS_GET_PARENT` of a PID or user namespace is EPERM for the same
///   reason, and EINVAL for any other kind.
pub fn ioctl(user: &UserRef, fd: u64, request: u32, argument: u64) -> Result<u64> {
    let slot = paths::slot_of(fd)?;
    if objects::capability(user.cspace, slot).is_err() {
        return fail(EBADF);
    }
    let Some((namespace, id)) = file_in(user, slot) else { return fail(ENOTTY) };
    let user_namespace = namespace == Namespace::User;
    let pid_namespace = matches!(namespace, Namespace::Pid | Namespace::PidForChildren);
    match request {
        NS_GET_NSTYPE => Ok(u64::from(namespace.clone_flag())),
        NS_GET_OWNER_UID if user_namespace => {
            let credentials = user.process.credentials();
            let owner = match credentials.inside.as_ref() {
                Some(inside) if inside.map.id == id => {
                    inside.map.map.user_inside(inside.map.map.owner)
                }
                _ => 0,
            };
            copy_out(argument, &owner.to_le_bytes())?;
            Ok(0)
        }
        NS_GET_USERNS if !user_namespace => {
            let id = self::id(user, Namespace::User);
            into_free(user, 0, |slot| {
                namespace_file::make(user, Namespace::User, id, slot, true)?;
                Ok(slot)
            })
            .map(descriptor)
        }
        NS_GET_USERNS => fail(EPERM),
        NS_GET_PARENT if user_namespace || pid_namespace => fail(EPERM),
        _ => fail(EINVAL),
    }
}

/// Whether `request` is one of [`ioctl`]'s.
pub fn is_request(request: u32) -> bool {
    matches!(request, NS_GET_USERNS | NS_GET_PARENT | NS_GET_NSTYPE | NS_GET_OWNER_UID)
}

/// `setns(fd, nstype)`: the namespace file in `fd` must be of a namespace
/// the process is in, which it stays in, and of the kind `nstype` names,
/// if it names one: EINVAL otherwise, as joining another is not given
/// here. A descriptor that holds no namespace file is EINVAL too, as
/// Linux's is for a file that is neither a namespace's nor a pidfd.
pub fn setns(user: &UserRef, fd: u64, nstype: u64) -> Result<u64> {
    let slot = paths::slot_of(fd)?;
    if objects::capability(user.cspace, slot).is_err() {
        return fail(EBADF);
    }
    let Some((namespace, id)) = file_in(user, slot) else { return fail(EINVAL) };
    let nstype = nstype as u32;
    if nstype != 0 && nstype != namespace.clone_flag() {
        return fail(EINVAL);
    }
    if id != self::id(user, namespace) {
        return fail(EINVAL);
    }
    Ok(0)
}
