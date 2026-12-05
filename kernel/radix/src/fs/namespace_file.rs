// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Namespace files (ADR 0634, 0639): what a Linux program's open of one of
//! its own or its user's other processes' `/proc/<n>/ns` links gives, as
//! Linux's `nsfs` gives a file for a namespace. The file names the namespace
//! by its kind and its id, which it shows as its inode number, so that
//! `fstat` of it and the link's `kind:[id]` agree, and holds the namespace
//! itself ([`Space`]), which `setns` joins; the Linux table answers its
//! `NS_GET_*` requests (`user::linux::namespaces`). Reads and writes fail,
//! as on Linux.

use core::any::Any;

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_abi::process::PipeFlags;
use radix_cap::Rights;
use radix_linux::magic::Namespace;
use radix_vfs::{Access, Kind, Node, NodeRef, Stat, mem};

use super::own_file;
use crate::domains::DomainRef;
use crate::fs::shm::ipc::IpcRef;
use crate::net::space::SpaceRef as NetworkRef;
use crate::user::UserRef;
use crate::user::host::HostNameRef;
use crate::user::memberships::MountSpace;
use crate::user::numbers::NumbersRef;
use crate::user::users::UserMapRef;

/// The namespace a file stands for: what `setns` joins, and where the
/// kinds of Dukovo that have no object keep their one (ADR 0639).
#[derive(Clone)]
pub enum Space {
    /// The machine's namespace of its kind, which has no object, or a kind
    /// Dukovo has no namespaces of (time).
    Machine,
    /// A number space (`pid`, `pid_for_children`).
    Numbers(NumbersRef),
    /// A user map.
    Users(UserMapRef),
    /// A host name, with the rights of the capability it was held by.
    Host(HostNameRef, Rights),
    /// The place of System V objects (`ipc`).
    Ipc(IpcRef),
    /// A mount namespace (`mnt`).
    Mount(MountSpace),
    /// A cgroup namespace (`cgroup`): the domain it is rooted at, and its
    /// id.
    Cgroup(DomainRef, u64),
    /// A network space (`net`).
    Network(NetworkRef),
}

/// A namespace file's node.
pub struct NamespaceFile {
    /// The namespace's id.
    id: u64,
    /// Which link it was opened by.
    kind: Namespace,
    /// The namespace itself.
    object: Space,
    /// The user map a process needs CAP_SYS_ADMIN over to join it: the
    /// map that owns the namespace (a user namespace's own); `None` for
    /// the machine's, which no process in a map has it over.
    guard: Option<UserMapRef>,
}

impl Node for NamespaceFile {
    fn stat(&self) -> Stat {
        // A regular file, as nsfs's are.
        Stat { kind: Kind::File, ..own_file::stat(self.id) }
    }

    fn access(&self) -> Access {
        // Root's, and readable by all, as nsfs's are.
        Access { owner: 0, group: 0, mode: 0o444 }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl NamespaceFile {
    /// The namespace's id.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Which link it was opened by.
    pub fn kind(&self) -> Namespace {
        self.kind
    }

    /// The namespace itself.
    pub fn object(&self) -> &Space {
        &self.object
    }

    /// The map a process needs CAP_SYS_ADMIN over to join it.
    pub fn guard(&self) -> Option<&UserMapRef> {
        self.guard.as_ref()
    }
}

/// The namespace file `node` is, if it is one.
pub fn namespace_file_of(node: &NodeRef) -> Option<&NamespaceFile> {
    radix_vfs::downcast::<NamespaceFile>(&**node)
}

/// Makes a file of namespace `kind` of id `id`, which is `object` and
/// guarded by `guard`, in `user`'s slot `to`, closed by `exec` if
/// `close_on_exec`.
///
/// # Errors
///
/// no_memory, and the slot's status if the file cannot go there.
pub fn make(
    user: &UserRef,
    kind: Namespace,
    id: u64,
    object: Space,
    guard: Option<UserMapRef>,
    to: u32,
    close_on_exec: bool,
) -> Result<(), Status> {
    let node: NodeRef = mem::arc(NamespaceFile { id, kind, object, guard })
        .map_err(|_| Kernel::NoMemory.status(0))?;
    let flags = if close_on_exec { PipeFlags::CLOSE_ON_EXEC } else { PipeFlags::NONE };
    own_file::install(user, node, to, flags)
}
