// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! linuxd's filesystem (ADR 0621): `proc` and `sys`, which the sandbox
//! attaches at `/proc` and `/sys`, in Linux's text, and `.netlink`, the
//! files that stand for netlink sockets.
//!
//! [`LinuxFs`] is the `fuser::Filesystem`; it answers the kernel's
//! requests from [`tree::Tree`], which makes each file's text from what
//! the kernel keeps under `/processes`, `/kernel` and `/system`:
//!
//! - [`node`]: every node, and the number the kernel knows it by;
//! - [`tree`]: what is in each directory and what each file holds;
//! - [`task`], [`system`], [`cpu`], [`mounts`]: the texts, made from
//!   the kernel's, as Linux's proc(5) shows them;
//! - [`container`], [`cgroup`]: what a container's linuxd adds: the
//!   container's numbers, owners, host name and limits, and the cgroup
//!   files made from them;
//! - [`records`], [`text`]: the kernel's files, read;
//! - [`handles`]: what each open handle reads;
//! - [`kernel`]: the machine, which the host's tests replace.
//!
//! The kernel's FUSE keeps one handle for each node it has open, so the
//! snapshot a program reads is made when the handle is opened and again
//! at each read of offset 0 after the first, which is what a new
//! `open(2)` of the file reads on Linux. The settings of `/proc/sys/net`
//! are the reading process's network space's (ADR 0638), so each read of
//! one makes its text again, and a write changes the space.
//!
//! When a file shows something Linux's does not, find its node in
//! [`node`], and follow it to the generator that makes its text.

mod cgroup;
pub mod container;
mod cpu;
mod handles;
mod interface;
mod kernel;
mod mounts;
mod node;
mod records;
mod system;
mod task;
mod text;
mod tree;

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::SystemTime;

use fuser::consts::FOPEN_DIRECT_IO;
use fuser::{
    FileAttr, FileType, Filesystem, ReplyAttr, ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry,
    ReplyOpen, ReplyStatfs, ReplyWrite, Request, Session, SessionACL, TimeOrNow,
};

use self::container::Container;
use self::handles::Handles;
use self::kernel::Machine;
use self::node::{Kind, Node};
use self::tree::{Attr, Tree};
use crate::netlink::Netlinks;

/// The filesystem.
pub struct LinuxFs {
    tree: Tree<Machine>,
    netlinks: Arc<Netlinks>,
    /// When the kernel started, which every node's times say.
    boot: SystemTime,
    handles: Handles,
}

impl LinuxFs {
    /// The filesystem, whose `.netlink` files are `netlinks`' sockets: the
    /// machine's, or `container`'s when linuxd serves one.
    pub fn new(netlinks: Arc<Netlinks>, container: Option<Box<dyn Container>>) -> LinuxFs {
        let owner = (sysapi::process::uid(), sysapi::process::gid());
        let mounts = std::env::var(mounts::VARIABLE).ok().filter(|path| !path.is_empty());
        let score = std::env::var(tree::OOM_SCORE_ADJ).ok().and_then(|score| score.parse().ok());
        let tree = Tree::new(Machine, Arc::clone(&netlinks), mounts, owner)
            .with_oom_score_adj(score.unwrap_or(0));
        let tree = match container {
            Some(container) => tree.in_container(container),
            None => tree,
        };
        let boot = tree.boot_time();
        // The time in seconds differs between one linuxd and the next.
        let seconds = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(1, |elapsed| elapsed.as_secs());
        LinuxFs {
            tree,
            netlinks,
            boot,
            handles: Handles::new(u32::try_from(seconds % (1 << 32)).unwrap_or(1)),
        }
    }

    /// The attributes of a node as the protocol shows them.
    fn file_attr(&self, attr: &Attr) -> FileAttr {
        let kind = match attr.kind {
            Kind::Directory => FileType::Directory,
            Kind::File => FileType::RegularFile,
            Kind::Link => FileType::Symlink,
        };
        FileAttr {
            ino: attr.node.number(),
            size: attr.size,
            blocks: 0,
            atime: self.boot,
            mtime: self.boot,
            ctime: self.boot,
            crtime: self.boot,
            kind,
            perm: attr.mode,
            nlink: if attr.kind == Kind::Directory { 2 } else { 1 },
            uid: attr.user,
            gid: attr.group,
            rdev: 0,
            blksize: 4096,
            flags: 0,
        }
    }

    /// The node with number `ino`, or ENOENT.
    fn node(ino: u64) -> Result<Node, i32> {
        Node::of_number(ino).ok_or(libc::ENOENT)
    }
}

/// The bytes of `bytes` that a read of `size` bytes at `offset` gives.
fn window(bytes: &[u8], offset: u64, size: u32) -> &[u8] {
    let start = usize::try_from(offset).map_or(bytes.len(), |start| start.min(bytes.len()));
    let end = start.saturating_add(size as usize).min(bytes.len());
    &bytes[start..end]
}

impl Filesystem for LinuxFs {
    fn lookup(&mut self, req: &Request<'_>, parent: u64, name: &OsStr, reply: ReplyEntry) {
        let found = Self::node(parent).and_then(|parent| {
            let name = name.to_str().ok_or(libc::ENOENT)?;
            self.tree.lookup(parent, name, u64::from(req.pid()))
        });
        match found {
            Ok(attr) => reply.entry(&attr.node.timeout(), &self.file_attr(&attr), 0),
            Err(errno) => reply.error(errno),
        }
    }

    fn getattr(&mut self, req: &Request<'_>, ino: u64, _fh: Option<u64>, reply: ReplyAttr) {
        match Self::node(ino).and_then(|node| self.tree.attr(node, u64::from(req.pid()))) {
            Ok(attr) => reply.attr(&attr.node.timeout(), &self.file_attr(&attr)),
            Err(errno) => reply.error(errno),
        }
    }

    #[allow(clippy::too_many_arguments, reason = "the signature fuser's trait gives it")]
    fn setattr(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        mode: Option<u32>,
        uid: Option<u32>,
        gid: Option<u32>,
        size: Option<u64>,
        atime: Option<TimeOrNow>,
        mtime: Option<TimeOrNow>,
        ctime: Option<SystemTime>,
        _fh: Option<u64>,
        crtime: Option<SystemTime>,
        chgtime: Option<SystemTime>,
        bkuptime: Option<SystemTime>,
        flags: Option<u32>,
        reply: ReplyAttr,
    ) {
        // `echo 1 > /proc/sys/net/ipv4/ip_forward` opens with O_TRUNC,
        // which a setting takes as Linux's sysctls do: it cuts nothing.
        // Nothing else of a file here is set.
        let only_cut = size == Some(0)
            && mode.is_none()
            && uid.is_none()
            && gid.is_none()
            && atime.is_none()
            && mtime.is_none()
            && ctime.is_none()
            && crtime.is_none()
            && chgtime.is_none()
            && bkuptime.is_none()
            && flags.is_none();
        let node = Self::node(ino).ok().filter(|node| only_cut && node.setting().is_some());
        match node.map(|node| self.tree.attr(node, u64::from(req.pid()))) {
            Some(Ok(attr)) => reply.attr(&attr.node.timeout(), &self.file_attr(&attr)),
            Some(Err(errno)) => reply.error(errno),
            None => reply.error(libc::EPERM),
        }
    }

    fn readlink(&mut self, req: &Request<'_>, ino: u64, reply: ReplyData) {
        match Self::node(ino).and_then(|node| self.tree.readlink(node, u64::from(req.pid()))) {
            Ok(target) => reply.data(&target),
            Err(errno) => reply.error(errno),
        }
    }

    fn open(&mut self, req: &Request<'_>, ino: u64, _flags: i32, reply: ReplyOpen) {
        let node = match Self::node(ino) {
            Ok(node) => node,
            Err(errno) => return reply.error(errno),
        };
        let snapshot = match node {
            Node::Socket(id) if self.netlinks.exists(id) => None,
            Node::Socket(_) => return reply.error(libc::ENOENT),
            node => match self.tree.open(node, u64::from(req.pid())) {
                Ok(bytes) => Some(bytes),
                Err(errno) => return reply.error(errno),
            },
        };
        let fh = self.handles.open(node, snapshot);
        reply.opened(fh, FOPEN_DIRECT_IO);
    }

    #[allow(clippy::too_many_arguments, reason = "the signature fuser's trait gives it")]
    fn read(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        fh: u64,
        offset: i64,
        size: u32,
        _flags: i32,
        _lock_owner: Option<u64>,
        reply: ReplyData,
    ) {
        let Ok(offset) = u64::try_from(offset) else { return reply.error(libc::EINVAL) };
        if let Some(id) = crate::netlink::id_of(ino) {
            return match self.netlinks.read(id, size as usize) {
                Ok(bytes) => reply.data(&bytes),
                Err(errno) => reply.error(errno),
            };
        }
        let node = match Self::node(ino) {
            Ok(node) => node,
            Err(errno) => return reply.error(errno),
        };
        let tree = &self.tree;
        let asker = u64::from(req.pid());
        // A setting is the reader's space's, and the kernel shares one
        // handle among every opener of a node, so each read makes its text
        // again for the one that reads, rather than reading a snapshot of
        // another reader's.
        if node.setting().is_some() {
            return match tree.open(node, asker) {
                Ok(bytes) => reply.data(window(&bytes, offset, size)),
                Err(errno) => reply.error(errno),
            };
        }
        match self.handles.snapshot(fh, node, offset, || tree.open(node, asker)) {
            Ok(bytes) => reply.data(window(bytes, offset, size)),
            Err(errno) => reply.error(errno),
        }
    }

    #[allow(clippy::too_many_arguments, reason = "the signature fuser's trait gives it")]
    fn write(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        _fh: u64,
        _offset: i64,
        data: &[u8],
        _write_flags: u32,
        _flags: i32,
        _lock_owner: Option<u64>,
        reply: ReplyWrite,
    ) {
        match crate::netlink::id_of(ino) {
            Some(id) => match self.netlinks.write(id, data) {
                Ok(written) => reply.written(u32::try_from(written).unwrap_or(u32::MAX)),
                Err(errno) => reply.error(errno),
            },
            // The one file a program writes is a setting of its network
            // space, whose text a write replaces whatever the offset.
            None => match Self::node(ino)
                .and_then(|node| self.tree.write(node, u64::from(req.pid()), data))
            {
                Ok(()) => reply.written(u32::try_from(data.len()).unwrap_or(u32::MAX)),
                Err(errno) => reply.error(errno),
            },
        }
    }

    fn flush(
        &mut self,
        _req: &Request<'_>,
        _ino: u64,
        _fh: u64,
        _lock_owner: u64,
        reply: ReplyEmpty,
    ) {
        reply.ok();
    }

    #[allow(clippy::too_many_arguments, reason = "the signature fuser's trait gives it")]
    fn release(
        &mut self,
        _req: &Request<'_>,
        _ino: u64,
        fh: u64,
        _flags: i32,
        _lock_owner: Option<u64>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        // A handle an earlier linuxd gave is not in the table, and its
        // socket is gone with that linuxd.
        if let Some(id) = self.handles.release(fh) {
            self.netlinks.release(id);
        }
        reply.ok();
    }

    fn opendir(&mut self, _req: &Request<'_>, ino: u64, _flags: i32, reply: ReplyOpen) {
        match Self::node(ino) {
            Ok(node) if node.kind() == Kind::Directory => reply.opened(0, 0),
            Ok(_) => reply.error(libc::ENOTDIR),
            Err(errno) => reply.error(errno),
        }
    }

    fn readdir(
        &mut self,
        req: &Request<'_>,
        ino: u64,
        _fh: u64,
        offset: i64,
        mut reply: ReplyDirectory,
    ) {
        let listed = Self::node(ino).and_then(|dir| {
            let mut entries = vec![(1, dir, ".".to_string()), (2, dir.parent(), "..".to_string())];
            let children = self.tree.children(dir, u64::from(req.pid()))?;
            entries
                .extend(children.into_iter().map(|child| (child.cookie, child.node, child.name)));
            Ok(entries)
        });
        let entries = match listed {
            Ok(entries) => entries,
            Err(errno) => return reply.error(errno),
        };
        for (cookie, node, name) in entries.into_iter().filter(|entry| entry.0 > offset) {
            let kind = match node.kind() {
                Kind::Directory => FileType::Directory,
                Kind::File => FileType::RegularFile,
                Kind::Link => FileType::Symlink,
            };
            if reply.add(node.number(), cookie, kind, name) {
                break;
            }
        }
        reply.ok();
    }

    fn releasedir(
        &mut self,
        _req: &Request<'_>,
        _ino: u64,
        _fh: u64,
        _flags: i32,
        reply: ReplyEmpty,
    ) {
        reply.ok();
    }

    fn statfs(&mut self, _req: &Request<'_>, _ino: u64, reply: ReplyStatfs) {
        reply.statfs(0, 0, 0, 0, 0, 4096, 255, 4096);
    }
}

/// Serves `fs` on `connection`, a description of `/devices/fuse`, until
/// the kernel lets go of it; `again` when linuxd was started again, so
/// that the session takes up the connection without waiting for `INIT`.
pub fn serve(
    fs: LinuxFs,
    connection: OwnedFd,
    #[cfg_attr(
        not(target_os = "radix"),
        allow(unused_variables, reason = "only Radix's fuser can take up a connection")
    )]
    again: bool,
) -> std::io::Result<()> {
    #[cfg(target_os = "radix")]
    let mut session = if again {
        Session::from_fd_initialized(fs, connection, SessionACL::All)
    } else {
        Session::from_fd(fs, connection, SessionACL::All)
    };
    // The host's fuser, crates.io's, cannot start a session as
    // initialized; the host builds only to test the parts.
    #[cfg(not(target_os = "radix"))]
    let mut session = Session::from_fd(fs, connection, SessionACL::All);
    session.run()
}
