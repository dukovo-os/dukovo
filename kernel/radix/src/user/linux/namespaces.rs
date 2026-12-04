// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Linux program's namespaces (ADR 0634, 0639): the ids its
//! `/proc/<n>/ns` links show, the files opening one gives, their
//! `ioctl`s, and `setns`.
//!
//! A namespace Dukovo keeps apart for a process shows its space's id: its
//! number space (`pid`, `pid_for_children`), its user map (`user`), the
//! host name in its SLOT_HOST (`uts`), the place of its System V objects
//! (`ipc`, `super::ipc`), its mount namespace (`mnt`), its resource
//! domain's or the one it was given (`cgroup`), and its network space
//! (`net`). Every other shows the machine's, by Linux's fixed id for it, as
//! `time` always does: so tools that compare a process's links with process
//! 1's tell a container's programs from the machine's.
//!
//! Opening a link gives a namespace file (`crate::fs::namespace_file`),
//! which holds the namespace and whose inode number is the id; the table
//! answers its `NS_GET_*` requests. The links are the kernel's for the
//! caller's own process and for any other of its real user in its number
//! space or below (`super::magic`).

use alloc::vec::Vec;

use radix_abi::startup::SLOT_ROOT;
use radix_cap::Rights;
use radix_linux::errno::{EACCES, EBADF, EINVAL, ENOENT, ENOMEM, ENOTTY, EPERM};
use radix_linux::magic::{
    LINK_MAX, MapFile, NS_GET_NSTYPE, NS_GET_OWNER_UID, NS_GET_PARENT, NS_GET_USERNS, Namespace,
    Whose, link,
};
use radix_mm::Kmalloc;

use super::files::{self, descriptor, into_free};
use super::{Error, Result, copy_out, fail, kmalloc, paths};
use crate::fs::namespace_file::{self, Space};
use crate::sched::ThreadRef;
use crate::user::memberships::MountSpace;
use crate::user::objects::{self, Object};
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::users::UserMapRef;
use crate::user::{UserRef, numbers};

/// The process a link or file is of: the caller's own, or another's.
pub type Subject = Option<ProcessRef>;

/// The process `whose` names, for `user`'s call: its own, or the one that
/// has the number in its number space or below.
///
/// # Errors
///
/// ENOENT for a number no process has there; EACCES for a process of
/// another real user, as Linux's `/proc/<n>/ns` opens only for the process's
/// own user.
pub fn subject(user: &UserRef, whose: Whose) -> Result<Subject> {
    let Whose::Number(number) = whose else { return Ok(None) };
    let machine =
        numbers::named_by(&user.process, u64::from(number)).ok_or(Error::Errno(ENOENT))?;
    let process = crate::user::posix::find_process(&user.process, machine)
        .map_err(|_| Error::Errno(ENOENT))?;
    if process.user() != user.process.user() {
        return fail(EACCES);
    }
    Ok(Some(process))
}

/// A namespace a process is in, as its link and its file have it.
pub struct Linked {
    /// Its id.
    pub id: u64,
    /// The namespace.
    pub space: Space,
    /// The map a process needs CAP_SYS_ADMIN over to join it.
    pub guard: Option<UserMapRef>,
}

/// The mount namespace `process` is in: the one it was given, else the
/// view its root is, if its root is a view's (ADR 0215), as under `linux
/// run` and in a container.
fn root_view(process: &ProcessObject) -> Option<MountSpace> {
    if let Some(space) = process.mount_space() {
        return Some(space);
    }
    let (_, root) = objects::directory(process.cspace(), SLOT_ROOT, Rights::NONE).ok()?;
    root.at.mount.view_id()?;
    Some(MountSpace { root: root.at.clone(), owner: None })
}

/// The place of the System V objects `process` reaches, if it is not the
/// machine's.
fn ipc_of(process: &ProcessObject) -> Option<crate::fs::shm::ipc::IpcRef> {
    if let Some(ipc) = process.ipc() {
        return Some(ipc);
    }
    let (_, root) = objects::directory(process.cspace(), SLOT_ROOT, Rights::NONE).ok()?;
    let ipc = crate::user::files::ipc_under(&root, &super::ipc::PATHS)?;
    ipc.id().map(|_| ipc)
}

/// The namespace `namespace` of `process`.
pub fn linked(process: &ProcessObject, namespace: Namespace) -> Linked {
    let credentials = process.credentials();
    let own = credentials.inside.as_ref().map(|inside| inside.map.clone());
    let machine = || Linked { id: namespace.machine_id(), space: Space::Machine, guard: None };
    match namespace {
        Namespace::Pid | Namespace::PidForChildren => {
            let numbers = match namespace {
                Namespace::PidForChildren => {
                    process.children_numbers().or_else(|| process.numbers())
                }
                _ => process.numbers(),
            };
            match numbers {
                Some(space) => Linked { id: space.id(), space: Space::Numbers(space), guard: own },
                None => machine(),
            }
        }
        Namespace::User => match own {
            Some(map) => Linked { id: map.id, space: Space::Users(map.clone()), guard: Some(map) },
            None => Linked { id: namespace.machine_id(), space: Space::Machine, guard: None },
        },
        Namespace::Uts => match crate::user::host::held_rights(process) {
            Some((host, rights)) => {
                Linked { id: host.id(), space: Space::Host(host, rights), guard: own }
            }
            None => machine(),
        },
        Namespace::Ipc => match ipc_of(process) {
            Some(ipc) => Linked { id: ipc.id().unwrap_or(0), space: Space::Ipc(ipc), guard: own },
            None => machine(),
        },
        Namespace::Mnt => match root_view(process) {
            Some(space) => {
                let guard = space.owner.clone().or(own);
                let id = space.root.mount.view_id().unwrap_or(namespace.machine_id());
                Linked { id, space: Space::Mount(space), guard }
            }
            None => machine(),
        },
        Namespace::Cgroup => {
            let (domain, id) = match process.cgroup_space() {
                Some((domain, id)) => (domain, Some(id)),
                None => {
                    let domain = process.account().domain().clone();
                    let id = domain.namespace_id();
                    (domain, id)
                }
            };
            match id {
                Some(id) => Linked { id, space: Space::Cgroup(domain, id), guard: own },
                None => machine(),
            }
        }
        Namespace::Net => match process.network() {
            Some(space) => Linked { id: space.id(), space: Space::Network(space), guard: own },
            None => machine(),
        },
        Namespace::Time | Namespace::TimeForChildren => machine(),
    }
}

/// The id `process`'s namespace `namespace` shows: its own space's if it
/// is in one, and the machine's otherwise.
pub fn id(process: &ProcessObject, namespace: Namespace) -> u64 {
    linked(process, namespace).id
}

/// What `readlink` gives for link `namespace` of `subject`, or of the
/// caller's own process if it is none: `kind:[id]`.
pub fn target(user: &UserRef, subject: &Subject, namespace: Namespace) -> Result<Vec<u8, Kmalloc>> {
    let process = subject.as_deref().unwrap_or(&user.process);
    let mut out = [0u8; LINK_MAX];
    let len = link(namespace, id(process, namespace), &mut out);
    let mut copied = Vec::new_in(kmalloc());
    radix_mm::bytes::extend(&mut copied, &out[..len]).map_err(|_| Error::Errno(ENOMEM))?;
    Ok(copied)
}

/// Opens link `namespace` of `subject`, or of the caller's own process if
/// it is none, into the lowest free descriptor, closed by `exec` if
/// `close_on_exec`: its slot. A namespace file is read only, as Linux's are
/// to all but root (EACCES).
pub fn open(
    user: &UserRef,
    subject: &Subject,
    namespace: Namespace,
    read_only: bool,
    close_on_exec: bool,
) -> Result<u32> {
    if !read_only {
        return fail(EACCES);
    }
    let process = subject.as_deref().unwrap_or(&user.process);
    let Linked { id, space, guard } = linked(process, namespace);
    into_free(user, 0, |slot| {
        namespace_file::make(
            user,
            namespace,
            id,
            space.clone(),
            guard.clone(),
            slot,
            close_on_exec,
        )?;
        Ok(slot)
    })
}

/// Opens the file `file` of `process`'s user map (`uid_map`, `gid_map` or
/// `setgroups`) into the lowest free descriptor, closed by `exec` if
/// `close_on_exec`: its slot. The file is of the map the process is in now.
pub fn open_map(
    user: &UserRef,
    process: &ProcessObject,
    file: MapFile,
    close_on_exec: bool,
) -> Result<u32> {
    let map = process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    into_free(user, 0, |slot| {
        crate::fs::map_file::make(user, file, map.clone(), slot, close_on_exec)?;
        Ok(slot)
    })
}

/// Runs `f` on the slot of a file of link `namespace` of `subject`, made for
/// it and closed after: for `stat`, which looks at a descriptor.
pub fn with_file<T>(
    me: &ThreadRef,
    user: &UserRef,
    subject: &Subject,
    namespace: Namespace,
    f: impl FnOnce(u32) -> Result<T>,
) -> Result<T> {
    let slot = open(user, subject, namespace, true, true)?;
    let done = f(slot);
    files::delete(me, user, slot);
    done
}

/// The namespace file in `slot`, if it holds one: its kind, id, namespace
/// and guard.
fn file_in(user: &UserRef, slot: u32) -> Option<(Namespace, u64, Space, Option<UserMapRef>)> {
    let cap = objects::capability(user.cspace, slot).ok()?;
    let Ok(Object::File(file)) = objects::object_of(&cap) else { return None };
    namespace_file::namespace_file_of(&file.at.node)
        .map(|file| (file.kind(), file.id(), file.object().clone(), file.guard().cloned()))
}

/// The `NS_GET_*` requests on descriptor `fd`: ENOTTY for a descriptor
/// that holds no namespace file, as Linux answers for any other file.
///
/// - `NS_GET_NSTYPE` gives the namespace's `CLONE_NEW*` flag.
/// - `NS_GET_OWNER_UID`, of a user namespace, writes its owner's id as
///   the caller sees it: the inside id the caller's map gives it, or 65534
///   for an owner the caller has no id for; EINVAL for any other kind.
/// - `NS_GET_USERNS` gives a new descriptor of the user namespace that
///   owns the namespace, if the caller is in it or in one it is below;
///   EPERM if not. A user namespace's owner is its parent.
/// - `NS_GET_PARENT` of a PID namespace is EPERM, as no process has its
///   parent for its own, and of a user namespace is `NS_GET_USERNS`'s;
///   EINVAL for any other kind.
pub fn ioctl(user: &UserRef, fd: u64, request: u32, argument: u64) -> Result<u64> {
    let slot = paths::slot_of(fd)?;
    if objects::capability(user.cspace, slot).is_err() {
        return fail(EBADF);
    }
    let Some((namespace, _, space, guard)) = file_in(user, slot) else { return fail(ENOTTY) };
    let user_namespace = namespace == Namespace::User;
    let pid_namespace = matches!(namespace, Namespace::Pid | Namespace::PidForChildren);
    let mine = user.process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    match request {
        NS_GET_NSTYPE => Ok(u64::from(namespace.clone_flag())),
        NS_GET_OWNER_UID if user_namespace => {
            let owner = match &space {
                Space::Users(map) => owner_seen_by(map, mine.as_ref()),
                _ => 0,
            };
            copy_out(argument, &owner.to_le_bytes())?;
            Ok(0)
        }
        NS_GET_USERNS | NS_GET_PARENT if request == NS_GET_USERNS || user_namespace => {
            // The owner of a user namespace is its parent; of any other,
            // the map that guards it.
            let owner = match &space {
                Space::Users(map) => map.parent.clone(),
                _ => guard,
            };
            // The caller must be in the owner or in a map the owner is below.
            let mut at = owner.clone();
            loop {
                let reached = match (&at, &mine) {
                    (None, None) => true,
                    (Some(a), Some(b)) => radix_vfs::mem::KArc::ptr_eq(a, b),
                    _ => false,
                };
                if reached {
                    break;
                }
                match at {
                    None => return fail(EPERM),
                    Some(map) => at = map.parent.clone(),
                }
            }
            let (id, space) = match owner {
                Some(map) => (map.id, Space::Users(map)),
                None => (Namespace::User.machine_id(), Space::Machine),
            };
            let guard = match &space {
                Space::Users(map) => Some(map.clone()),
                _ => None,
            };
            into_free(user, 0, |slot| {
                namespace_file::make(
                    user,
                    Namespace::User,
                    id,
                    space.clone(),
                    guard.clone(),
                    slot,
                    true,
                )?;
                Ok(slot)
            })
            .map(descriptor)
        }
        NS_GET_PARENT if pid_namespace => fail(EPERM),
        _ => fail(EINVAL),
    }
}

/// The id of the owner of the user namespace `map` as a process in `mine`
/// (`None` for the machine's) sees it: the inside id its own map gives it,
/// the one that made `map` if `map` is below `mine`, and Linux's overflow id
/// for an owner `mine` has no id for.
fn owner_seen_by(map: &UserMapRef, mine: Option<&UserMapRef>) -> u32 {
    let same = |other: Option<&UserMapRef>| match (other, mine) {
        (None, None) => true,
        (Some(a), Some(b)) => radix_vfs::mem::KArc::ptr_eq(a, b),
        _ => false,
    };
    if mine.is_some_and(|mine| radix_vfs::mem::KArc::ptr_eq(mine, map)) {
        map.map.user_inside(map.map.owner)
    } else if same(map.parent.as_ref()) {
        map.maker.0
    } else {
        radix_vfs::owners::OVERFLOW_ID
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
    let Some((namespace, id, _, _)) = file_in(user, slot) else { return fail(EINVAL) };
    let nstype = nstype as u32;
    if nstype != 0 && nstype != namespace.clone_flag() {
        return fail(EINVAL);
    }
    if id != self::id(&user.process, namespace) {
        return fail(EINVAL);
    }
    Ok(0)
}
