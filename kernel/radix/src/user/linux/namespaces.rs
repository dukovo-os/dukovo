// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Linux program's namespaces (ADR 0634, 0639): the ids its
//! `/proc/<n>/ns` links show, the files opening one gives, their
//! `ioctl`s, and the calls that make and join them: `unshare`, `setns`
//! and the namespaces of a `clone` ([`new_spaces`]).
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
//!
//! A call that makes or joins namespaces collects them in [`Spaces`]: the
//! user map first, as Linux makes the user namespace before the others, so
//! that the program holds every capability in it when the rest are made;
//! each other namespace after it is made by the map the process is in then,
//! which must hold CAP_SYS_ADMIN for the caller ([`admin_over`]). Nothing
//! is the process's until all are made and its records are ready: a step
//! that fails leaves the process as it was ([`Spaces::put`]). A new PID
//! namespace is its children's, and the child of a `clone` with
//! `CLONE_NEWPID` is process 1 of it. `setns` takes a file of a namespace,
//! or a process descriptor and the kinds to join, all or none, by the rules
//! of Linux's `*_install` functions ([`setns`]).

use alloc::sync::Arc;
use alloc::vec::Vec;

use radix_abi::process::MAX_SLOTS;
use radix_abi::startup::{NETWORK_SLOTS, SLOT_FD_BASE, SLOT_HOST, SLOT_NETWORK, SLOT_ROOT};
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_linux::clone;
use radix_linux::credentials::{CAP_SYS_ADMIN, CAP_SYS_CHROOT};
use radix_linux::errno::{self, EACCES, EBADF, EINVAL, ENOENT, ENOMEM, ENOSPC, ENOTTY, EPERM};
use radix_linux::magic::{
    LINK_MAX, MapFile, NS_GET_NSTYPE, NS_GET_OWNER_UID, NS_GET_PARENT, NS_GET_USERNS, Namespace,
    Whose, link,
};
use radix_mm::Kmalloc;
use radix_net::ports::Ranges;
use radix_vfs::view::AttachFlags;

use super::files::{self, descriptor, into_free};
use super::{Error, Result, copy_out, fail, kmalloc, paths};
use crate::caps;
use crate::domains::DomainRef;
use crate::fs::inet::Authority;
use crate::fs::namespace_file::{self, Space};
use crate::fs::shm::ipc::IpcRef;
use crate::fs::{FileObject, FileRef};
use crate::net::space::{self, SpaceRef as NetworkRef};
use crate::sched::ThreadRef;
use crate::user::UserRef;
use crate::user::credentials::Credentials;
use crate::user::host::HostNameRef;
use crate::user::memberships::{Memberships, MembershipsRef, MountSpace, Owner, Owners};
use crate::user::network_space;
use crate::user::numbers::{self, NumbersRef};
use crate::user::objects::{self, Object};
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::users::{self, UserMapRef};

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
    let process = crate::user::posix::find_any_process(&user.process, machine)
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
    /// The map a process needs CAP_SYS_ADMIN over to join it: the one that
    /// owned it when it was made or joined ([`Owners`]).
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
    Some(MountSpace::of(root.at.clone(), None))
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

/// The map that owns the mount namespace `space`, for a process in `own`
/// (`None` for no map): the one that was current when it was made or
/// joined if it was by a call of the Linux table, else the one a runtime
/// made its view for, found among the maps the process is in or is below.
/// `Err` for one owned by a map neither.
fn owner_of_mount(
    space: &MountSpace,
    own: Option<&UserMapRef>,
) -> core::result::Result<Option<UserMapRef>, ()> {
    if let Some(owner) = &space.owner {
        return Ok(Some(owner.clone()));
    }
    let id = space.root.mount.view_owner().unwrap_or(0);
    if id == 0 {
        return Ok(None);
    }
    let mut at = own.cloned();
    while let Some(map) = at {
        if map.id == id {
            return Ok(Some(map));
        }
        let parent = map.parent.clone();
        at = parent;
    }
    Err(())
}

/// The namespace `namespace` of `process`. Its guard is the map that owned
/// it when it was made or joined ([`Owners`]), whatever map the process has
/// entered since.
#[inline(never)]
pub fn linked(process: &ProcessObject, namespace: Namespace) -> Linked {
    let credentials = process.credentials();
    let own = credentials.inside.as_ref().map(|inside| inside.map.clone());
    let record = process.memberships();
    let owner = |pick: fn(&Owners) -> &Owner| {
        let owner = record.as_deref().map_or(Owner::Initial, |held| pick(&held.owners).clone());
        owner.map(own.as_ref())
    };
    let machine = || Linked { id: namespace.machine_id(), space: Space::Machine, guard: None };
    match namespace {
        Namespace::Pid | Namespace::PidForChildren => {
            let (numbers, guard) = match namespace {
                Namespace::PidForChildren => match process.children_numbers() {
                    Some(children) => (Some(children), owner(|owners| &owners.children)),
                    None => (process.numbers(), owner(|owners| &owners.numbers)),
                },
                _ => (process.numbers(), owner(|owners| &owners.numbers)),
            };
            match numbers {
                Some(space) => Linked { id: space.id(), space: Space::Numbers(space), guard },
                None => machine(),
            }
        }
        Namespace::User => match own {
            Some(map) => Linked { id: map.id, space: Space::Users(map.clone()), guard: Some(map) },
            None => Linked { id: namespace.machine_id(), space: Space::Machine, guard: None },
        },
        Namespace::Uts => match crate::user::host::held_rights(process) {
            Some((host, rights)) => Linked {
                id: host.id(),
                space: Space::Host(host, rights),
                guard: owner(|owners| &owners.host),
            },
            None => machine(),
        },
        Namespace::Ipc => match ipc_of(process) {
            Some(ipc) => Linked {
                id: ipc.id().unwrap_or(0),
                space: Space::Ipc(ipc),
                guard: owner(|owners| &owners.ipc),
            },
            None => machine(),
        },
        Namespace::Mnt => match root_view(process) {
            Some(space) => {
                let guard = owner_of_mount(&space, own.as_ref()).unwrap_or_else(|()| own.clone());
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
                Some(id) => Linked {
                    id,
                    space: Space::Cgroup(domain, id),
                    guard: owner(|owners| &owners.cgroup),
                },
                None => machine(),
            }
        }
        Namespace::Net => match process.network() {
            Some(space) => Linked {
                id: space.id(),
                space: Space::Network(space),
                guard: owner(|owners| &owners.network),
            },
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
/// `close_on_exec`: its slot. The file is of the map the process is in now,
/// and shows ids as the caller's map numbers them. `setgroups` opened to
/// write (`writable`) needs CAP_SYS_ADMIN over the map: EACCES, as Linux's
/// `proc_setgroups_open` answers; the other two ask when they are written.
pub fn open_map(
    user: &UserRef,
    process: &ProcessObject,
    file: MapFile,
    writable: bool,
    close_on_exec: bool,
) -> Result<u32> {
    let map = process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    if writable && file == MapFile::Setgroups && !admin_over(user, map.as_ref()) {
        return fail(EACCES);
    }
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
#[inline(never)]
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
///   EPERM if not. A user namespace's owner is its parent, and the
///   machine's has none: EPERM for it whoever asks.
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
            // The owner of a user namespace is its parent, which the
            // machine's has none of, as Linux's first has none; of any
            // other, the map that guards it.
            let owner = match &space {
                Space::Users(map) => map.parent.clone(),
                _ if user_namespace => return fail(EPERM),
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
                    Some(map) => {
                        let parent = map.parent.clone();
                        at = parent;
                    }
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

/// Whether the caller's process has capability `cap` over the user map
/// `map` (the machine's for `None`), as Linux's `ns_capable` has it
/// ([`users::capable`]).
pub fn capable_over(user: &UserRef, map: Option<&UserMapRef>, cap: u32) -> bool {
    users::capable(&user.process.credentials(), map, cap)
}

/// Whether the caller's process has CAP_SYS_ADMIN over the user map `map`
/// (the machine's for `None`): the capability every namespace call but
/// `unshare(CLONE_NEWUSER)` asks, over the map that owns the namespace.
pub fn admin_over(user: &UserRef, map: Option<&UserMapRef>) -> bool {
    capable_over(user, map, CAP_SYS_ADMIN)
}

/// Whether `process`'s root is not the root of its mount namespace: it
/// called `chroot`, which records the namespace's root first.
pub fn chrooted(process: &ProcessObject) -> bool {
    let Some(space) = process.mount_space() else { return false };
    match objects::directory(process.cspace(), SLOT_ROOT, Rights::NONE) {
        Ok((_, root)) => !space.root.same(&root.at),
        Err(_) => false,
    }
}

/// The user map `process`'s calls on its mount namespace need CAP_SYS_ADMIN
/// over: the one that owns it. `None` for the machine's; `Err` for a
/// namespace owned by a map `process` is neither in nor below, which it has
/// no capability over.
pub fn mount_owner(process: &ProcessObject) -> core::result::Result<Option<UserMapRef>, ()> {
    let root = root_view(process).ok_or(())?;
    let own = process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    owner_of_mount(&root, own.as_ref())
}

/// A capability waiting in a free slot of the caller's, which a call
/// moves to its place once everything it makes is made.
struct Staged {
    scratch: u32,
    to: u32,
}

/// The slots a call replaces: the host name, the network space and the
/// root.
#[derive(Default)]
struct Slots {
    host: Option<Staged>,
    network: Option<Staged>,
    root: Option<Staged>,
}

/// The spaces a call makes or joins, all made before any is put in place,
/// so that a call that fails leaves the process as it was (ADR 0639).
#[derive(Default)]
pub struct Spaces {
    /// The map the process goes in, with every capability there.
    user: Option<UserMapRef>,
    /// The number space of its children, `None` for its own; or, for a
    /// child a `clone` makes, its own.
    numbers: Option<Option<NumbersRef>>,
    /// The place of its System V objects.
    ipc: Option<IpcRef>,
    /// Its cgroup namespace.
    cgroup: Option<(DomainRef, u64)>,
    /// Its mount namespace, and the root it is in: a file of the root's
    /// rights and name.
    mount: Option<(MountSpace, FileRef, Rights)>,
    /// Its host name, and the rights of the capability that holds it.
    host: Option<(HostNameRef, Rights)>,
    /// Its network space.
    network: Option<NetworkRef>,
    /// The owners of the namespaces it makes or joins, as the process's
    /// record has them from then on; the initial one for each it does not.
    /// The one for the number space is `children`'s.
    owners: Owners,
    /// Whether its working directory is the new root (a mount join).
    at_root: bool,
}

/// What a process has once it leaves the map it is in for another: the map,
/// and which namespaces it is in apart from the machine's, so that those
/// that were the map's in the sense of [`Owner::Initial`] stay its
/// ([`Owners::keep`]).
struct Leaving {
    own: Option<UserMapRef>,
    exist: [bool; 6],
}

impl Leaving {
    /// Of `process`, whose namespaces are those its calls reach now.
    #[inline(never)]
    fn of(process: &ProcessObject) -> Leaving {
        let own = process.credentials().inside.as_ref().map(|inside| inside.map.clone());
        let apart = |namespace| !matches!(linked(process, namespace).space, Space::Machine);
        let exist = [
            process.numbers().is_some(),
            process.children_numbers().is_some(),
            apart(Namespace::Ipc),
            apart(Namespace::Cgroup),
            apart(Namespace::Uts),
            process.network().is_some(),
        ];
        Leaving { own, exist }
    }
}

/// Has `put` put a capability in a free slot of the caller's, on its way to
/// its place, and gives that slot: one of those of its descriptors, past its
/// limit of open files too, as the program never has it.
///
/// # Errors
///
/// ENOMEM if its capability space is full and as large as it may be, and
/// what `put` fails with.
fn into_scratch(user: &UserRef, put: impl FnOnce(SlotRef) -> Result<()>) -> Result<u32> {
    let claim = crate::user::files::claim_slot(user, SLOT_FD_BASE, MAX_SLOTS)
        .ok_or(Error::Errno(ENOMEM))?;
    put(SlotRef::new(user.cspace, claim.slot())).map(|()| claim.slot())
}

/// Puts `file`, a directory to be the caller's root, with `rights` in a free
/// slot of the caller's ([`into_scratch`]).
fn stage_root(user: &UserRef, file: &FileRef, rights: Rights) -> Result<u32> {
    into_scratch(user, |slot| {
        let kind = ObjectKind::Directory;
        Ok(crate::user::files::install_file(user, slot, kind, rights, file.clone(), false)?)
    })
}

impl Spaces {
    /// The memberships a process whose are `now` has once it is in them,
    /// having left the map it was in if `leaving` says it does.
    fn after(&self, now: Option<&Memberships>, leaving: Option<&Leaving>) -> Memberships {
        let mut record = now.cloned().unwrap_or(Memberships::none());
        if let Some(leaving) = leaving {
            let kept = record.owners.keep(leaving.own.as_ref(), leaving.exist);
            record.owners.put(&kept);
        }
        if let Some(children) = &self.numbers {
            record.children.clone_from(children);
            if children.is_some() {
                record.owners.children = self.owners.children.clone();
            }
        }
        self.keep_others(&mut record);
        record
    }

    /// The part of [`Spaces::after`] that is the same for a child.
    fn keep_others(&self, record: &mut Memberships) {
        if let Some(ipc) = &self.ipc {
            record.ipc = Some(ipc.clone());
        }
        if let Some(cgroup) = &self.cgroup {
            record.cgroup = Some(cgroup.clone());
        }
        if let Some((space, _, _)) = &self.mount {
            record.mount = Some(space.clone());
        }
        let mut set = self.owners.clone();
        set.numbers = Owner::Initial;
        set.children = Owner::Initial;
        record.owners.put(&set);
    }

    /// The memberships of a child a `clone` makes of the caller's process,
    /// whose are `parent`: its parent's, but in the spaces made for it, and
    /// in the number space it is process 1 of.
    ///
    /// # Errors
    ///
    /// ENOMEM.
    pub fn child_record(
        &self,
        user: &UserRef,
        parent: &Option<MembershipsRef>,
    ) -> Result<Option<MembershipsRef>> {
        let mut record = Memberships::child_of(parent.as_deref());
        if self.user.is_some() {
            // The child leaves the map its parent is in, with the
            // namespaces it shares.
            let mut leaving = Leaving::of(&user.process);
            leaving.exist[0] |= leaving.exist[1];
            leaving.exist[1] = false;
            let kept = record.owners.keep(leaving.own.as_ref(), leaving.exist);
            record.owners.put(&kept);
        }
        if let Some(Some(space)) = &self.numbers {
            record.numbers = Some(space.clone());
            record.owners.numbers = self.owners.children.clone();
        }
        self.keep_others(&mut record);
        if record.is_none() {
            return Ok(None);
        }
        record.record().map(Some).map_err(|_| Error::Errno(ENOMEM))
    }

    /// Puts a capability of `kind` with `rights` to `object` in a free slot
    /// of the caller's ([`into_scratch`]), to be moved to slot `to`.
    fn stage(
        user: &UserRef,
        to: u32,
        kind: ObjectKind,
        rights: Rights,
        object: &Object,
    ) -> Result<Staged> {
        let scratch = into_scratch(user, |slot| {
            let mut made = Some(object.clone());
            objects::create(slot, kind, rights, &mut made, None)?;
            Ok(())
        })?;
        Ok(Staged { scratch, to })
    }

    /// The rights to the network space a process with `credentials`, those
    /// it has once it is in these spaces, is given.
    fn network_rights(&self, credentials: &Credentials) -> Rights {
        // Whoever makes or joins one notes its owner, so none is the
        // initial one here, which would stand for another map.
        network_space::rights_with(credentials, self.owners.network.map(None).as_ref())
    }

    /// Stages the slots a call replaces, in free slots of the caller's,
    /// which has `credentials` once the call is done.
    fn stage_slots(
        &self,
        user: &UserRef,
        credentials: &Credentials,
        staged: &mut Slots,
    ) -> Result<()> {
        if let Some((host, rights)) = &self.host {
            let object = Object::HostName(host.clone());
            staged.host =
                Some(Self::stage(user, SLOT_HOST, ObjectKind::HostName, *rights, &object)?);
        }
        if let Some(space) = &self.network {
            let kind = ObjectKind::NetworkSpace;
            let object = Object::NetworkSpace(space.clone());
            let rights = self.network_rights(credentials);
            staged.network = Some(Self::stage(user, SLOT_NETWORK, kind, rights, &object)?);
        }
        if let Some((_, file, rights)) = &self.mount {
            let scratch = stage_root(user, file, *rights)?;
            staged.root = Some(Staged { scratch, to: SLOT_ROOT });
        }
        Ok(())
    }

    /// Puts the caller's process in them: the memberships and the user map
    /// at once, and the slots moved to their places. Everything that can
    /// fail has been done by then.
    ///
    /// # Errors
    ///
    /// ENOMEM, and whatever making the slots fails with; the process is
    /// then as it was.
    #[inline(never)]
    pub fn put(&self, user: &UserRef) -> Result<()> {
        let process = &user.process;
        let mut staged = Slots::default();
        let now = process.memberships();
        let credentials = process.credentials();
        let leaving = self.user.as_ref().map(|_| Leaving::of(process));
        let entered = match &self.user {
            Some(map) => {
                Some(users::entering(&credentials, map).map_err(|_| Error::Errno(ENOMEM))?)
            }
            None => None,
        };
        let after = entered.as_ref().unwrap_or(&credentials);
        let made = self.stage_slots(user, after, &mut staged).and_then(|()| {
            if self.is_memberships_empty(now.as_deref(), leaving.as_ref()) {
                return Ok(None);
            }
            let record = self.after(now.as_deref(), leaving.as_ref());
            record.record().map(Some).map_err(|_| Error::Errno(ENOMEM))
        });
        let record = match made {
            Ok(made) => made,
            Err(err) => {
                for held in [&staged.host, &staged.network, &staged.root].into_iter().flatten() {
                    let _ = caps::delete_by(user, SlotRef::new(user.cspace, held.scratch));
                }
                return Err(err);
            }
        };
        // Nothing fails from here.
        if let Some(record) = record
            && !process.swap_memberships(&now, Some(record))
        {
            // Another thread changed them first: made again from what it
            // left.
            let _ = process.change_memberships(|held| Ok(self.after(Some(held), leaving.as_ref())));
        }
        if let (Some(map), Some(new)) = (&self.user, entered)
            && process.replace_credentials(&credentials, new).is_err()
        {
            let _ = users::enter(process, map);
        }
        for held in [&staged.host, &staged.network, &staged.root].into_iter().flatten() {
            let _ = caps::delete(SlotRef::new(user.cspace, held.to));
            let _ = caps::move_cap(
                SlotRef::new(user.cspace, held.scratch),
                SlotRef::new(user.cspace, held.to),
            );
        }
        if let Some(space) = &self.network {
            for slot in SLOT_NETWORK + 1..SLOT_NETWORK + NETWORK_SLOTS {
                let _ = caps::delete(SlotRef::new(user.cspace, slot));
            }
            process.set_network(Some(space.clone()));
        }
        if self.at_root {
            crate::user::posix::set_directory(process, b"/");
        }
        Ok(())
    }

    /// Whether it changes none of the process's memberships, `now`: no
    /// space, and no owner it keeps for the map it leaves.
    fn is_memberships_empty(&self, now: Option<&Memberships>, leaving: Option<&Leaving>) -> bool {
        let kept = match (now, leaving) {
            (Some(now), Some(leaving)) => now.owners.keep(leaving.own.as_ref(), leaving.exist),
            (None, Some(leaving)) => Owners::none().keep(leaving.own.as_ref(), leaving.exist),
            _ => Owners::none(),
        };
        self.numbers.is_none()
            && self.ipc.is_none()
            && self.cgroup.is_none()
            && self.mount.is_none()
            && self.owners.is_initial()
            && kept.is_initial()
    }

    /// Puts `child`, a process `clone` made that has not run, in them: its
    /// user map, and its slots replaced. Its memberships are the record
    /// [`Spaces::child_record`] made.
    ///
    /// # Errors
    ///
    /// ENOMEM and what making the slots fails with; the child is then never
    /// run.
    pub fn put_in_child(&self, user: &UserRef, child: &ProcessObject) -> Result<()> {
        if let Some(map) = &self.user {
            users::enter(child, map).map_err(Error::Errno)?;
        }
        let cspace = child.cspace();
        if let Some((host, rights)) = &self.host {
            let at = SlotRef::new(cspace, SLOT_HOST);
            let _ = caps::delete(at);
            let kind = ObjectKind::HostName;
            objects::create(at, kind, *rights, &mut Some(Object::HostName(host.clone())), None)?;
        }
        if let Some(space) = &self.network {
            for slot in SLOT_NETWORK..SLOT_NETWORK + NETWORK_SLOTS {
                let _ = caps::delete(SlotRef::new(cspace, slot));
            }
            let at = SlotRef::new(cspace, SLOT_NETWORK);
            let kind = ObjectKind::NetworkSpace;
            let mut object = Some(Object::NetworkSpace(space.clone()));
            let rights = self.network_rights(&child.credentials());
            objects::create(at, kind, rights, &mut object, None)?;
            child.set_network(Some(space.clone()));
        }
        if let Some((_, file, rights)) = &self.mount {
            let at = SlotRef::new(cspace, SLOT_ROOT);
            let _ = caps::delete(at);
            crate::user::files::install_file(
                user,
                at,
                ObjectKind::Directory,
                *rights,
                file.clone(),
                false,
            )?;
        }
        Ok(())
    }
}

/// Puts `file`, a directory, with `rights`, in the caller's SLOT_ROOT in
/// place of its root: what `pivot_root` and `chroot` do. `space`, if given,
/// is the mount namespace it is in from then on. The new root is made
/// before the old one goes, so that a failure leaves the process as it was.
///
/// # Errors
///
/// ENOMEM, and what making the slot fails with.
pub fn put_root(
    user: &UserRef,
    file: &FileRef,
    rights: Rights,
    space: Option<MountSpace>,
) -> Result<()> {
    let scratch = stage_root(user, file, rights)?;
    if let Some(space) = space
        && let Err(status) = keep_mount_space(&user.process, &space)
    {
        let _ = caps::delete_by(user, SlotRef::new(user.cspace, scratch));
        return Err(Error::Native(status));
    }
    let to = SlotRef::new(user.cspace, SLOT_ROOT);
    let _ = caps::delete(to);
    let _ = caps::move_cap(SlotRef::new(user.cspace, scratch), to);
    Ok(())
}

/// Makes `space` the mount namespace in `process`'s memberships. Out of
/// line, so that the record it copies is not in the frame of its callers
/// (ADR 0058).
#[inline(never)]
fn keep_mount_space(
    process: &ProcessObject,
    space: &MountSpace,
) -> core::result::Result<(), radix_abi::Status> {
    process.change_memberships(|now| {
        let mut record = now.clone();
        record.mount = Some(space.clone());
        Ok(record)
    })
}

/// The root of `process`, the caller's own, as a file, with the
/// capability's rights that the caller may use: what a new root is made
/// like.
fn root_file(process: &ProcessObject) -> Result<(Rights, FileRef)> {
    match objects::directory(process.cspace(), SLOT_ROOT, Rights::NONE) {
        Ok((cap, file)) => Ok((crate::user::files::usable_rights(&cap, &file), file)),
        Err(status) => Err(Error::Native(status)),
    }
}

/// The map that owns what the call `unshare` or `clone` with `flags` makes:
/// the map it makes, or the caller's own.
fn owner_after(spaces: &Spaces, own: Option<UserMapRef>) -> Option<UserMapRef> {
    spaces.user.clone().or(own)
}

/// A copy of the caller's mount namespace, owned by `owner`: every
/// attachment of it locked if `owner` is not the map that owns the one it
/// is a copy of (as Linux locks the mounts of a namespace copied into a new
/// user namespace). The machine's root, which is no view, is a view of its
/// own over it. A process that called `chroot` is a copy of the whole
/// namespace, and is put at the same path in the copy: the root it is
/// given is where its `chroot`s led there ([`MountSpace::chroot`]).
fn copy_mount(user: &UserRef, owner: Option<&UserMapRef>) -> Result<(MountSpace, FileRef, Rights)> {
    let process = &user.process;
    let (rights, root) = root_file(process)?;
    // The namespace's root, and the path the process's lies at from it.
    let (from, chroot) = match process.mount_space() {
        Some(space) if chrooted(process) => match space.chroot {
            Some(path) => (space.root, Some(path)),
            None => return fail(EPERM),
        },
        _ => (root.at.clone(), None),
    };
    let me = crate::user::users::Caller::new();
    let who = crate::user::files::who(&me, rights, &root)?;
    let vfs = crate::user::files::vfs()?;
    let id = crate::user::memberships::next_id();
    let owner_id = owner.map_or(0, |map| map.id);
    let at = match from.mount.view_owner() {
        Some(was) => vfs.copy_view(&from, was != owner_id, id, owner_id),
        None => vfs.make_view(&who, id, owner_id).and_then(|at| {
            vfs.attach_under(&at, ".", &from, &who, AttachFlags::default())?;
            Ok(at)
        }),
    }
    .map_err(|err| Error::Errno(mount_errno(err)))?;
    let place = match &chroot {
        Some(path) => {
            let path = core::str::from_utf8(path).map_err(|_| Error::Errno(ENOENT))?;
            vfs.resolve(&who, &at, path).map_err(|err| Error::Errno(mount_errno(err)))?
        }
        None => at.clone(),
    };
    let file = FileObject::new(place, root.name.clone()).ok_or(Error::Errno(ENOMEM))?;
    let space = MountSpace { root: at, owner: owner.cloned(), chroot, stacked_old: None };
    Ok((space, file, rights))
}

/// The errno a view call's error stands for.
pub(super) fn mount_errno(err: radix_vfs::Error) -> i32 {
    errno::from_status(crate::fs::status(err))
}

/// The authority a network space made below the caller's has: what the
/// network capabilities in its network slots allow together, or, in a
/// space, its space's within the capability in its SLOT_NETWORK.
fn net_authority(user: &UserRef) -> Authority {
    let none = Authority { rights: Rights::NONE, ports: Ranges::NONE };
    let Ok(cap) = objects::capability(user.cspace, SLOT_NETWORK) else { return none };
    match user.process.network() {
        Some(space) => {
            let held = space.authority();
            Authority { rights: held.rights.intersection(cap.rights()), ports: held.ports }
        }
        // As a space made with radix-network(2)'s `make_space`: what the
        // caller's network capabilities allow together.
        None if cap.kind() == ObjectKind::Network => {
            crate::user::network::held_authority(user, None)
        }
        None => none,
    }
}

/// The System V objects `process` reaches now: its own place, or the
/// root's `/dev/shm`'s.
fn current_ipc(process: &ProcessObject) -> Option<IpcRef> {
    if let Some(ipc) = process.ipc() {
        return Some(ipc);
    }
    let (_, root) = objects::directory(process.cspace(), SLOT_ROOT, Rights::NONE).ok()?;
    crate::user::files::ipc_under(&root, &super::ipc::PATHS)
}

/// Makes the spaces the `CLONE_NEW*` flags `flags` name, for the caller's
/// `unshare` or for the child of its `clone`, and none of them is in place
/// yet. NEWUSER first: the others are owned by the map it
/// makes, which the caller has every capability over as the map's owner;
/// then each of the others, with CAP_SYS_ADMIN asked over the map that owns
/// them.
///
/// # Errors
///
/// EPERM for NEWUSER from a chrooted process or one whose user or group the
/// map it is in has no id for ([`users::creatable`]), and for any other
/// without CAP_SYS_ADMIN over the map that owns it; ENOSPC for a user map, a
/// number space or a network space too deep; ENOMEM.
pub fn new_spaces(user: &UserRef, flags: u64) -> Result<Spaces> {
    let process = &user.process;
    let mut spaces = Spaces::default();
    if flags & clone::CLONE_NEWUSER != 0 {
        users::creatable(process, chrooted(process)).map_err(Error::Errno)?;
        spaces.user = Some(users::make_pending(process).map_err(Error::Errno)?);
    }
    let rest = flags & !clone::CLONE_NEWUSER;
    if rest == 0 {
        return Ok(spaces);
    }
    let own = process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    let owner = owner_after(&spaces, own);
    if !admin_over(user, owner.as_ref()) {
        return fail(EPERM);
    }
    if rest & clone::CLONE_NEWNS != 0 {
        spaces.mount = Some(copy_mount(user, owner.as_ref())?);
    }
    // Each space made is owned by the map that makes it, whatever map the
    // process enters later.
    let owned = Owner::of(owner.clone());
    if rest & clone::CLONE_NEWUTS != 0 {
        let names = super::process::host_names(process);
        spaces.host = Some((crate::user::host::copy(names)?, ObjectKind::HostName.rights()));
        spaces.owners.host = owned.clone();
    }
    if rest & clone::CLONE_NEWIPC != 0 {
        let current = current_ipc(process).ok_or(Error::Errno(ENOMEM))?;
        let id = crate::user::memberships::next_id();
        spaces.ipc = Some(current.apart(id)?);
        spaces.owners.ipc = owned.clone();
    }
    if rest & clone::CLONE_NEWPID != 0 {
        let parent = process.children_numbers().or_else(|| process.numbers());
        let made = numbers::make(parent.as_ref()).map_err(|status| {
            // Deeper than a space may lie.
            match errno::from_status(status) {
                EINVAL => Error::Errno(ENOSPC),
                _ => Error::Native(status),
            }
        })?;
        spaces.numbers = Some(Some(made));
        spaces.owners.children = owned.clone();
    }
    if rest & clone::CLONE_NEWCGROUP != 0 {
        let domain = process.account().domain().clone();
        spaces.cgroup = Some((domain, crate::user::memberships::next_id()));
        spaces.owners.cgroup = owned.clone();
    }
    if rest & clone::CLONE_NEWNET != 0 {
        let level = process.network().map_or(0, |space| space.level() + 1);
        if level >= space::LEVELS_MAX {
            return fail(ENOSPC);
        }
        spaces.network = Some(space::make(net_authority(user), process.user(), level, false)?);
        spaces.owners.network = owned;
    }
    Ok(spaces)
}

/// `unshare(flags)`: the caller's process leaves the namespaces the
/// `CLONE_NEW*` flags name for new ones, NEWUSER first (ADR 0639).
///
/// - EINVAL: a flag `unshare` does not take, `CLONE_NEWTIME` (one clock),
///   and in a process of several threads every flag. Linux changes the
///   calling thread alone, where Dukovo's namespaces, root, working
///   directory and descriptors are the process's: a call that answered 0
///   would have moved the other threads too, or left them sharing what
///   the caller takes for its own.
/// - EPERM: `CLONE_NEWUSER` from a chrooted process or one whose user or
///   group the map it is in has no id for, and any other `CLONE_NEW*` flag
///   without CAP_SYS_ADMIN over the map the call leaves it in. A chrooted
///   process's `CLONE_NEWNS` copies the namespace and leaves the process at
///   the same path in it.
/// - ENOSPC: a user map or a network space 32 deep or a number space 8
///   deep.
/// - ENOMEM.
///
/// `CLONE_FILES`, `CLONE_FS` and `CLONE_SYSVSEM` alone are 0 in a process
/// of one thread: what they would unshare, no two processes share.
pub fn unshare(user: &UserRef, flags: u64) -> Result<u64> {
    let plan = clone::classify_unshare(flags).map_err(Error::Errno)?;
    if flags != 0 && user.process.thread_count() > 1 {
        return fail(EINVAL);
    }
    if plan.namespaces == 0 {
        return Ok(0);
    }
    let spaces = new_spaces(user, plan.namespaces)?;
    spaces.put(user)?;
    Ok(0)
}

/// One namespace `setns` joins.
struct Join {
    namespace: Namespace,
    space: Space,
    guard: Option<UserMapRef>,
}

/// Checks that the caller may join `join`, by Linux's `*_install`: it needs
/// CAP_SYS_ADMIN over the map that owns the namespace, and in the map it
/// is in once the call has joined a user namespace, which `joining_user`
/// says; and its own rules for each kind.
#[inline(never)]
fn may_join(
    user: &UserRef,
    join: &Join,
    own: Option<&UserMapRef>,
    joining_user: bool,
) -> Result<()> {
    let own_admin = joining_user || capable_over(user, own, CAP_SYS_ADMIN);
    let target_admin = admin_over(user, join.guard.as_ref());
    match (&join.space, join.namespace) {
        (Space::Users(map), _) => {
            // Rejoining the one it is in would gain every capability.
            if own.is_some_and(|own| radix_vfs::mem::KArc::ptr_eq(own, map)) {
                return fail(EINVAL);
            }
            if user.process.thread_count() > 1 {
                return fail(EINVAL);
            }
            if !admin_over(user, Some(map)) {
                return fail(EPERM);
            }
        }
        (Space::Machine, Namespace::User) => {
            if own.is_none() {
                return fail(EINVAL);
            }
            return fail(EPERM);
        }
        (Space::Mount(_), _) => {
            let chroot = joining_user || capable_over(user, own, CAP_SYS_CHROOT);
            if !target_admin || !chroot || !own_admin {
                return fail(EPERM);
            }
        }
        (Space::Numbers(space), _) => {
            if !target_admin || !own_admin {
                return fail(EPERM);
            }
            // Its own, or one below it: never one above.
            if !space.within(user.process.numbers().as_ref()) {
                return fail(EINVAL);
            }
        }
        _ => {
            if !target_admin || !own_admin {
                return fail(EPERM);
            }
        }
    }
    // The namespaces are the process's, where Linux moves the calling
    // thread alone: its other threads would be moved without a word.
    if user.process.thread_count() > 1 {
        return fail(EINVAL);
    }
    Ok(())
}

/// What joining `join` changes, added to `spaces`.
#[inline(never)]
fn add_join(user: &UserRef, spaces: &mut Spaces, join: Join) -> Result<()> {
    // What it joins is owned by the map the file guards, which stays its
    // owner whatever the process is in.
    let owner = Owner::of(join.guard.clone());
    match join.space {
        Space::Users(map) => spaces.user = Some(map),
        Space::Numbers(space) => {
            let own = user.process.numbers();
            let is_own = own.as_ref().is_some_and(|own| Arc::ptr_eq(own, &space));
            spaces.numbers = Some(if is_own { None } else { Some(space) });
            spaces.owners.children = owner;
        }
        Space::Host(host, rights) => {
            spaces.host = Some((host, rights));
            spaces.owners.host = owner;
        }
        Space::Ipc(ipc) => {
            spaces.ipc = Some(ipc);
            spaces.owners.ipc = owner;
        }
        Space::Mount(mut space) => {
            let (rights, root) = root_file(&user.process)?;
            let file = FileObject::new(space.root.clone(), root.name.clone())
                .ok_or(Error::Errno(ENOMEM))?;
            // The process is at the namespace's root, with no `chroot` and
            // no old root of a pivot beneath it.
            space.chroot = None;
            space.stacked_old = None;
            spaces.mount = Some((space, file, rights));
            spaces.at_root = true;
        }
        Space::Cgroup(domain, id) => {
            spaces.cgroup = Some((domain, id));
            spaces.owners.cgroup = owner;
        }
        Space::Network(space) => {
            spaces.network = Some(space);
            spaces.owners.network = owner;
        }
        Space::Machine => {}
    }
    Ok(())
}

/// The order a pidfd's flags join in, as Linux's `validate_nsset` takes
/// them.
const PIDFD_ORDER: [Namespace; 7] = [
    Namespace::User,
    Namespace::Mnt,
    Namespace::Uts,
    Namespace::Ipc,
    Namespace::Pid,
    Namespace::Cgroup,
    Namespace::Net,
];

/// The process the process file in `slot` is of, if it holds one.
#[inline(never)]
fn pidfd_process(user: &UserRef, slot: u32) -> Option<ProcessRef> {
    let cap = objects::capability(user.cspace, slot).ok()?;
    let Ok(Object::File(file)) = objects::object_of(&cap) else { return None };
    let (number, _) = file.process_file()?.of();
    crate::user::posix::find_process(&user.process, number).ok()
}

/// `setns(fd, nstype)`: the caller's process joins the namespace the file
/// in `fd` is of, or each namespace of the process a pidfd is of that
/// `nstype`'s flags name, all or none (Linux 5.8).
///
/// - EBADF for a descriptor that is not open; EINVAL for one that is
///   neither a namespace file nor a pidfd, for an `nstype` that is not the
///   file's kind, and for a pidfd's flags that are none, not a
///   `CLONE_NEW*`, or `CLONE_NEWTIME` (one clock), whatever else they hold.
/// - EINVAL for its own user map (re-entering), for a pid space neither its
///   own nor below it, and for any join in a process of several threads.
/// - EPERM without CAP_SYS_ADMIN over the map that owns the target and in
///   the map it is in (the one it joins, for a user join in the same
///   call); a mount join also needs CAP_SYS_CHROOT. A namespace of the
///   machine's is owned by no map a process has the capability over.
///
/// After a user join the process has every capability in the map; after a
/// mount join its root and working directory are the view's root; a PID
/// join gives its children the space.
pub fn setns(user: &UserRef, fd: u64, nstype: u64) -> Result<u64> {
    let slot = paths::slot_of(fd)?;
    if objects::capability(user.cspace, slot).is_err() {
        return fail(EBADF);
    }
    let nstype = nstype as u32;
    let own = user.process.credentials().inside.as_ref().map(|inside| inside.map.clone());
    // Nothing is joined until every namespace has been, so that one that
    // may not be joined leaves the process as it was.
    let mut spaces = Spaces::default();
    if let Some((namespace, _, space, guard)) = file_in(user, slot) {
        if nstype != 0 && nstype != namespace.clone_flag() {
            return fail(EINVAL);
        }
        let joining_user = namespace == Namespace::User;
        join_one(user, &mut spaces, Join { namespace, space, guard }, own.as_ref(), joining_user)?;
    } else if let Some(target) = pidfd_process(user, slot) {
        // Without CLONE_NEWTIME (0x80): one clock, so that a kernel without
        // time namespaces refuses the flag with the others, before any is
        // joined (`check_setns_flags`).
        const KNOWN: u32 = 0x0002_0000
            | 0x0200_0000
            | 0x0400_0000
            | 0x0800_0000
            | 0x1000_0000
            | 0x2000_0000
            | 0x4000_0000;
        if nstype == 0 || nstype & !KNOWN != 0 {
            return fail(EINVAL);
        }
        let joining_user = nstype & Namespace::User.clone_flag() != 0;
        for namespace in PIDFD_ORDER {
            if nstype & namespace.clone_flag() == 0 {
                continue;
            }
            let Linked { space, guard, .. } = linked(&target, namespace);
            let join = Join { namespace, space, guard };
            join_one(user, &mut spaces, join, own.as_ref(), joining_user)?;
        }
    } else {
        return fail(EINVAL);
    }
    spaces.put(user)?;
    Ok(0)
}

/// Checks that the caller may join `join` ([`may_join`]) and stages it in
/// `spaces`.
#[inline(never)]
fn join_one(
    user: &UserRef,
    spaces: &mut Spaces,
    join: Join,
    own: Option<&UserMapRef>,
    joining_user: bool,
) -> Result<()> {
    may_join(user, &join, own, joining_user)?;
    add_join(user, spaces, join)
}
