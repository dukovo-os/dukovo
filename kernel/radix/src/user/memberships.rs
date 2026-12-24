// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The spaces a process is a member of, as Linux's `nsproxy` holds a
//! task's namespaces: its number space (ADR 0631).
//!
//! A process in the machine's space of every kind has no record. One that
//! is a member of any other has one, which never changes once the process
//! has it: it is shared by the processes that are members of the same
//! spaces (a child `fork` makes shares its parent's, a process `create`
//! makes its maker's), and a process put in another space before it runs
//! gets a new record in place of the old one whole. The record is on the
//! heap: the process object is built on the stack (ADR 0058), and holds a
//! pointer to its record whatever the record comes to hold.
//!
//! A process keeps the pointer in its state, under its state's lock,
//! beside its threads: a process is given its numbers in a space with
//! that lock held, so that it cannot start meanwhile
//! ([`super::process::ProcessObject::join_memberships`]).
//!
//! radix-process(2)'s `join` ([`join`], ADR 0634) puts a process its
//! caller made, before it runs, in a number space, a user map, which is
//! part of its credentials (`super::credentials`), a host name, which
//! it holds in its SLOT_HOST (`super::host`), a network space, or, by the
//! file `namespace_of` gives, an IPC or cgroup namespace, which its
//! record holds (ADR 0639); or on a terminal, which is no membership: its
//! first run makes it the leader of a session there (ADR 1158).

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_abi::errors::Kernel;
use radix_abi::process::{JoinArgs, NamespaceKind, NamespaceOfArgs};
use radix_abi::startup::{NETWORK_SLOTS, SLOT_HOST, SLOT_NETWORK};
use radix_cap::{Derivation, ObjectKind, Rights, SlotRef};
use radix_klog::info;
use radix_mm::{Flags, HEAP, Kmalloc};

use super::linux::namespaces::{self, Linked};
use super::methods::{Answer, answer};
use super::numbers::{self, NumbersRef};
use super::objects::{self, Object};
use super::posix::Directory;
use super::process::ProcessObject;
use super::users::UserMapRef;
use super::{Result, UserRef, cap_error, error};
use crate::caps;
use crate::domains::DomainRef;
use crate::fs::namespace_file::{self, Space};
use crate::fs::shm::ipc::IpcRef;
use radix_linux::credentials::CAP_SYS_ADMIN;
use radix_linux::magic::Namespace;
use radix_vfs::mount::Location;

/// A process's memberships, shared. Its allocator is a reference, so that
/// the process object holds it in 16 bytes.
pub type MembershipsRef = Arc<Memberships, &'static Kmalloc>;

/// The heap records are made on.
static RECORDS: Kmalloc = HEAP.with(Flags::MAY_SLEEP);

/// The mount namespace a process is in, when it is not its root's: its
/// root as the namespace has it, which a `chroot` leaves alone, and the user
/// map that owns the namespace, for the privilege checks of `mount` and
/// `setns` (ADR 0639).
#[derive(Clone)]
pub struct MountSpace {
    /// The root of the namespace, which `/proc/self/ns/mnt` shows the id
    /// of, and `setns` makes the process's root.
    pub root: Location,
    /// The map that owns it: the one its maker was in; `None` for one
    /// whose maker was in none, or that no call of the Linux table made.
    pub owner: Option<UserMapRef>,
    /// The path of the process's root from the namespace's root, as the
    /// `chroot`s it called led there (names joined by `/`, without a
    /// leading one); `None` for a process whose root is the namespace's.
    /// A copy of the namespace puts the process at the same path in it.
    pub chroot: Option<Directory>,
    /// The root a `pivot_root(".", ".")` left, which lies on top of the new
    /// one and which no name reaches: only `umount2` of the root drops it.
    pub stacked_old: Option<Location>,
}

impl MountSpace {
    /// A namespace whose root is `root` and owner `owner`, that its process
    /// has not `chroot`ed or pivoted out of.
    pub fn of(root: Location, owner: Option<UserMapRef>) -> MountSpace {
        MountSpace { root, owner, chroot: None, stacked_old: None }
    }
}

/// Which map owns a namespace, as a process's record of it has it.
#[derive(Clone, Default)]
pub enum Owner {
    /// No call of the Linux table made or joined it for the process: it
    /// is owned by the map the process was started in, which is the one it
    /// is in until it enters another ([`Owners::keep`] records it then).
    #[default]
    Initial,
    /// The machine's own map: no map a process is in.
    Machine,
    /// A user map.
    Map(UserMapRef),
}

impl Owner {
    /// The owner `map` is, `None` for the machine's.
    pub fn of(map: Option<UserMapRef>) -> Owner {
        map.map_or(Owner::Machine, Owner::Map)
    }

    /// The map, `None` for the machine's, a process in `own` has it be.
    pub fn map(&self, own: Option<&UserMapRef>) -> Option<UserMapRef> {
        match self {
            Owner::Initial => own.cloned(),
            Owner::Machine => None,
            Owner::Map(map) => Some(map.clone()),
        }
    }
}

/// The owner of each namespace a process is in whose space is kept apart
/// from its mount namespace's: what a link or file of it guards (ADR 0639).
/// Linux's `ns->user_ns`, which is the map that was current when the
/// namespace was made or joined, whatever map the process is in later.
#[derive(Clone, Default)]
pub struct Owners {
    /// Its own number space (`pid`).
    pub numbers: Owner,
    /// The number space of its children (`pid_for_children`).
    pub children: Owner,
    /// Its System V objects' place (`ipc`).
    pub ipc: Owner,
    /// Its cgroup namespace.
    pub cgroup: Owner,
    /// Its host name (`uts`).
    pub host: Owner,
    /// Its network space (`net`).
    pub network: Owner,
}

impl Owners {
    /// Owners that are all the initial one.
    pub const fn none() -> Owners {
        Owners {
            numbers: Owner::Initial,
            children: Owner::Initial,
            ipc: Owner::Initial,
            cgroup: Owner::Initial,
            host: Owner::Initial,
            network: Owner::Initial,
        }
    }

    /// Whether every owner is the initial one, which a record needs none for.
    pub fn is_initial(&self) -> bool {
        [&self.numbers, &self.children, &self.ipc, &self.cgroup, &self.host, &self.network]
            .into_iter()
            .all(|owner| matches!(owner, Owner::Initial))
    }

    /// Puts the owners `set` holds, those that are not the initial one, in
    /// place of these.
    pub fn put(&mut self, set: &Owners) {
        let pairs = [
            (&mut self.numbers, &set.numbers),
            (&mut self.children, &set.children),
            (&mut self.ipc, &set.ipc),
            (&mut self.cgroup, &set.cgroup),
            (&mut self.host, &set.host),
            (&mut self.network, &set.network),
        ];
        for (own, new) in pairs {
            if !matches!(new, Owner::Initial) {
                *own = new.clone();
            }
        }
    }

    /// The initial owners that stay with the map `own`, which the process
    /// is about to leave for another, as owners of the namespaces `exist`
    /// say it is in (in the order of the fields): the others stay initial.
    pub fn keep(&self, own: Option<&UserMapRef>, exist: [bool; 6]) -> Owners {
        let held = |owner: &Owner, exists: bool| {
            if exists && matches!(owner, Owner::Initial) {
                Owner::of(own.cloned())
            } else {
                Owner::Initial
            }
        };
        Owners {
            numbers: held(&self.numbers, exist[0]),
            children: held(&self.children, exist[1]),
            ipc: held(&self.ipc, exist[2]),
            cgroup: held(&self.cgroup, exist[3]),
            host: held(&self.host, exist[4]),
            network: held(&self.network, exist[5]),
        }
    }
}

/// The spaces a process is a member of, other than the machine's.
#[derive(Clone)]
pub struct Memberships {
    /// Its number space; `None` for the machine's.
    pub numbers: Option<NumbersRef>,
    /// The number space its children are made in, once it has made one with
    /// `unshare(CLONE_NEWPID)` (Linux's `pid_for_children`): the first of
    /// them is process 1 in it. `None` for the same as its own.
    pub children: Option<NumbersRef>,
    /// The place of its System V objects, when it is not the one in its
    /// root's `/dev/shm`.
    pub ipc: Option<IpcRef>,
    /// Its mount namespace, when it is not the one its root is in.
    pub mount: Option<MountSpace>,
    /// Its cgroup namespace: the domain it is rooted at and its id; `None`
    /// for its domain's own.
    pub cgroup: Option<(DomainRef, u64)>,
    /// The maps that own the namespaces of its other kinds.
    pub owners: Owners,
}

impl Memberships {
    /// The memberships of a process in no space of any kind but the
    /// machine's.
    pub const fn none() -> Memberships {
        Memberships {
            numbers: None,
            children: None,
            ipc: None,
            mount: None,
            cgroup: None,
            owners: Owners::none(),
        }
    }

    /// Whether it is in no space but the machine's: the process needs none.
    pub fn is_none(&self) -> bool {
        self.numbers.is_none()
            && self.children.is_none()
            && self.ipc.is_none()
            && self.mount.is_none()
            && self.cgroup.is_none()
            && self.owners.is_initial()
    }

    /// What a child `fork` makes of a process that has `parent`'s record is
    /// a member of: the number space `parent` made for its children
    /// (`unshare(CLONE_NEWPID)`) if it made one, where the first of them is
    /// process 1, and its own number space otherwise; and the others of
    /// its.
    pub fn child_of(parent: Option<&Memberships>) -> Memberships {
        match parent {
            None => Memberships::none(),
            Some(parent) => {
                let mut owners = parent.owners.clone();
                if parent.children.is_some() {
                    owners.numbers = owners.children.clone();
                }
                owners.children = Owner::Initial;
                Memberships {
                    numbers: parent.children.clone().or_else(|| parent.numbers.clone()),
                    children: None,
                    owners,
                    ..parent.clone()
                }
            }
        }
    }

    /// The record a child `fork` makes of a process with `this` record is a
    /// member of ([`Memberships::child_of`]): the process's own record,
    /// shared, unless it made a number space for its children.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub fn for_child(this: &Option<MembershipsRef>) -> Result<Option<MembershipsRef>> {
        match this {
            Some(record) if record.children.is_none() => Ok(Some(record.clone())),
            Some(record) => Memberships::child_of(Some(record)).record().map(Some),
            None => Ok(None),
        }
    }

    /// Puts it on the heap, shared.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub fn record(self) -> Result<MembershipsRef> {
        Arc::try_new_in(self, &RECORDS).map_err(|_| error(Kernel::NoMemory))
    }
}

/// The id the next space of any kind is given, which a Linux program's
/// `/proc/self/ns` links show (ADR 0634): from Linux's first dynamic
/// inode number of `nsfs` but the two a Linux machine's own `mnt` and
/// `net` take, so that a space's id looks like a Linux namespace's, and
/// one count for every kind, as Linux numbers them, so that no two links
/// of different spaces show the same.
static NEXT_ID: AtomicU64 = AtomicU64::new(radix_linux::magic::FIRST_DYNAMIC_ID + 2);

/// A new space's id ([`NEXT_ID`]).
pub fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// radix-process(2)'s `join`: puts the process in the caller's slot
/// `child`, which it holds with the control right and which has not run,
/// in the number space, user map or host name in its slot `what`.
///
/// - A number space, with the write right, must be the caller's own or
///   below it: the child is given its numbers there ([`numbers::join`]).
/// - A user map, with the write right, must be the caller's user's: the
///   child gets the map's root with every capability inside it, as Linux
///   gives the first process of a user namespace, which `set_credentials`
///   then narrows ([`super::users::join`]).
/// - A host name, with the read right, goes in the child's SLOT_HOST with
///   the rights `what` has: occupied if that slot holds anything.
/// - A network space, with the read right, is the child's: its sockets are
///   made in it, its SLOT_NETWORK holds a capability to it with the rights
///   `what` has, and its other network slots are emptied (ADR 0638).
/// - A namespace file of an IPC or a cgroup namespace, which
///   `namespace_of` gives and which is held with the read right, puts the
///   child in that namespace, owned by the map the file guards, as a
///   `setns` of the Linux table does (ADR 0639): holding the file is the
///   permission, as `namespace_of` gives it only to the process's own
///   user.
///
/// A caller in no user map needs no more. One in a map is a container's
/// program, which may do what `setns` lets it: it needs CAP_SYS_ADMIN in
/// its map for each of them but a user map, which it needs the capability
/// over ([`may_move`]).
///
/// # Errors
///
/// invalid_argument if the child has run, or for a space or map it may
/// not join; not_permitted for a caller in a user map without the
/// capability; wrong_kind for anything else in `what`, a namespace file of
/// another kind included.
#[inline(never)]
pub fn join(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = JoinArgs::decode(args)?;
    let (_, Object::Process(child)) =
        objects::lookup(user.cspace, a.child, ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(error(Kernel::Gone));
    };
    let kind = objects::capability(user.cspace, a.what)?.kind();
    // A user map and a file each have a rule of their own.
    let is_space = !matches!(kind, ObjectKind::UserMap | ObjectKind::File);
    if is_space && !may_move(&user.process) {
        return Err(error(Kernel::NotPermitted));
    }
    match kind {
        ObjectKind::NumberSpace => {
            let space = numbers::space_at(user, a.what, Rights::WRITE)?;
            numbers::join(&user.process, &child, &space)?;
        }
        ObjectKind::UserMap => {
            let map = super::users::map_in(user, a.what, Rights::WRITE)?;
            super::users::join(&user.process, &child, &map)?;
        }
        ObjectKind::HostName => {
            objects::lookup(user.cspace, a.what, ObjectKind::HostName, Rights::READ)?;
            if !child.not_started() {
                return Err(error(Kernel::InvalidArgument));
            }
            let from = SlotRef::new(user.cspace, a.what);
            let to = SlotRef::new(child.cspace(), SLOT_HOST);
            caps::derive(from, to, Derivation::COPY).map_err(cap_error)?;
        }
        ObjectKind::NetworkSpace => {
            let (_, object) =
                objects::lookup(user.cspace, a.what, ObjectKind::NetworkSpace, Rights::READ)?;
            // A segment is no space to be in.
            let Object::NetworkSpace(space) = object else {
                return Err(error(Kernel::WrongKind));
            };
            if !child.not_started() {
                return Err(error(Kernel::InvalidArgument));
            }
            // Its SLOT_NETWORK holds the space, and its other network slots
            // nothing, so that a container holds no network capability of
            // the machine's.
            for slot in SLOT_NETWORK..SLOT_NETWORK + NETWORK_SLOTS {
                // An empty slot is no error.
                let _ = caps::delete(SlotRef::new(child.cspace(), slot));
            }
            let from = SlotRef::new(user.cspace, a.what);
            let to = SlotRef::new(child.cspace(), SLOT_NETWORK);
            caps::derive(from, to, Derivation::COPY).map_err(cap_error)?;
            child.set_network(Some(space));
        }
        ObjectKind::File => join_file(user, &child, a.what)?,
        _ => return Err(error(Kernel::WrongKind)),
    }
    info!(
        "Memberships: process {} put process {} in its {}",
        user.process.number(),
        child.number(),
        kind.name()
    );
    answer(label, 0, [0; 8])
}

/// Whether `process` may put a process it made in another space than its
/// own: in no user map it may, with the space's capability; in one, only
/// with CAP_SYS_ADMIN there, as `setns` asks on Linux.
fn may_move(process: &ProcessObject) -> bool {
    let credentials = process.credentials();
    credentials.inside.as_ref().is_none_or(|inside| inside.credentials.capable(CAP_SYS_ADMIN))
}

/// The part of [`join`] for the file in the caller's slot `what`: a
/// terminal is the one `child` leads a session on once it runs
/// (`start_created` in [`super::posix`]'s `exec`), and a namespace file of
/// an IPC or cgroup namespace puts `child`, which has not run, in it, in its
/// record as `setns` stages it ([`super::linux::namespaces`]'s `add_join`),
/// the owner being the map the file guards. Out of line, so that `join`'s
/// frame does not hold it (ADR 0058).
///
/// # Errors
///
/// invalid_argument if the child has run; not_permitted for a namespace
/// and a caller in a user map without CAP_SYS_ADMIN in it and over the map
/// the file guards; wrong_kind for a terminal's master side, for a file
/// that is neither a terminal nor a namespace, and for a namespace of
/// another kind than IPC and cgroup.
#[inline(never)]
fn join_file(user: &UserRef, child: &ProcessObject, what: u32) -> Result<()> {
    let (_, object) = objects::lookup(user.cspace, what, ObjectKind::File, Rights::READ)?;
    let Object::File(file) = object else { return Err(error(Kernel::WrongKind)) };
    if let Some(side) = file.tty_handle().filter(|side| !side.master) {
        if !child.not_started() {
            return Err(error(Kernel::InvalidArgument));
        }
        let before = child.posix.lock().leads.replace(side.tty().clone());
        drop(before);
        return Ok(());
    }
    let Some(file) = namespace_file::namespace_file_of(&file.at.node) else {
        return Err(error(Kernel::WrongKind));
    };
    let space = file.object().clone();
    if !matches!(space, Space::Ipc(_) | Space::Cgroup(..)) {
        return Err(error(Kernel::WrongKind));
    }
    let owner = Owner::of(file.guard().cloned());
    if !may_move(&user.process) || !may_take(&user.process, file.guard()) {
        return Err(error(Kernel::NotPermitted));
    }
    if !child.not_started() {
        return Err(error(Kernel::InvalidArgument));
    }
    child.change_memberships(|now| {
        let mut record = now.clone();
        match &space {
            Space::Ipc(ipc) => {
                record.ipc = Some(ipc.clone());
                record.owners.ipc = owner.clone();
            }
            Space::Cgroup(domain, id) => {
                record.cgroup = Some((domain.clone(), *id));
                record.owners.cgroup = owner.clone();
            }
            _ => {}
        }
        Ok(record)
    })
}

/// Whether `process` may have a space that the user map `guard` owns, the
/// machine's for `None`: in no user map it may, as [`namespace_of`] and the
/// holder of a file let it; in one, only with CAP_SYS_ADMIN over `guard`.
fn may_take(process: &ProcessObject, guard: Option<&UserMapRef>) -> bool {
    let credentials = process.credentials();
    credentials.inside.is_none() || super::users::capable(&credentials, guard, CAP_SYS_ADMIN)
}

/// radix-process(2)'s `namespace_of`: puts in the caller's slot `to` a
/// capability, with the read, write, copy and transfer rights, to the
/// number space, user map, host name or network space that process `pid`,
/// as the caller numbers it, is in: how a container runtime joins a running
/// container (ADR 0634). A network space's has the rights of its kind, but the
/// control right for a caller in a user map only with CAP_NET_ADMIN over
/// the map that owns the space. The
/// caller's user must be the process's real user, as Linux asks of an open
/// of `/proc/<pid>/ns`; and a caller in a user map, which is as that user
/// to every process of its container, must have CAP_SYS_ADMIN over the map
/// that owns the space, as the `setns` that would use it asks. The method
/// needs the control right on the caller's own process, which
/// [`super::process`] checks.
///
/// # Errors
///
/// no_such_process if no process has that number; not_permitted;
/// invalid_argument if it is in no space of that kind (the machine's).
#[inline(never)]
pub fn namespace_of(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = NamespaceOfArgs::decode(args)?;
    let machine = numbers::named_by(&user.process, a.pid).ok_or(error(Kernel::NoSuchProcess))?;
    let process = super::posix::find_any_process(&user.process, machine)?;
    if process.user() != user.process.user() {
        return Err(error(Kernel::NotPermitted));
    }
    let link = match a.kind {
        NamespaceKind::Numbers => Namespace::Pid,
        NamespaceKind::Users => Namespace::User,
        NamespaceKind::Host => Namespace::Uts,
        NamespaceKind::Network => Namespace::Net,
        NamespaceKind::Ipc => Namespace::Ipc,
        NamespaceKind::Mount => Namespace::Mnt,
        NamespaceKind::Cgroup => Namespace::Cgroup,
    };
    let Linked { id, space, guard } = namespaces::linked(&process, link);
    if !may_take(&user.process, guard.as_ref()) {
        return Err(error(Kernel::NotPermitted));
    }
    // The kinds no capability stands for are files, as an open of the link
    // gives, which a Linux program joins with `setns`.
    if matches!(link, Namespace::Ipc | Namespace::Mnt | Namespace::Cgroup) {
        if matches!(space, Space::Machine) {
            return Err(error(Kernel::InvalidArgument));
        }
        namespace_file::make(user, link, id, space, guard, a.to, false)?;
        info!(
            "Memberships: process {} took the {} of process {}",
            user.process.number(),
            link.name(),
            process.number()
        );
        return answer(label, 0, [0; 8]);
    }
    let (kind, mut object) = match a.kind {
        NamespaceKind::Numbers => {
            (ObjectKind::NumberSpace, process.numbers().map(Object::NumberSpace))
        }
        NamespaceKind::Users => {
            let credentials = process.credentials();
            let map = credentials.inside.as_ref().map(|inside| inside.map.clone());
            (ObjectKind::UserMap, map.map(Object::UserMap))
        }
        NamespaceKind::Host => {
            (ObjectKind::HostName, super::host::held(&process).map(Object::HostName))
        }
        NamespaceKind::Network => {
            (ObjectKind::NetworkSpace, process.network().map(Object::NetworkSpace))
        }
        // Made into files above.
        NamespaceKind::Ipc | NamespaceKind::Mount | NamespaceKind::Cgroup => {
            return Err(error(Kernel::InvalidArgument));
        }
    };
    if object.is_none() {
        return Err(error(Kernel::InvalidArgument));
    }
    // A network space has the rights of its kind, which has no write right.
    // A caller in no map, which is no container's program, has them all.
    let credentials = user.process.credentials();
    let rights = if kind != ObjectKind::NetworkSpace {
        // To give to the processes it makes, as a runtime does.
        let pass_on = Rights::COPY.union(Rights::TRANSFER);
        Rights::READ.union(Rights::WRITE).union(pass_on)
    } else if credentials.inside.is_none() {
        kind.rights()
    } else {
        super::network_space::rights_with(&credentials, guard.as_ref())
    };
    objects::create(SlotRef::new(user.cspace, a.to), kind, rights, &mut object, None)?;
    info!(
        "Memberships: process {} took the {} of process {}",
        user.process.number(),
        kind.name(),
        process.number()
    );
    answer(label, 0, [0; 8])
}
