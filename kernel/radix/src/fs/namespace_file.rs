// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Namespace files (ADR 0634): what a Linux program's open of one of its
//! own `/proc/self/ns` links gives, as Linux's `nsfs` gives a file for a
//! namespace. The file names the namespace by its kind and its id, which
//! it shows as its inode number, so that `fstat` of it and the link's
//! `kind:[id]` agree; the Linux table answers its `NS_GET_*` requests
//! (`user::linux::namespaces`). Reads and writes fail, as on Linux.

use core::any::Any;

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_abi::process::PipeFlags;
use radix_linux::magic::Namespace;
use radix_vfs::{Access, Kind, Node, NodeRef, Stat, mem};

use super::own_file;
use crate::user::UserRef;

/// A namespace file's node.
pub struct NamespaceFile {
    /// The namespace's id.
    id: u64,
    /// Which link it was opened by.
    kind: Namespace,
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
}

/// The namespace file `node` is, if it is one.
pub fn namespace_file_of(node: &NodeRef) -> Option<&NamespaceFile> {
    radix_vfs::downcast::<NamespaceFile>(&**node)
}

/// Makes a file of namespace `kind` of id `id` in `user`'s slot `to`,
/// closed by `exec` if `close_on_exec`.
///
/// # Errors
///
/// no_memory, and the slot's status if the file cannot go there.
pub fn make(
    user: &UserRef,
    kind: Namespace,
    id: u64,
    to: u32,
    close_on_exec: bool,
) -> Result<(), Status> {
    let node: NodeRef =
        mem::arc(NamespaceFile { id, kind }).map_err(|_| Kernel::NoMemory.status(0))?;
    let flags = if close_on_exec { PipeFlags::CLOSE_ON_EXEC } else { PipeFlags::NONE };
    own_file::install(user, node, to, flags)
}
