// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tree: what is in each directory, what each node's attributes are,
//! and what a file or link holds, made from what [`Kernel`] reads of the
//! machine and what [`Netlinks`] keeps.
//!
//! [`super::LinuxFs`] answers the kernel's requests through it, and its
//! methods are free of the FUSE protocol so that the host's tests walk the
//! tree on a [`super::kernel::Fake`] machine. A process's files are the
//! kernel's `/processes/<n>` read afresh at each call: a process that has
//! ended is a node that fails with ENOENT, as Linux's does. Their owners,
//! modes and who may look into them follow proc(5) (`Tree::look`), but that
//! no one may write a file linuxd takes no write of. What depends on
//! the network a process is in is made for the process that asks: its
//! `net` files are those of `/processes/<n>/net`, and the settings of
//! `/proc/sys/net/ipv4` are its network space's (ADR 0638), which a write
//! changes, and so are the interfaces of `/sys/class/net` with their
//! `statistics` (`interface`).
//!
//! When a path under `/proc` or `/sys` answers wrongly, find the node in
//! [`super::node`]'s table, then the generator in [`super::task`],
//! [`super::system`] or [`super::cpu`] it names, and read the kernel's
//! file it is made from (radix-proc(5), radix-sysfs(5)).

use std::sync::Arc;
use std::time::SystemTime;

use radix_abi::{file, names, network};

use super::cgroup::{self, CgroupFile, Members};
use super::container::{Container, Look};
use super::cpu::Processor;
use super::interface;
use super::kernel::{Kernel, errno_of};
use super::mounts;
use super::node::{CpuEntry, Entry, Fixed, Generated, InterfaceEntry, Kind, Node, Target, What};
use super::records::{self, Descriptor, Process, Thread};
use super::system::{self, Population};
use super::task::{self, Task};
use super::text::{decimal, number};
use crate::netlink::Netlinks;
use crate::netlink::space::{Space, loopback_stats, space_links};

/// What a failed call answers: an errno.
pub type Errno = i32;

/// Where a machine keeps its name.
const HOSTNAME_FILE: &str = "/system/settings/hostname";

/// Where the places in a listing of the names that come and go start: the
/// tree's fixed names come before.
const DYNAMIC_COOKIE: i64 = 1000;

/// What a node is, for `getattr` and `lookup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr {
    /// The node.
    pub node: Node,
    /// What it is.
    pub kind: Kind,
    /// The bytes of a link's target, and 0 for the rest: a file's size is
    /// known only when it is opened, as on Linux.
    pub size: u64,
    /// Its owner.
    pub user: u32,
    /// Its group.
    pub group: u32,
    /// Its permission bits.
    pub mode: u16,
}

/// A name in a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// Its place in the listing, which a `READDIR` that goes on from it
    /// asks after.
    pub cookie: i64,
    /// Its name.
    pub name: String,
    /// The node it names.
    pub node: Node,
}

/// The tree of `/proc`, `/sys` and `.netlink`.
pub struct Tree<K: Kernel> {
    kernel: K,
    netlinks: Arc<Netlinks>,
    /// The file the launcher wrote the sandbox's mounts to.
    mounts: Option<String>,
    /// The user and group of linuxd, who owns the socket files: its own
    /// ids, in a container too, as the kernel checks linuxd's own opening
    /// of them against those.
    owner: (u32, u32),
    /// The container linuxd serves, if it serves one: its processes by
    /// their numbers there, its owners, its host name and its limits.
    container: Option<Box<dyn Container>>,
    /// What each process's `oom_score_adj` shows: a container's
    /// `process.oomScoreAdj`, which Hull gives in [`OOM_SCORE_ADJ`], kept
    /// and shown, as the kernel's out-of-memory policy is by domain (ADR
    /// 0029); 0 otherwise.
    oom_score_adj: i32,
}

/// The environment variable in which Hull gives a container's
/// `process.oomScoreAdj`.
pub const OOM_SCORE_ADJ: &str = "LINUXD_OOM_SCORE_ADJ";

impl<K: Kernel> Tree<K> {
    /// The tree of a machine, whose sockets are `netlinks`' and whose
    /// mounts are in the file `mounts` names, if any; linuxd runs as
    /// `owner`, a user and group.
    pub fn new(
        kernel: K,
        netlinks: Arc<Netlinks>,
        mounts: Option<String>,
        owner: (u32, u32),
    ) -> Tree<K> {
        Tree { kernel, netlinks, mounts, owner, container: None, oom_score_adj: 0 }
    }

    /// The tree with `score` as each process's `oom_score_adj`.
    #[must_use]
    pub fn with_oom_score_adj(mut self, score: i32) -> Tree<K> {
        self.oom_score_adj = score;
        self
    }

    /// The tree of a container: only the processes that have a number in
    /// its space, shown by those numbers, with the owners its user map
    /// gives, and its host name and limits. The socket files keep
    /// linuxd's own owner: linuxd opens them through its own root, as
    /// itself, and no view of the container's reaches them.
    #[must_use]
    pub fn in_container(mut self, container: Box<dyn Container>) -> Tree<K> {
        self.container = Some(container);
        self
    }

    /// The number in the reader's space of the process or thread with
    /// machine number `machine`: its own where linuxd serves no container.
    fn local_of(&self, machine: u64) -> Option<u64> {
        match &self.container {
            Some(container) => container.local(machine),
            None => Some(machine),
        }
    }

    /// The machine number of the process or thread the reader's number
    /// `local` names: ENOENT where the container's space has none, which
    /// is the answer for a process of another container too.
    fn machine_of(&self, local: u64) -> Result<u64, Errno> {
        match &self.container {
            Some(container) => container.machine(local).ok_or(libc::ENOENT),
            None => Ok(local),
        }
    }

    /// Whether this linuxd shows `node`: a container's files only in a
    /// container.
    fn shown(&self, node: Node) -> bool {
        let inside = self.container.is_some();
        match node {
            Node::Fixed(fixed) => {
                inside || !matches!(fixed.what(), What::Generated(Generated::Cgroup(_)))
            }
            Node::Process { entry, .. } => inside || !entry.in_container_only(),
            _ => true,
        }
    }

    /// The reader's number for the process that asks, from its machine
    /// number; 0 where it has none in the container's space.
    fn reader(&self, asker: u64) -> u64 {
        self.local_of(asker).unwrap_or(0)
    }

    /// The bytes of the kernel's file `path`.
    fn read(&self, path: &str) -> Result<Vec<u8>, Errno> {
        self.kernel.read(path).map_err(|error| errno_of(&error))
    }

    /// The names in the kernel's directory `path`.
    fn names(&self, path: &str) -> Result<Vec<String>, Errno> {
        self.kernel.names(path).map_err(|error| errno_of(&error))
    }

    /// When the kernel started, which every node's times say: the one
    /// time the kernel keeps for the machine.
    pub fn boot_time(&self) -> SystemTime {
        let nanoseconds =
            self.read("/processes/stat").ok().and_then(|text| number(&text, "boot_time_ns"));
        SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(nanoseconds.unwrap_or(0))
    }

    /// The process `pid`, as the kernel describes it: ENOENT once it has
    /// gone.
    fn process(&self, pid: u32) -> Result<Process, Errno> {
        let machine = self.machine_of(u64::from(pid))?;
        let status = self.read(&format!("/processes/{machine}/status"))?;
        let mut process = Process::parse(&status);
        if let Some(container) = &self.container {
            let local = |machine: u64| container.local(machine);
            process.number = u64::from(pid);
            // A parent, group or session outside the container has no
            // number in it: 0, as `getppid` answers.
            process.parent = local(process.parent).unwrap_or(0);
            process.process_group = local(process.process_group).unwrap_or(0);
            process.session = local(process.session).unwrap_or(0);
            process.terminal_group = process.terminal_group.and_then(local);
            // Started on the container's CLOCK_BOOTTIME, as Linux shows a
            // start time in a time namespace.
            process.started_ns =
                process.started_ns.saturating_add_signed(container.boottime_offset_ns());
            let users = container.users();
            process.user = users.user(process.user);
            process.group = users.group(process.group);
        }
        Ok(process)
    }

    /// Who owns the files of `process`, and whether the process `asker` may
    /// look into it: open its `maps` and `environ`, and read where its
    /// `exe`, `cwd`, `root` and `fd` links lead. In a container both are by
    /// the ids inside it, as Linux has them (the effective user and group,
    /// and its ptrace access check). Outside one, every program linuxd
    /// answers acts for the person linuxd runs as, who may look into their
    /// own processes, and root into any.
    fn look(&self, asker: u64, process: &Process) -> Result<Look, Errno> {
        let (user, group) = (process.user, process.group);
        let Some(container) = &self.container else {
            let may_look = self.owner.0 == user || self.owner.0 == 0;
            return Ok(Look { user, group, may_look });
        };
        let machine = self.machine_of(process.number)?;
        // A process that has not taken the container's user map yet is only
        // its own to look into.
        let alone = Look { user, group, may_look: asker == machine };
        Ok(container.look(asker, machine).unwrap_or(alone))
    }

    /// EACCES unless the process `asker` may look into process `pid`.
    fn check_look(&self, asker: u64, pid: u32) -> Result<(), Errno> {
        if self.look(asker, &self.process(pid)?)?.may_look { Ok(()) } else { Err(libc::EACCES) }
    }

    /// What `parse` makes of the lines of file `file` of process `pid`.
    fn lines_of<T>(
        &self,
        pid: u32,
        file: &str,
        parse: fn(&[u8]) -> Option<T>,
    ) -> Result<Vec<T>, Errno> {
        let machine = self.machine_of(u64::from(pid))?;
        let mut parsed = Vec::new();
        self.kernel
            .lines(&format!("/processes/{machine}/{file}"), &mut |line| parsed.extend(parse(line)))
            .map_err(|error| errno_of(&error))?;
        Ok(parsed)
    }

    /// The threads of process `pid`, by their numbers in the reader's
    /// space.
    fn threads(&self, pid: u32) -> Result<Vec<Thread>, Errno> {
        let mut threads = self.lines_of(pid, "threads", Thread::parse)?;
        if self.container.is_some() {
            threads.retain_mut(|thread| match self.local_of(thread.number) {
                Some(local) => {
                    thread.number = local;
                    true
                }
                None => false,
            });
        }
        Ok(threads)
    }

    /// The file descriptors of process `pid`.
    fn descriptors(&self, pid: u32) -> Result<Vec<Descriptor>, Errno> {
        self.lines_of(pid, "files", Descriptor::parse)
    }

    /// The processes the reader sees, as pairs of their numbers there and
    /// their machine numbers, in the order of the first: those of
    /// `/processes` that have a number in the container's space, which
    /// leaves out linuxd's own.
    fn processes(&self) -> Result<Vec<(u64, u64)>, Errno> {
        let mut found: Vec<(u64, u64)> = self
            .names("/processes")?
            .iter()
            .filter_map(|name| decimal(name))
            .filter_map(|machine| Some((self.local_of(machine)?, machine)))
            .collect();
        found.sort_unstable();
        Ok(found)
    }

    /// How many CPUs the kernel runs.
    fn cpus(&self) -> Result<u32, Errno> {
        let text = self.read("/kernel/cpus")?;
        let count = std::str::from_utf8(&text).ok().and_then(|text| text.trim().parse().ok());
        count.filter(|&count| count > 0).ok_or(libc::EIO)
    }

    /// The network interfaces the process `asker` sees, by their numbers
    /// and names, in the order of their numbers: its network space's
    /// links, or for a process in the machine's network, the kernel's.
    /// Every name under `/sys/class/net` is looked up through this, so a
    /// space's answer comes from its `links` alone.
    fn interfaces(&self, asker: u64) -> Result<Vec<(u32, String)>, Errno> {
        let Some(space) = self.space_of(asker)? else {
            return self.machine_interfaces();
        };
        let mut found: Vec<(u32, String)> =
            space.links()?.into_iter().map(|link| (link.index, link.name)).collect();
        found.sort_by_key(|&(index, _)| index);
        Ok(found)
    }

    /// The machine's network interfaces, as the kernel numbers and names
    /// them, in the order of their numbers.
    fn machine_interfaces(&self) -> Result<Vec<(u32, String)>, Errno> {
        let mut found = Vec::new();
        for name in self.names("/kernel/class/net")? {
            let text = self.read(&format!("/kernel/class/net/{name}/ifindex"))?;
            let index = std::str::from_utf8(&text).ok().and_then(|text| text.trim().parse().ok());
            if let Some(index) = index {
                found.push((index, name));
            }
        }
        found.sort();
        Ok(found)
    }

    /// The name of the interface numbered `index`, among those the
    /// process `asker` sees.
    fn interface_name(&self, index: u32, asker: u64) -> Result<String, Errno> {
        let interfaces = self.interfaces(asker)?;
        let (_, name) =
            interfaces.into_iter().find(|(number, _)| *number == index).ok_or(libc::ENOENT)?;
        Ok(name)
    }

    /// The text of file `entry` of the interface numbered `index`, for the
    /// process `asker`: made from the link of its network space as netlink
    /// lists it, with `lo`'s counters from the `net/dev` of the asker, or
    /// read from the kernel's folder of the machine's interface.
    fn interface_file(
        &self,
        index: u32,
        entry: InterfaceEntry,
        asker: u64,
    ) -> Result<Vec<u8>, Errno> {
        let Some(space) = self.space_of(asker)? else {
            let (_, name) = self
                .machine_interfaces()?
                .into_iter()
                .find(|(number, _)| *number == index)
                .ok_or(libc::ENOENT)?;
            let file = if entry.in_statistics() {
                format!("statistics/{}", entry.name())
            } else {
                entry.name().to_string()
            };
            return self.read(&format!("/kernel/class/net/{name}/{file}"));
        };
        let dev = self.read(&format!("/processes/{asker}/net/dev"))?;
        let links = space_links(&*space, loopback_stats(&String::from_utf8_lossy(&dev)));
        let (_, link) = links.iter().find(|(_, link)| link.index == index).ok_or(libc::ENOENT)?;
        interface::text(entry, link).map(String::into_bytes).ok_or(libc::EISDIR)
    }

    /// The processor linuxd runs on.
    fn processor(&self) -> Processor {
        Processor::read(&|leaf, sub| self.kernel.cpuid(leaf, sub))
    }

    /// The text of the sandbox's mounts.
    fn mounts_text(&self) -> Result<Vec<u8>, Errno> {
        match &self.mounts {
            Some(path) => self.read(path),
            None => Ok(mounts::ROOT_ONLY.as_bytes().to_vec()),
        }
    }

    /// The node named `name` in directory `parent`, whether or not it is
    /// there.
    fn child_node(&self, parent: Node, name: &str, asker: u64) -> Result<Node, Errno> {
        let node = self.named_node(parent, name, asker)?;
        if self.shown(node) { Ok(node) } else { Err(libc::ENOENT) }
    }

    /// The node named `name` in `parent`, shown or not.
    fn named_node(&self, parent: Node, name: &str, asker: u64) -> Result<Node, Errno> {
        if parent == Node::Fixed(Fixed::SysClassNet) {
            let interfaces = self.interfaces(asker)?;
            let (index, _) =
                interfaces.into_iter().find(|(_, found)| found == name).ok_or(libc::ENOENT)?;
            return Node::interface(u64::from(index), InterfaceEntry::Dir).ok_or(libc::ENOENT);
        }
        parent.child(name).ok_or(libc::ENOENT)
    }

    /// The node named `name` in directory `parent`, and its attributes,
    /// for the process `asker`.
    pub fn lookup(&self, parent: Node, name: &str, asker: u64) -> Result<Attr, Errno> {
        if parent.kind() != Kind::Directory {
            return Err(libc::ENOTDIR);
        }
        let node = match name {
            "." => parent,
            ".." => parent.parent(),
            // A walk followed the link of a descriptor that has no path,
            // to a pipe or a socket: ENXIO, as Linux's open of a socket's
            // link gives, from which the kernel goes to the descriptor
            // itself (ADR 0648), as it does for the link named at once.
            name if matches!(parent, Node::Process { entry: Entry::Fd, .. })
                && records::pathless_target(name) =>
            {
                return Err(libc::ENXIO);
            }
            name => self.child_node(parent, name, asker)?,
        };
        self.attr(node, asker)
    }

    /// The attributes of `node`, for the process `asker`; ENOENT if the
    /// process, thread, descriptor, CPU, interface or socket it belongs
    /// to is gone.
    pub fn attr(&self, node: Node, asker: u64) -> Result<Attr, Errno> {
        if !self.shown(node) {
            return Err(libc::ENOENT);
        }
        let reader = self.reader(asker);
        let kind = node.kind();
        let mut mode = mode_of(node, kind);
        let (user, group, size) = match node {
            Node::Fixed(fixed) => (0, 0, fixed_size(fixed, reader)),
            Node::Process { pid, entry } => {
                let process = self.process(pid)?;
                let look = self.look(asker, &process)?;
                (look.user, look.group, process_link_size(&process, entry, kind, look))
            }
            Node::Thread { pid, tid, entry } => {
                let process = self.process(pid)?;
                if !self.threads(pid)?.iter().any(|thread| thread.number == u64::from(tid)) {
                    return Err(libc::ENOENT);
                }
                let look = self.look(asker, &process)?;
                (look.user, look.group, process_link_size(&process, entry, kind, look))
            }
            Node::Descriptor { pid, fd } => {
                let look = self.look(asker, &self.process(pid)?)?;
                let descriptor = self.descriptor(pid, fd)?;
                mode = descriptor_mode(&descriptor);
                let size = if look.may_look { descriptor.target().len() as u64 } else { 0 };
                (look.user, look.group, size)
            }
            Node::Cpu { cpu, .. } => {
                if cpu >= self.cpus()? {
                    return Err(libc::ENOENT);
                }
                (0, 0, 0)
            }
            Node::Interface { index, .. } => {
                self.interface_name(index, asker)?;
                (0, 0, 0)
            }
            Node::Socket(id) => {
                if !self.netlinks.exists(id) {
                    return Err(libc::ENOENT);
                }
                (self.owner.0, self.owner.1, 0)
            }
        };
        let (user, group) =
            if node == Node::Fixed(Fixed::Netlink) { self.owner } else { (user, group) };
        Ok(Attr { node, kind, size, user, group, mode })
    }

    /// Descriptor `fd` of process `pid`.
    fn descriptor(&self, pid: u32, fd: u32) -> Result<Descriptor, Errno> {
        let mut descriptors = self.descriptors(pid)?.into_iter();
        descriptors.find(|descriptor| descriptor.fd == fd).ok_or(libc::ENOENT)
    }

    /// What the link `node` holds, for the thread `thread` of the process
    /// `asker`: EACCES for one that leads into a process `asker` may not
    /// look into.
    pub fn readlink(&self, node: Node, asker: u64, thread: u64) -> Result<Vec<u8>, Errno> {
        match node {
            Node::Fixed(fixed) => match fixed.what() {
                What::Link(target) => {
                    target_of(target, self.reader(asker), self.reader(thread)).ok_or(libc::ENOENT)
                }
                _ => Err(libc::EINVAL),
            },
            Node::Process { pid, entry } | Node::Thread { pid, entry, .. }
                if entry.kind() == Kind::Link =>
            {
                let process = self.process(pid)?;
                if !self.look(asker, &process)?.may_look {
                    return Err(libc::EACCES);
                }
                process_link(&process, entry)
            }
            Node::Descriptor { pid, fd } => {
                self.check_look(asker, pid)?;
                Ok(self.descriptor(pid, fd)?.target())
            }
            _ => Err(libc::EINVAL),
        }
    }

    /// The names in directory `dir`, in the order of their places, for the
    /// process `asker` (a machine number, or 0), whose network space the
    /// interfaces of `/sys/class/net` are.
    pub fn children(&self, dir: Node, asker: u64) -> Result<Vec<Child>, Errno> {
        if dir.kind() != Kind::Directory {
            return Err(libc::ENOTDIR);
        }
        let mut children = match dir {
            Node::Fixed(fixed) => self.fixed_children(fixed, asker)?,
            Node::Process { pid, entry: Entry::Dir } => {
                self.process(pid)?;
                listed(
                    Entry::process_children()
                        .iter()
                        .map(|e| (e.name().to_string(), Node::process(u64::from(pid), *e))),
                )
            }
            Node::Process { pid, entry: Entry::Fd } => self.fd_children(pid)?,
            Node::Process { pid, entry: Entry::Task } => self.task_children(pid)?,
            Node::Process { pid, entry: Entry::Net } => listed(
                Entry::net_files()
                    .iter()
                    .map(|e| (e.name().to_string(), Node::process(u64::from(pid), *e))),
            ),
            Node::Thread { pid, tid, entry: Entry::Dir } => {
                listed(Entry::thread_files().iter().map(|e| {
                    (e.name().to_string(), Node::thread(u64::from(pid), u64::from(tid), *e))
                }))
            }
            Node::Cpu { cpu, entry: CpuEntry::Dir } => listed([(
                CpuEntry::Topology.name().to_string(),
                Node::cpu(u64::from(cpu), CpuEntry::Topology),
            )]),
            Node::Cpu { cpu, entry: CpuEntry::Topology } => listed(
                CpuEntry::topology_files()
                    .iter()
                    .map(|e| (e.name().to_string(), Node::cpu(u64::from(cpu), *e))),
            ),
            Node::Interface { index, entry: InterfaceEntry::Dir } => listed(
                InterfaceEntry::files()
                    .iter()
                    .map(|e| (e.name().to_string(), Node::interface(u64::from(index), *e))),
            ),
            Node::Interface { index, entry: InterfaceEntry::Statistics } => listed(
                InterfaceEntry::statistics_files()
                    .iter()
                    .map(|e| (e.name().to_string(), Node::interface(u64::from(index), *e))),
            ),
            // The rest of the directories are those of nodes that are
            // never listed, such as a socket's.
            _ => return Err(libc::ENOTDIR),
        };
        children.retain(|child| self.shown(child.node));
        children.sort_by_key(|child| child.cookie);
        Ok(children)
    }

    /// The children of a fixed directory, and what the machine adds to
    /// it: the processes, the CPUs, the interfaces and the sockets.
    fn fixed_children(&self, dir: Fixed, asker: u64) -> Result<Vec<Child>, Errno> {
        let mut children = listed(
            dir.children().map(|fixed| (fixed.name().to_string(), Some(Node::Fixed(fixed)))),
        );
        match dir {
            Fixed::Proc => {
                for (pid, _) in self.processes()? {
                    let node = Node::process(pid, Entry::Dir);
                    children.extend(node.map(|node| Child {
                        cookie: place(pid),
                        name: pid.to_string(),
                        node,
                    }));
                }
            }
            Fixed::SysCpu => {
                for cpu in 0..self.cpus()? {
                    let node = Node::cpu(u64::from(cpu), CpuEntry::Dir);
                    children.extend(node.map(|node| Child {
                        cookie: place(u64::from(cpu)),
                        name: format!("cpu{cpu}"),
                        node,
                    }));
                }
            }
            Fixed::SysClassNet => {
                for (index, name) in self.interfaces(asker)? {
                    let node = Node::interface(u64::from(index), InterfaceEntry::Dir);
                    children.extend(node.map(|node| Child {
                        cookie: place(u64::from(index)),
                        name,
                        node,
                    }));
                }
            }
            Fixed::Netlink => {
                let mut ids = self.netlinks.ids();
                ids.sort_unstable();
                for id in ids {
                    children.push(Child {
                        cookie: place(id),
                        name: id.to_string(),
                        node: Node::Socket(id),
                    });
                }
            }
            _ => {}
        }
        Ok(children)
    }

    /// The descriptors of a process, as the links of `fd`.
    fn fd_children(&self, pid: u32) -> Result<Vec<Child>, Errno> {
        let mut children = Vec::new();
        for descriptor in self.descriptors(pid)? {
            let node = Node::descriptor(u64::from(pid), u64::from(descriptor.fd));
            children.extend(node.map(|node| Child {
                cookie: place(u64::from(descriptor.fd)),
                name: descriptor.fd.to_string(),
                node,
            }));
        }
        Ok(children)
    }

    /// The threads of a process, as the directories of `task`.
    fn task_children(&self, pid: u32) -> Result<Vec<Child>, Errno> {
        let mut children = Vec::new();
        for thread in self.threads(pid)? {
            let node = Node::thread(u64::from(pid), thread.number, Entry::Dir);
            children.extend(node.map(|node| Child {
                cookie: place(thread.number),
                name: thread.number.to_string(),
                node,
            }));
        }
        Ok(children)
    }

    /// Whether the process `asker` may open file `node` to read, as far as
    /// its owner and mode, which the kernel checks, do not say: the text is
    /// made when it is read.
    pub fn open(&self, node: Node, asker: u64) -> Result<(), Errno> {
        match node.kind() {
            Kind::Directory => return Err(libc::EISDIR),
            Kind::Link => return Err(libc::ELOOP),
            Kind::File => self.attr(node, asker)?,
        };
        match node {
            Node::Process { pid, entry } | Node::Thread { pid, entry, .. } => match entry {
                Entry::Maps | Entry::Environ => self.check_look(asker, pid),
                // Another person's threads are not linuxd's to see.
                Entry::Comm | Entry::Status | Entry::Stat | Entry::Statm => {
                    self.threads(pid).map(drop)
                }
                _ => Ok(()),
            },
            Node::Descriptor { .. } | Node::Socket(_) => Err(libc::EINVAL),
            Node::Fixed(_) | Node::Cpu { .. } | Node::Interface { .. } => Ok(()),
        }
    }

    /// The bytes of file `node` as they are now, for the process `asker`,
    /// which starts to read it: a machine number, whose network space the
    /// settings of `/proc/sys/net` are, or 0 where it is not known. What
    /// `open` refuses is refused here too, as the kernel shares one open
    /// file among all that open it, and asks no more for the later ones.
    pub fn read_file(&self, node: Node, asker: u64) -> Result<Vec<u8>, Errno> {
        match node.kind() {
            Kind::Directory => return Err(libc::EISDIR),
            Kind::Link => return Err(libc::ELOOP),
            Kind::File => {}
        }
        match node {
            Node::Fixed(fixed) if self.container.is_some() && fixed.cgroup_file().is_some() => {
                let file = fixed.cgroup_file().ok_or(libc::EINVAL)?;
                self.cgroup(file).map(String::into_bytes)
            }
            Node::Fixed(fixed) => match fixed.what() {
                What::Constant(text) => Ok(text.as_bytes().to_vec()),
                What::Copy(path) => self.read(path),
                What::Generated(generated) => {
                    self.generate(generated, asker).map(String::into_bytes)
                }
                What::Directory | What::Link(_) => Err(libc::EINVAL),
            },
            Node::Process { pid, entry } | Node::Thread { pid, entry, .. }
                if matches!(entry, Entry::Maps | Entry::Environ) =>
            {
                self.check_look(asker, pid)?;
                self.process_file(pid, None, entry)
            }
            Node::Process { pid, entry } => self.process_file(pid, None, entry),
            Node::Thread { pid, tid, entry } => self.process_file(pid, Some(tid), entry),
            Node::Cpu { cpu, entry } => self.cpu_file(cpu, entry).map(String::into_bytes),
            Node::Interface { index, entry } => self.interface_file(index, entry, asker),
            Node::Descriptor { .. } | Node::Socket(_) => Err(libc::EINVAL),
        }
    }

    /// A file of process `pid`, or of its thread `tid`.
    fn process_file(&self, pid: u32, tid: Option<u32>, entry: Entry) -> Result<Vec<u8>, Errno> {
        match entry {
            Entry::Cmdline => {
                let machine = self.machine_of(u64::from(pid))?;
                self.read(&format!("/processes/{machine}/cmdline"))
            }
            // The kernel keeps no environment for a program once it has
            // started it, so there is none to show.
            Entry::Environ => Ok(Vec::new()),
            Entry::Maps => {
                let machine = self.machine_of(u64::from(pid))?;
                self.read(&format!("/processes/{machine}/maps"))
            }
            Entry::UidMap => Ok(self.container()?.users().users.text().into_bytes()),
            Entry::GidMap => Ok(self.container()?.users().groups.text().into_bytes()),
            Entry::Setgroups => Ok(self.container()?.users().setgroups().as_bytes().to_vec()),
            Entry::Mounts => self.mounts_text(),
            Entry::Mountinfo => {
                let text = self.mounts_text()?;
                Ok(mounts::mountinfo(&String::from_utf8_lossy(&text)).into_bytes())
            }
            Entry::Cgroup => Ok(b"0::/\n".to_vec()),
            Entry::Limits => Ok(task::limits().into_bytes()),
            Entry::OomScoreAdj => Ok(format!("{}\n", self.oom_score_adj).into_bytes()),
            Entry::Comm | Entry::Status | Entry::Stat | Entry::Statm => {
                self.task_file(pid, tid, entry).map(String::into_bytes)
            }
            // The files of the network the process is in: the space's own
            // for a process in one, else the machine's.
            entry => match entry.net_file() {
                Some(file) => {
                    let machine = self.machine_of(u64::from(pid))?;
                    self.read(&format!("/processes/{machine}/net/{file}"))
                }
                None => Err(libc::EINVAL),
            },
        }
    }

    /// `comm`, `status`, `stat` or `statm` of a process or thread.
    fn task_file(&self, pid: u32, tid: Option<u32>, entry: Entry) -> Result<String, Errno> {
        let process = self.process(pid)?;
        let threads = self.threads(pid)?;
        let task = match tid {
            Some(tid) => {
                let thread = threads.iter().find(|thread| thread.number == u64::from(tid));
                Task::of_thread(&process, thread.ok_or(libc::ENOENT)?)
            }
            None => Task::of_process(&process, &threads),
        };
        match entry {
            Entry::Comm => Ok(task::comm(&task)),
            Entry::Status => Ok(task::status(&task, self.cpus()?)),
            Entry::Stat => Ok(task::stat(&task)),
            _ => Ok(task::statm(&task)),
        }
    }

    /// A file of a CPU's topology.
    fn cpu_file(&self, cpu: u32, entry: CpuEntry) -> Result<String, Errno> {
        let cpus = self.cpus()?;
        let topology = self.processor().topology_of(cpu, cpus);
        match entry {
            CpuEntry::CoreId => Ok(topology.core_id),
            CpuEntry::PhysicalPackageId => Ok(topology.physical_package_id),
            CpuEntry::ThreadSiblingsList => Ok(topology.thread_siblings_list),
            CpuEntry::CoreSiblingsList => Ok(topology.core_siblings_list),
            CpuEntry::Dir | CpuEntry::Topology => Err(libc::EISDIR),
        }
    }

    /// The text of a fixed file that is made when it is opened, for the
    /// process `asker` (a machine number, or 0).
    fn generate(&self, generated: Generated, asker: u64) -> Result<String, Errno> {
        Ok(match generated {
            Generated::Cpuinfo => self.processor().cpuinfo(self.cpus()?),
            Generated::Meminfo => system::meminfo(&self.read("/processes/meminfo")?),
            Generated::Stat => {
                let listed = self.processes()?.len();
                system::stat(&self.read("/processes/stat")?, listed, self.boottime_offset_ns())
            }
            Generated::Loadavg => system::loadavg(
                &self.read("/processes/loadavg")?,
                &self.read("/processes/stat")?,
                self.population()?,
            ),
            Generated::Uptime => system::uptime(
                &self.read("/processes/uptime")?,
                &self.read("/processes/stat")?,
                self.boottime_offset_ns(),
            ),
            Generated::Version => system::version(),
            Generated::Ostype => format!("{}\n", system::OSTYPE),
            Generated::Osrelease => format!("{}\n", system::RELEASE),
            Generated::KernelVersion => format!("{}\n", system::VERSION),
            Generated::Filesystems => system::filesystems(),
            Generated::Hostname => match &self.container {
                Some(container) => {
                    let name = container.host_name().map_err(|error| errno_of(&error))?.name;
                    system::hostname(Some(name.as_bytes()))
                }
                None => system::hostname(self.kernel.read(HOSTNAME_FILE).ok().as_deref()),
            },
            Generated::Domainname => match &self.container {
                Some(container) => {
                    let domain = container.host_name().map_err(|error| errno_of(&error))?.domain;
                    format!("{domain}\n")
                }
                None => system::DEFAULT_DOMAINNAME.to_string(),
            },
            Generated::ThreadsMax => system::threads_max(&self.read("/processes/meminfo")?),
            Generated::BootId => system::boot_id(&self.read("/processes/stat")?),
            Generated::Uuid => {
                let mut bytes = [0u8; 16];
                self.kernel.random(&mut bytes).map_err(|error| errno_of(&error))?;
                system::uuid(bytes)
            }
            Generated::NgroupsMax => format!("{}\n", names::GROUPS_MAX),
            Generated::Somaxconn => format!("{}\n", file::BACKLOG_MAX),
            Generated::PortRange => self.setting("ip_local_port_range", asker)?,
            Generated::IpForward => self.setting("ip_forward", asker)?,
            Generated::PingGroupRange => self.setting("ping_group_range", asker)?,
            Generated::UnprivilegedPortStart => {
                self.setting("ip_unprivileged_port_start", asker)?
            }
            Generated::MemoryCurrent => system::memory_current(&self.read("/processes/meminfo")?),
            Generated::Cgroup(file) => self.cgroup(file)?,
        })
    }

    /// The network space of the process `asker`, by its machine number;
    /// none for one in the machine's network, and for 0, where the reader
    /// is not known.
    fn space_of(&self, asker: u64) -> Result<Option<Arc<dyn Space>>, Errno> {
        if asker == 0 {
            return Ok(None);
        }
        self.kernel.network_space(asker).map_err(|error| errno_of(&error))
    }

    /// The text of the setting `name` (`ip_forward` and the others of
    /// `/proc/sys/net/ipv4`) for the process `asker`: its network space's,
    /// or for a process in the machine's network what Linux shows a
    /// machine that does not forward and puts no limit on its callers.
    fn setting(&self, name: &str, asker: u64) -> Result<String, Errno> {
        match self.space_of(asker)? {
            Some(space) => space.setting(name, None),
            None => Ok(match name {
                "ip_forward" => "0\n".to_string(),
                "ping_group_range" => "0\t2147483647\n".to_string(),
                "ip_unprivileged_port_start" => "1024\n".to_string(),
                _ => format!("{}\t65535\n", network::EPHEMERAL_FIRST),
            }),
        }
    }

    /// Writes `data`, a line of text, to the setting file `node`: the
    /// setting of the network space of the process `asker`. EACCES for a
    /// file that is no setting, and for a process in the machine's
    /// network, whose settings are the kernel's; EINVAL for a value the
    /// setting does not take.
    pub fn write(&self, node: Node, asker: u64, data: &[u8]) -> Result<(), Errno> {
        let name = node.setting().ok_or(libc::EACCES)?;
        let space = self.space_of(asker)?.ok_or(libc::EACCES)?;
        let text = std::str::from_utf8(data).map_err(|_| libc::EINVAL)?.trim();
        if text.is_empty() {
            return Err(libc::EINVAL);
        }
        space.setting(name, Some(text)).map(drop)
    }

    /// How far the container's CLOCK_BOOTTIME is from the machine's: 0
    /// outside a container.
    fn boottime_offset_ns(&self) -> i64 {
        self.container.as_ref().map_or(0, |container| container.boottime_offset_ns())
    }

    /// The container linuxd serves: EINVAL for a file that only a
    /// container has, which `shown` keeps from being asked for outside one.
    fn container(&self) -> Result<&dyn Container, Errno> {
        self.container.as_deref().ok_or(libc::EINVAL)
    }

    /// A file of the container's cgroup, made from its domain's figures
    /// and the processes the reader sees.
    fn cgroup(&self, file: CgroupFile) -> Result<String, Errno> {
        let figures = self.container()?.figures().map_err(|error| errno_of(&error))?;
        let members = if file.needs_members() { self.members()? } else { Members::default() };
        Ok(cgroup::text(file, &figures, &members))
    }

    /// The container's processes and their threads, by their numbers in
    /// its space. A process that ends meanwhile is left out.
    fn members(&self) -> Result<Members, Errno> {
        let mut members = Members::default();
        for (pid, machine) in self.processes()? {
            let Ok(pid32) = u32::try_from(pid) else { continue };
            let gone = self.read(&format!("/processes/{machine}/status")).is_err();
            let Ok(threads) = self.threads(pid32) else { continue };
            if gone {
                continue;
            }
            members.processes.push(pid);
            members.threads.extend(threads.iter().map(|thread| thread.number));
        }
        members.threads.sort_unstable();
        Ok(members)
    }

    /// The threads of every process, and the newest process, for
    /// `loadavg`. A process that ends meanwhile is left out.
    fn population(&self) -> Result<Population, Errno> {
        let mut population = Population::default();
        for (pid, machine) in self.processes()? {
            let Ok(status) = self.read(&format!("/processes/{machine}/status")) else { continue };
            population.threads += number(&status, "threads").unwrap_or(0);
            population.newest = population.newest.max(pid);
        }
        Ok(population)
    }
}

/// Names with their nodes as a listing, the places counted from 3: `.`
/// and `..` have 1 and 2. A name with no node is left out.
fn listed(names: impl IntoIterator<Item = (String, Option<Node>)>) -> Vec<Child> {
    let mut children = Vec::new();
    for (name, node) in names {
        let Some(node) = node else { continue };
        children.push(Child { cookie: 3 + children.len() as i64, name, node });
    }
    children
}

/// The place in a listing of the name of a process, thread, descriptor,
/// CPU, interface or socket: by its number, so that a listing that goes
/// on after a call finds the same place whatever has come and gone.
fn place(number: u64) -> i64 {
    DYNAMIC_COOKIE.saturating_add(i64::try_from(number).unwrap_or(i64::MAX))
}

/// The size of a fixed node: a link's target, which `self` makes of the
/// asker's number. That of `thread-self` is the most a thread's number
/// makes it, as the kernel follows no link longer than its size.
fn fixed_size(fixed: Fixed, asker: u64) -> u64 {
    match fixed.what() {
        What::Link(target) => {
            let longest = u64::from(u32::MAX);
            target_of(target, asker, longest).map_or(0, |target| target.len() as u64)
        }
        _ => 0,
    }
}

/// The size of a link of a process's, `exe`, `cwd` or `root`: the target's
/// length where it has one that the asker may read, else 0.
fn process_link_size(process: &Process, entry: Entry, kind: Kind, look: Look) -> u64 {
    if kind != Kind::Link || !look.may_look {
        return 0;
    }
    process_link(process, entry).map_or(0, |target| target.len() as u64)
}

/// The text of the link `target` for the thread `thread` of the process
/// `asker`, by their numbers in the reader's space; none for an asker that
/// has no number there, as Linux's `/proc/self` has none for a process
/// outside the reader's PID namespace.
fn target_of(target: Target, asker: u64, thread: u64) -> Option<Vec<u8>> {
    match target {
        Target::Path(path) => Some(path.as_bytes().to_vec()),
        Target::Requester if asker != 0 => Some(asker.to_string().into_bytes()),
        Target::RequesterThread if asker != 0 && thread != 0 => {
            Some(format!("{asker}/task/{thread}").into_bytes())
        }
        Target::Requester | Target::RequesterThread => None,
    }
}

/// Where `exe`, `cwd` or `root` of `process` lead: ENOENT for a program
/// or directory the kernel does not know, as Linux's do for a process
/// with none.
fn process_link(process: &Process, entry: Entry) -> Result<Vec<u8>, Errno> {
    match entry {
        Entry::Exe => process.program.clone().ok_or(libc::ENOENT),
        Entry::Cwd => process.directory.clone().ok_or(libc::ENOENT),
        Entry::Root => Ok(b"/".to_vec()),
        _ => Err(libc::EINVAL),
    }
}

/// The permission bits of the link of `descriptor`: what it is open for, to
/// its owner alone, as Linux shows them. Nothing checks them.
fn descriptor_mode(descriptor: &Descriptor) -> u16 {
    let (read, write) = descriptor.access;
    let any = if read || write { 0o100 } else { 0 };
    any | if read { 0o400 } else { 0 } | if write { 0o200 } else { 0 }
}

/// The permission bits of `node`: as Linux's: 0555 for directories, 0444
/// for files and 0777 for links, and 0600 for a socket's file, which only
/// linuxd uses. A process's environment is 0400 and its folder of
/// descriptors 0500, and the settings of a network space are 0644, as
/// Linux's sysctls.
fn mode_of(node: Node, kind: Kind) -> u16 {
    match (node, kind) {
        (Node::Socket(_), _) => 0o600,
        (Node::Fixed(Fixed::Netlink), _) => 0o500,
        // The settings of a network space, which its root may change.
        (node, Kind::File) if node.setting().is_some() => 0o644,
        (
            Node::Process { entry: Entry::Environ, .. }
            | Node::Thread { entry: Entry::Environ, .. },
            _,
        ) => 0o400,
        (Node::Process { entry: Entry::Fd, .. }, _) => 0o500,
        (_, Kind::Directory) => 0o555,
        (_, Kind::File) => 0o444,
        (_, Kind::Link) => 0o777,
    }
}

#[cfg(test)]
mod container_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::kernel::Fake;
    use super::super::node::{Entry, Fixed};
    use super::*;
    use crate::netlink::NoFiles;
    use crate::netlink::machine::Stats;
    use crate::netlink::space::FakeSpace;

    const STAT: &str = "cpu0: user_ns=1000000000 system_ns=500000000 idle_ns=9000000000 \
        switches=7\ncpus: 1\nuser_ns: 1000000000\nsystem_ns: 500000000\n\
        idle_ns: 9000000000\nswitches: 7\nrunning: 1\ndisk_waiting: 0\n\
        boot_time_ns: 1700000000123456789\n";

    const STATUS: &str = "number: 4242\nname: shell\nstate: running\nthreads: 2\nuser: 1000\n\
        user_group: 100\nparent: 1\ngroup: 4242\nsession: 4242\nrun: sleeping\n\
        directory: /home/me\n";

    const FILES: &str = "fd=0 kind=char id=3 path=/dev/null\nfd=3 kind=pipe id=9\n\
        fd=4 kind=file id=11 path=/tmp/a\\040b\nfd=7 kind=timer id=12\n";

    const THREADS: &str = "number=4242 run=sleeping cpu=0 name=shell\n\
        number=4250 run=running cpu=1 name=worker\n";

    fn machine() -> Fake {
        Fake::new()
            .with("/kernel/cpus", "4\n")
            .with("/kernel/devices/system/cpu/online", "0-3\n")
            .with("/processes/stat", STAT)
            .with("/processes/meminfo", "total: 4194304 KiB\nfree: 2097152 KiB\n")
            .with("/processes/loadavg", "load_1: 0.05\nload_5: 0.10\nload_15: 1.25\n")
            .with("/processes/uptime", "uptime_ns: 123456789012\n")
            .with("/processes/4242/net/dev", "Inter-|   Receive\n")
            .with("/processes/4242/net/route", "Iface\tDestination\n")
            .with("/processes/4300/net/route", "Iface\tDestination\teth0\n")
            .with("/processes/4242/status", STATUS)
            .with("/processes/4242/cmdline", "shell\0-l\0")
            .with("/processes/4242/maps", "00400000-00401000 r-xp 00000000 00:00 0 /bin/sh\n")
            .with("/processes/4242/files", FILES)
            .with("/processes/4242/threads", THREADS)
            .with("/processes/4300/status", "number: 4300\nname: other\nthreads: 1\nuser: 0\n")
            .with("/processes/4300/threads", "number=4300 run=sleeping cpu=0 name=other\n")
            .with("/kernel/class/net/net0/ifindex", "2\n")
            .with("/kernel/class/net/net0/address", "52:54:00:12:34:56\n")
            .with("/kernel/class/net/net0/mtu", "1500\n")
            .with("/kernel/class/net/lo/ifindex", "1\n")
            .with("/kernel/class/net/lo/mtu", "65536\n")
            .with("/system/settings/hostname", "workstation\n")
    }

    fn tree() -> Tree<Fake> {
        Tree::new(machine(), Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100))
    }

    /// An Intel processor of 4 logical CPUs: 2 cores of 2 threads.
    fn cpuid(leaf: u32, sub: u32) -> [u32; 4] {
        match (leaf, sub) {
            (0, _) => [0xb, 0x756e_6547, 0x6c65_746e, 0x4965_6e69],
            (0xb, 0) => [1, 2, 0x100, 0],
            (0xb, 1) => [4, 4, 0x201, 0],
            _ => [0; 4],
        }
    }

    fn names(children: &[Child]) -> Vec<&str> {
        children.iter().map(|child| child.name.as_str()).collect()
    }

    fn text(tree: &Tree<Fake>, node: Node) -> String {
        String::from_utf8(tree.read_file(node, 0).unwrap()).unwrap()
    }

    fn process(entry: Entry) -> Node {
        Node::process(4242, entry).unwrap()
    }

    #[test]
    fn the_root_holds_proc_sys_and_the_sockets() {
        let children = tree().children(Node::Fixed(Fixed::Root), 0).unwrap();
        assert_eq!(names(&children), ["proc", "sys", ".netlink"]);
        assert_eq!(children[2].node.number(), Node::Fixed(Fixed::Netlink).number());
    }

    #[test]
    fn proc_lists_its_files_then_the_processes_by_number() {
        let children = tree().children(Node::Fixed(Fixed::Proc), 0).unwrap();
        let names = names(&children);
        assert_eq!(
            &names[..13],
            [
                "self",
                "thread-self",
                "cpuinfo",
                "meminfo",
                "stat",
                "loadavg",
                "uptime",
                "version",
                "filesystems",
                "mounts",
                "swaps",
                "net",
                "sys"
            ]
        );
        assert_eq!(&names[13..], ["4242", "4300"]);
        let cookies: Vec<i64> = children.iter().map(|child| child.cookie).collect();
        assert!(cookies.windows(2).all(|pair| pair[0] < pair[1]), "{cookies:?}");
        assert!(cookies.iter().all(|&cookie| cookie > 2));
    }

    #[test]
    fn self_is_the_number_of_who_asks() {
        let tree = tree();
        let link = Node::Fixed(Fixed::ProcSelf);
        assert_eq!(tree.readlink(link, 77, 77).unwrap(), b"77");
        assert_eq!(tree.attr(link, 1234).unwrap().size, 4);
        let thread_self = Node::Fixed(Fixed::ProcThreadSelf);
        assert_eq!(tree.readlink(thread_self, 77, 77).unwrap(), b"77/task/77");
        // Another thread of the process, whose link is no longer than its
        // size, past which the kernel follows none.
        assert_eq!(tree.readlink(thread_self, 77, 123_456_789).unwrap(), b"77/task/123456789");
        assert!(tree.attr(thread_self, 77).unwrap().size >= 17);
        assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcNet), 77, 77).unwrap(), b"self/net");
        assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcMounts), 77, 77).unwrap(), b"self/mounts");
        assert_eq!(tree.readlink(Node::Fixed(Fixed::ProcMeminfo), 1, 1), Err(libc::EINVAL));
    }

    #[test]
    fn a_process_directory_is_its_users() {
        let tree = tree();
        let found = tree.lookup(Node::Fixed(Fixed::Proc), "4242", 1).unwrap();
        assert_eq!(found.node, process(Entry::Dir));
        assert_eq!(
            (found.kind, found.user, found.group, found.mode),
            (Kind::Directory, 1000, 100, 0o555)
        );
        let status = tree.lookup(found.node, "status", 1).unwrap();
        assert_eq!((status.kind, status.user, status.mode), (Kind::File, 1000, 0o444));
        assert_eq!(tree.lookup(found.node, "environ", 1).unwrap().mode, 0o400);
        assert_eq!(tree.lookup(found.node, "exe", 1).unwrap().mode, 0o777);
        assert_eq!(tree.lookup(found.node, "fd", 1).unwrap().mode, 0o500);
    }

    #[test]
    fn a_person_looks_into_their_own_processes_and_root_into_any() {
        let of = |user| {
            let machine = machine().with("/processes/4242/maps", "");
            Tree::new(machine, Arc::new(Netlinks::new(Box::new(NoFiles))), None, (user, 100))
        };
        for tree in [of(1000), of(0)] {
            assert_eq!(tree.open(process(Entry::Maps), 4300), Ok(()));
            assert_eq!(tree.read_file(process(Entry::Maps), 4300), Ok(Vec::new()));
            assert_eq!(tree.readlink(process(Entry::Cwd), 4300, 4300).unwrap(), b"/home/me");
        }
        let other = of(1001);
        assert_eq!(other.open(process(Entry::Maps), 4300), Err(libc::EACCES));
        assert_eq!(other.read_file(process(Entry::Maps), 4300), Err(libc::EACCES));
        assert_eq!(other.readlink(process(Entry::Cwd), 4300, 4300), Err(libc::EACCES));
        assert_eq!(other.attr(process(Entry::Cwd), 4300).unwrap().size, 0);
        assert_eq!(other.open(process(Entry::Status), 4300), Ok(()));
    }

    #[test]
    fn dot_and_dot_dot_are_the_directory_and_the_one_above() {
        let tree = tree();
        let found = tree.lookup(process(Entry::Dir), ".", 1).unwrap();
        assert_eq!(found.node, process(Entry::Dir));
        let up = tree.lookup(process(Entry::Dir), "..", 1).unwrap();
        assert_eq!(up.node, Node::Fixed(Fixed::Proc));
        let root = tree.lookup(Node::Fixed(Fixed::Root), "..", 1).unwrap();
        assert_eq!(root.node, Node::Fixed(Fixed::Root));
    }

    #[test]
    fn what_is_not_there_is_not_found() {
        let tree = tree();
        let proc = Node::Fixed(Fixed::Proc);
        assert_eq!(tree.lookup(proc, "9999", 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(proc, "nothing", 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(proc, "0042", 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(Node::Fixed(Fixed::ProcMeminfo), "x", 1), Err(libc::ENOTDIR));
        assert_eq!(tree.attr(Node::process(9999, Entry::Dir).unwrap(), 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(Node::Fixed(Fixed::Netlink), "5", 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(Node::Fixed(Fixed::SysCpu), "cpu9", 1), Err(libc::ENOENT));
    }

    #[test]
    fn a_process_that_has_ended_is_gone_from_every_file() {
        let mut tree = tree();
        tree.kernel.remove("/processes/4242/status");
        assert_eq!(tree.attr(process(Entry::Dir), 1), Err(libc::ENOENT));
        assert_eq!(tree.read_file(process(Entry::Status), 0), Err(libc::ENOENT));
        assert_eq!(tree.readlink(process(Entry::Exe), 1, 1), Err(libc::ENOENT));
    }

    #[test]
    fn a_process_directory_holds_the_files_of_proc_5() {
        let children = tree().children(process(Entry::Dir), 0).unwrap();
        assert_eq!(
            names(&children),
            [
                "cmdline",
                "comm",
                "environ",
                "status",
                "stat",
                "statm",
                "maps",
                "mounts",
                "mountinfo",
                "cgroup",
                "limits",
                "oom_score_adj",
                "exe",
                "cwd",
                "root",
                "fd",
                "task",
                "net"
            ]
        );
    }

    #[test]
    fn the_net_directory_copies_the_kernels() {
        let tree = tree();
        let children = tree.children(process(Entry::Net), 0).unwrap();
        assert_eq!(
            names(&children),
            ["dev", "route", "tcp", "udp", "tcp6", "udp6", "if_inet6", "ipv6_route"]
        );
        assert_eq!(text(&tree, process(Entry::NetDev)), "Inter-|   Receive\n");
        assert_eq!(text(&tree, process(Entry::NetRoute)), "Iface\tDestination\n");
        // A file the kernel has not is that error.
        assert_eq!(tree.read_file(process(Entry::NetTcp), 0), Err(libc::ENOENT));
    }

    #[test]
    fn the_net_files_of_a_process_are_those_of_the_network_it_is_in() {
        let tree = tree();
        // Each process's own folder, not the machine's: the one the
        // kernel keeps for the space the process is in.
        let other = Node::process(4300, Entry::NetRoute).unwrap();
        assert_eq!(text(&tree, other), "Iface\tDestination\teth0\n");
        assert_eq!(text(&tree, process(Entry::NetRoute)), "Iface\tDestination\n");
        // A process that has gone has no files.
        let gone = Node::process(4400, Entry::NetRoute).unwrap();
        assert_eq!(tree.read_file(gone, 0), Err(libc::ENOENT));
    }

    /// A network space that may be changed, for the process `pid` of the
    /// machine, on a tree that has no other.
    fn tree_in_space(pid: u64, control: bool) -> (Tree<Fake>, Arc<FakeSpace>) {
        let space = Arc::new(FakeSpace::new(control));
        let shared: Arc<dyn Space> = space.clone();
        let tree = Tree::new(
            machine().with_space(pid, shared),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (1000, 100),
        );
        (tree, space)
    }

    /// The text of the setting file `fixed` as process `asker` reads it.
    fn setting_of(tree: &Tree<Fake>, fixed: Fixed, asker: u64) -> String {
        String::from_utf8(tree.read_file(Node::Fixed(fixed), asker).unwrap()).unwrap()
    }

    #[test]
    fn the_settings_of_a_reader_in_a_space_are_the_spaces() {
        let (tree, space) = tree_in_space(4242, true);
        assert_eq!(setting_of(&tree, Fixed::Ipv4Forward, 4242), "0\n");
        assert_eq!(setting_of(&tree, Fixed::Ipv4PingGroupRange, 4242), "0\t2147483647\n");
        assert_eq!(setting_of(&tree, Fixed::Ipv4UnprivilegedPortStart, 4242), "0\n");
        assert_eq!(setting_of(&tree, Fixed::Ipv4PortRange, 4242), "49152\t65535\n");
        // A write by that reader is what the next read shows.
        tree.write(Node::Fixed(Fixed::Ipv4Forward), 4242, b"1\n").unwrap();
        tree.write(Node::Fixed(Fixed::Ipv4PortRange), 4242, b"32768 60999").unwrap();
        tree.write(Node::Fixed(Fixed::Ipv4UnprivilegedPortStart), 4242, b" 1024 ").unwrap();
        assert_eq!(setting_of(&tree, Fixed::Ipv4Forward, 4242), "1\n");
        assert_eq!(setting_of(&tree, Fixed::Ipv4PortRange, 4242), "32768\t60999\n");
        assert_eq!(setting_of(&tree, Fixed::Ipv4UnprivilegedPortStart, 4242), "1024\n");
        assert_eq!(
            space.calls(),
            [
                "setting ip_forward 1",
                "setting ip_local_port_range 32768 60999",
                "setting ip_unprivileged_port_start 1024"
            ]
        );
    }

    #[test]
    fn a_reader_in_another_space_or_none_does_not_see_the_spaces() {
        let (tree, space) = tree_in_space(4242, true);
        tree.write(Node::Fixed(Fixed::Ipv4Forward), 4242, b"1").unwrap();
        // Another process of the machine's network, and a reader that is
        // not known, have the machine's own.
        for asker in [4300, 0] {
            assert_eq!(setting_of(&tree, Fixed::Ipv4Forward, asker), "0\n");
            assert_eq!(setting_of(&tree, Fixed::Ipv4PingGroupRange, asker), "0\t2147483647\n");
            assert_eq!(setting_of(&tree, Fixed::Ipv4UnprivilegedPortStart, asker), "1024\n");
            assert_eq!(setting_of(&tree, Fixed::Ipv4PortRange, asker), "49152\t65535\n");
        }
        assert_eq!(space.calls().len(), 1);
    }

    #[test]
    fn a_reader_in_the_machines_network_cannot_write_a_setting() {
        let (tree, space) = tree_in_space(4242, true);
        for asker in [4300, 0] {
            let node = Node::Fixed(Fixed::Ipv4Forward);
            assert_eq!(tree.write(node, asker, b"1"), Err(libc::EACCES));
        }
        assert!(space.calls().is_empty());
    }

    #[test]
    fn a_value_the_space_does_not_take_is_invalid_and_is_not_kept() {
        let (tree, space) = tree_in_space(4242, true);
        let forward = Node::Fixed(Fixed::Ipv4Forward);
        assert_eq!(tree.write(forward, 4242, b"2"), Err(libc::EINVAL));
        assert_eq!(tree.write(forward, 4242, b"yes"), Err(libc::EINVAL));
        assert_eq!(tree.write(forward, 4242, b"\n"), Err(libc::EINVAL));
        assert_eq!(tree.write(forward, 4242, &[0xff, 0xfe]), Err(libc::EINVAL));
        // Nothing the space refused was kept.
        assert_eq!(setting_of(&tree, Fixed::Ipv4Forward, 4242), "0\n");
        assert!(space.calls().is_empty());
    }

    #[test]
    fn the_settings_are_files_a_root_may_write() {
        let tree = tree();
        for fixed in [
            Fixed::Ipv4Forward,
            Fixed::Ipv4PingGroupRange,
            Fixed::Ipv4UnprivilegedPortStart,
            Fixed::Ipv4PortRange,
        ] {
            let attr = tree.attr(Node::Fixed(fixed), 1).unwrap();
            assert_eq!((attr.kind, attr.user, attr.mode), (Kind::File, 0, 0o644), "{fixed:?}");
            assert!(Node::Fixed(fixed).setting().is_some());
        }
        // Another file of the folder keeps its mode, and is no setting.
        let attr = tree.attr(Node::Fixed(Fixed::CoreSomaxconn), 1).unwrap();
        assert_eq!(attr.mode, 0o444);
        assert_eq!(tree.write(Node::Fixed(Fixed::CoreSomaxconn), 4242, b"1"), Err(libc::EACCES));
        let names = names(&tree.children(Node::Fixed(Fixed::NetIpv4), 0).unwrap())
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            ["ip_local_port_range", "ip_forward", "ping_group_range", "ip_unprivileged_port_start"]
        );
    }

    #[test]
    fn files_of_a_process_are_the_kernels_or_fixed() {
        let tree = tree();
        assert_eq!(tree.read_file(process(Entry::Cmdline), 0).unwrap(), b"shell\0-l\0");
        assert_eq!(tree.read_file(process(Entry::Environ), 0).unwrap(), b"");
        assert_eq!(text(&tree, process(Entry::Cgroup)), "0::/\n");
        assert_eq!(text(&tree, process(Entry::OomScoreAdj)), "0\n");
        // A container's is the one Hull gives.
        let tree = tree.with_oom_score_adj(500);
        assert_eq!(text(&tree, process(Entry::OomScoreAdj)), "500\n");
        assert_eq!(
            text(&tree, process(Entry::Maps)),
            "00400000-00401000 r-xp 00000000 00:00 0 /bin/sh\n"
        );
        assert_eq!(text(&tree, process(Entry::Comm)), "shell\n");
        assert!(text(&tree, process(Entry::Limits)).starts_with("Limit "));
        assert!(text(&tree, process(Entry::Status)).starts_with("Name:\tshell\n"));
        assert!(text(&tree, process(Entry::Stat)).starts_with("4242 (shell) S 1 4242 4242 0 "));
        assert!(text(&tree, process(Entry::Statm)).ends_with(" 0\n"));
    }

    #[test]
    fn the_maps_of_a_process_the_kernel_will_not_show_are_that_error() {
        let tree = Tree::new(
            machine().with("/processes/4300/threads", ""),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (0, 0),
        );
        let maps = Node::process(4300, Entry::Maps).unwrap();
        assert_eq!(tree.read_file(maps, 0), Err(libc::ENOENT));
    }

    #[test]
    fn the_mounts_are_the_launchers_or_the_root_alone() {
        let alone = tree();
        assert_eq!(text(&alone, process(Entry::Mounts)), "rootfs / rootfs rw 0 0\n");
        assert_eq!(text(&alone, process(Entry::Mountinfo)), "1 0 0:1 / / rw - rootfs rootfs rw\n");
        let mounts = "rootfs / rootfs rw 0 0\nproc /proc proc ro,nosuid 0 0\n";
        let launched = Tree::new(
            machine().with("/run/mounts", mounts),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            Some("/run/mounts".into()),
            (0, 0),
        );
        assert_eq!(text(&launched, process(Entry::Mounts)), mounts);
        let info = text(&launched, process(Entry::Mountinfo));
        assert_eq!(info.lines().count(), 2);
        assert!(info.lines().nth(1).unwrap().starts_with("2 1 0:2 / /proc ro,nosuid"));
    }

    #[test]
    fn the_links_of_a_process_lead_where_it_works() {
        let tree = tree();
        assert_eq!(tree.readlink(process(Entry::Cwd), 1, 1).unwrap(), b"/home/me");
        assert_eq!(tree.readlink(process(Entry::Root), 1, 1).unwrap(), b"/");
        // Without a program path in its status, a process has no exe.
        assert_eq!(tree.readlink(process(Entry::Exe), 1, 1), Err(libc::ENOENT));
        assert_eq!(tree.attr(process(Entry::Cwd), 1).unwrap().size, 8);
        let with_program = Tree::new(
            machine().with("/processes/4242/status", &format!("{STATUS}program: /bin/sh\n")),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (0, 0),
        );
        assert_eq!(with_program.readlink(process(Entry::Exe), 1, 1).unwrap(), b"/bin/sh");
    }

    #[test]
    fn the_descriptors_are_links_named_by_number() {
        let tree = tree();
        let children = tree.children(process(Entry::Fd), 0).unwrap();
        assert_eq!(names(&children), ["0", "3", "4", "7"]);
        let target = |fd: &str| {
            let found = tree.lookup(process(Entry::Fd), fd, 1).unwrap();
            (found.size, tree.readlink(found.node, 1, 1).unwrap())
        };
        assert_eq!(target("0"), (9, b"/dev/null".to_vec()));
        assert_eq!(target("3"), (8, b"pipe:[9]".to_vec()));
        assert_eq!(target("4"), (8, b"/tmp/a b".to_vec()));
        assert_eq!(target("7"), (18, b"anon_inode:[timer]".to_vec()));
        assert_eq!(tree.lookup(process(Entry::Fd), "5", 1), Err(libc::ENOENT));
    }

    #[test]
    fn a_walk_through_the_link_of_a_descriptor_with_no_path_ends_in_enxio() {
        let tree = tree();
        // What a walk that follows the links of 3 and 7 looks up next.
        for name in ["pipe:[9]", "socket:[12]", "anon_inode:[timer]"] {
            assert_eq!(tree.lookup(process(Entry::Fd), name, 1), Err(libc::ENXIO), "{name}");
        }
        // Elsewhere such a name is only a name.
        assert_eq!(tree.lookup(process(Entry::Dir), "pipe:[9]", 1), Err(libc::ENOENT));
        assert_eq!(tree.lookup(process(Entry::Fd), "pipe", 1), Err(libc::ENOENT));
    }

    #[test]
    fn the_threads_are_directories_of_task() {
        let tree = tree();
        let children = tree.children(process(Entry::Task), 0).unwrap();
        assert_eq!(names(&children), ["4242", "4250"]);
        let worker = tree.lookup(process(Entry::Task), "4250", 1).unwrap();
        assert_eq!((worker.kind, worker.user, worker.mode), (Kind::Directory, 1000, 0o555));
        let files = tree.children(worker.node, 0).unwrap();
        assert_eq!(files.len(), 15);
        assert_eq!(names(&files)[..3], ["cmdline", "comm", "environ"]);
        let comm = tree.lookup(worker.node, "comm", 1).unwrap();
        assert_eq!(text(&tree, comm.node), "worker\n");
        assert_eq!(tree.lookup(process(Entry::Task), "4299", 1), Err(libc::ENOENT));
        // A thread's directory has none of the process's directories.
        assert_eq!(tree.lookup(worker.node, "task", 1), Err(libc::ENOENT));
    }

    #[test]
    fn what_a_process_shows_is_never_kept_by_the_kernel() {
        let tree = tree();
        let status = tree.attr(process(Entry::Status), 1).unwrap();
        assert_eq!(status.node.timeout(), Duration::ZERO);
        let meminfo = tree.attr(Node::Fixed(Fixed::ProcMeminfo), 1).unwrap();
        assert_eq!(meminfo.node.timeout(), Duration::from_secs(1));
        assert_eq!((meminfo.user, meminfo.group, meminfo.mode), (0, 0, 0o444));
    }

    #[test]
    fn the_files_of_the_machine_are_made_from_the_kernels() {
        let tree = tree();
        assert!(
            text(&tree, Node::Fixed(Fixed::ProcMeminfo))
                .starts_with("MemTotal:        4194304 kB\n")
        );
        assert!(
            text(&tree, Node::Fixed(Fixed::ProcStat)).contains("\nbtime 1700000000\nprocesses 2\n")
        );
        assert_eq!(text(&tree, Node::Fixed(Fixed::ProcUptime)), "123.45 9.00\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::ProcLoadavg)), "0.05 0.10 1.25 1/3 4300\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::ProcSwaps)), system::SWAPS);
        assert_eq!(text(&tree, Node::Fixed(Fixed::KernelOstype)), "Linux\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::KernelHostname)), "workstation\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::KernelDomainname)), "(none)\n");
        assert_eq!(
            text(&tree, Node::Fixed(Fixed::RandomUuid)),
            "5a5a5a5a-5a5a-4a5a-9a5a-5a5a5a5a5a5a\n"
        );
        assert_eq!(text(&tree, Node::Fixed(Fixed::KernelNgroupsMax)), "32\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::CoreSomaxconn)), "4096\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::Ipv4PortRange)), "49152\t65535\n");
        assert_eq!(text(&tree, Node::Fixed(Fixed::CpuOnline)), "0-3\n");
        assert_eq!(
            text(&tree, Node::Fixed(Fixed::CgroupMemoryCurrent)),
            format!("{}\n", 2_097_152u64 * 1024)
        );
        assert_eq!(text(&tree, Node::Fixed(Fixed::ThpEnabled)), "always [madvise] never\n");
        for (fixed, error) in [(Fixed::Proc, libc::EISDIR), (Fixed::ProcSelf, libc::ELOOP)] {
            assert_eq!(tree.open(Node::Fixed(fixed), 0), Err(error));
            assert_eq!(tree.read_file(Node::Fixed(fixed), 0), Err(error));
        }
    }

    #[test]
    fn the_cpus_are_directories_of_sys() {
        let tree = Tree::new(
            machine().with_cpuid(cpuid),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (1000, 100),
        );
        let children = tree.children(Node::Fixed(Fixed::SysCpu), 0).unwrap();
        assert_eq!(
            names(&children),
            ["online", "possible", "present", "kernel_max", "cpu0", "cpu1", "cpu2", "cpu3"]
        );
        let cpu = tree.lookup(Node::Fixed(Fixed::SysCpu), "cpu3", 1).unwrap();
        let topology = tree.lookup(cpu.node, "topology", 1).unwrap();
        let files = tree.children(topology.node, 0).unwrap();
        assert_eq!(
            names(&files),
            ["core_id", "physical_package_id", "thread_siblings_list", "core_siblings_list"]
        );
        let core = tree.lookup(topology.node, "core_id", 1).unwrap();
        assert_eq!(text(&tree, core.node), "1\n");
        let siblings = tree.lookup(topology.node, "thread_siblings_list", 1).unwrap();
        assert_eq!(text(&tree, siblings.node), "2-3\n");
        let package = tree.lookup(topology.node, "core_siblings_list", 1).unwrap();
        assert_eq!(text(&tree, package.node), "0-3\n");
        assert_eq!(tree.lookup(Node::Fixed(Fixed::SysCpu), "cpu4", 1), Err(libc::ENOENT));
    }

    #[test]
    fn the_interfaces_are_numbered_as_the_kernel_numbers_them() {
        let tree = tree();
        let class = Node::Fixed(Fixed::SysClassNet);
        let children = tree.children(class, 0).unwrap();
        assert_eq!(names(&children), ["lo", "net0"]);
        let net0 = tree.lookup(class, "net0", 1).unwrap();
        assert_eq!(net0.node, Node::interface(2, InterfaceEntry::Dir).unwrap());
        assert_eq!(
            names(&tree.children(net0.node, 0).unwrap()),
            ["address", "mtu", "operstate", "ifindex", "flags", "type", "carrier", "statistics"]
        );
        let address = tree.lookup(net0.node, "address", 1).unwrap();
        assert_eq!(text(&tree, address.node), "52:54:00:12:34:56\n");
        let mtu = tree.lookup(net0.node, "mtu", 1).unwrap();
        assert_eq!(text(&tree, mtu.node), "1500\n");
        assert_eq!(tree.lookup(class, "eth9", 1), Err(libc::ENOENT));
        // An interface that goes takes its directory with it.
        let gone = Node::interface(5, InterfaceEntry::Dir).unwrap();
        assert_eq!(tree.attr(gone, 1), Err(libc::ENOENT));
    }

    #[test]
    fn the_statistics_of_a_machines_interface_are_the_kernels() {
        let machine = machine()
            .with("/kernel/class/net/net0/statistics/rx_bytes", "1000\n")
            .with("/kernel/class/net/net0/statistics/tx_dropped", "3\n");
        let tree =
            Tree::new(machine, Arc::new(Netlinks::new(Box::new(NoFiles))), None, (1000, 100));
        let net0 = Node::interface(2, InterfaceEntry::Dir).unwrap();
        let statistics = tree.lookup(net0, "statistics", 1).unwrap();
        assert_eq!(statistics.kind, Kind::Directory);
        let files = tree.children(statistics.node, 0).unwrap();
        assert_eq!(
            names(&files),
            [
                "rx_bytes",
                "rx_packets",
                "rx_errors",
                "rx_dropped",
                "tx_bytes",
                "tx_packets",
                "tx_errors",
                "tx_dropped"
            ]
        );
        assert_eq!(files[0].node.parent(), statistics.node);
        assert_eq!(text(&tree, files[0].node), "1000\n");
        assert_eq!(text(&tree, files[7].node), "3\n");
        assert_eq!(tree.read_file(statistics.node, 0), Err(libc::EISDIR));
    }

    /// What the kernel's `net/dev` of a process in the space says of `lo`.
    const SPACE_DEV: &str = "Inter-|   Receive                                                |  Transmit\n \
        face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
        \x20   lo:      90       9    0    0    0     0          0         0       90       9    0    0    0     0       0          0\n";

    /// A tree whose process 4242 is in a space of `lo`, `eth0` and `eth1`
    /// on loopback segments, and `eth2` (link 5) on a LAN, as a container
    /// on three networks has them.
    fn tree_in_three_places() -> Tree<Fake> {
        let stats = Stats {
            rx_bytes: 1_048_576,
            rx_packets: 800,
            tx_bytes: 4096,
            tx_packets: 40,
            tx_dropped: 4,
            ..Stats::default()
        };
        let space = FakeSpace::new(true);
        {
            let mut state = space.state.lock().unwrap();
            state.links.retain(|link| link.loopback);
            state.places.clear();
        }
        let space = space
            .with_card(2, "eth0", &[], [0; 6], Stats::default())
            .with_card(3, "eth1", &[], [0; 6], Stats::default())
            .with_card(5, "eth2", &[], [2, 0x42, 0xc0, 0xa8, 1, 0x32], stats);
        let shared: Arc<dyn Space> = Arc::new(space);
        Tree::new(
            machine().with("/processes/4242/net/dev", SPACE_DEV).with_space(4242, shared),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (1000, 100),
        )
    }

    #[test]
    fn a_reader_in_a_space_sees_its_links_and_not_the_machines() {
        let tree = tree_in_three_places();
        let class = Node::Fixed(Fixed::SysClassNet);
        let listed = tree.children(class, 4242).unwrap();
        assert_eq!(names(&listed), ["lo", "eth0", "eth1", "eth2"]);
        let numbers: Vec<Node> = listed.iter().map(|child| child.node).collect();
        let expected = [1, 2, 3, 5].map(|index| Node::interface(index, InterfaceEntry::Dir));
        assert_eq!(numbers, expected.map(Option::unwrap));
        assert_eq!(tree.lookup(class, "net0", 4242), Err(libc::ENOENT));
        let eth2 = tree.lookup(class, "eth2", 4242).unwrap();
        assert_eq!(eth2.node, Node::interface(5, InterfaceEntry::Dir).unwrap());
        // Link 4 was never a place; link 2 is the space's, not the machine's.
        let four = Node::interface(4, InterfaceEntry::Dir).unwrap();
        assert_eq!(tree.attr(four, 4242), Err(libc::ENOENT));
        assert!(tree.attr(Node::interface(2, InterfaceEntry::Dir).unwrap(), 4242).is_ok());
        // A reader in the machine's network sees the machine's.
        assert_eq!(names(&tree.children(class, 4300).unwrap()), ["lo", "net0"]);
        assert_eq!(names(&tree.children(class, 0).unwrap()), ["lo", "net0"]);
    }

    #[test]
    fn a_name_in_a_space_is_looked_up_from_its_links_alone() {
        // Every lookup and listing under /sys/class/net asks for the names;
        // the places and `net/dev` are asked only when a file is read.
        let space = Arc::new(FakeSpace::new(true));
        let shared: Arc<dyn Space> = space.clone();
        let tree = Tree::new(
            machine().with("/processes/4242/net/dev", SPACE_DEV).with_space(4242, shared),
            Arc::new(Netlinks::new(Box::new(NoFiles))),
            None,
            (1000, 100),
        );
        let class = Node::Fixed(Fixed::SysClassNet);
        assert_eq!(names(&tree.children(class, 4242).unwrap()), ["lo", "eth0"]);
        let eth0 = tree.lookup(class, "eth0", 4242).unwrap();
        let statistics = tree.lookup(eth0.node, "statistics", 4242).unwrap();
        let received = tree.lookup(statistics.node, "rx_bytes", 4242).unwrap();
        assert_eq!(space.state.lock().unwrap().places_asked, 0);
        assert_eq!(tree.read_file(received.node, 4242), Ok(b"0\n".to_vec()));
        assert_eq!(space.state.lock().unwrap().places_asked, 1);
    }

    #[test]
    fn the_files_of_a_link_of_a_space_are_its_own() {
        let tree = tree_in_three_places();
        let file = |index, entry| {
            let node = Node::interface(index, entry).unwrap();
            String::from_utf8(tree.read_file(node, 4242).unwrap()).unwrap()
        };
        assert_eq!(file(5, InterfaceEntry::Address), "02:42:c0:a8:01:32\n");
        assert_eq!(file(5, InterfaceEntry::Ifindex), "5\n");
        assert_eq!(file(5, InterfaceEntry::Mtu), "1500\n");
        assert_eq!(file(5, InterfaceEntry::Operstate), "up\n");
        assert_eq!(file(5, InterfaceEntry::Flags), "0x1003\n");
        assert_eq!(file(5, InterfaceEntry::Type), "1\n");
        assert_eq!(file(1, InterfaceEntry::Address), "00:00:00:00:00:00\n");
        assert_eq!(file(1, InterfaceEntry::Mtu), "65536\n");
        assert_eq!(file(1, InterfaceEntry::Operstate), "unknown\n");
        assert_eq!(file(1, InterfaceEntry::Flags), "0x9\n");
        // A card on a loopback segment has no MAC address.
        assert_eq!(file(2, InterfaceEntry::Address), "\n");
        let gone = Node::interface(4, InterfaceEntry::Mtu).unwrap();
        assert_eq!(tree.read_file(gone, 4242), Err(libc::ENOENT));
    }

    #[test]
    fn the_statistics_of_a_link_of_a_space_are_the_counters_of_its_place_and_of_lo() {
        let tree = tree_in_three_places();
        let count = |index, entry| {
            let node = Node::interface(index, entry).unwrap();
            String::from_utf8(tree.read_file(node, 4242).unwrap()).unwrap()
        };
        assert_eq!(count(5, InterfaceEntry::RxBytes), "1048576\n");
        assert_eq!(count(5, InterfaceEntry::RxPackets), "800\n");
        assert_eq!(count(5, InterfaceEntry::RxErrors), "0\n");
        assert_eq!(count(5, InterfaceEntry::TxBytes), "4096\n");
        assert_eq!(count(5, InterfaceEntry::TxPackets), "40\n");
        assert_eq!(count(5, InterfaceEntry::TxDropped), "4\n");
        assert_eq!(count(2, InterfaceEntry::RxBytes), "0\n");
        // lo's come from the kernel's `net/dev` of a process in the space.
        assert_eq!(count(1, InterfaceEntry::RxBytes), "90\n");
        assert_eq!(count(1, InterfaceEntry::TxPackets), "9\n");
        let eth2 = Node::interface(5, InterfaceEntry::Statistics).unwrap();
        assert_eq!(names(&tree.children(eth2, 4242).unwrap()).len(), 8);
    }

    #[test]
    fn the_socket_files_are_linuxds_and_private() {
        let tree = tree();
        let dir = tree.attr(Node::Fixed(Fixed::Netlink), 1).unwrap();
        assert_eq!((dir.user, dir.group, dir.mode), (1000, 100, 0o500));
        assert!(tree.children(Node::Fixed(Fixed::Netlink), 0).unwrap().is_empty());
        assert_eq!(tree.attr(Node::Socket(3), 1), Err(libc::ENOENT));
        assert_eq!(tree.read_file(Node::Socket(3), 0), Err(libc::EINVAL));
    }

    #[test]
    fn a_file_has_no_children() {
        let tree = tree();
        assert_eq!(tree.children(Node::Fixed(Fixed::ProcMeminfo), 0), Err(libc::ENOTDIR));
        assert_eq!(tree.children(Node::Socket(1), 0), Err(libc::ENOTDIR));
    }

    #[test]
    fn the_boot_time_is_the_kernels() {
        let boot = tree().boot_time().duration_since(SystemTime::UNIX_EPOCH).unwrap();
        assert_eq!(boot.as_nanos(), 1_700_000_000_123_456_789);
    }
}
