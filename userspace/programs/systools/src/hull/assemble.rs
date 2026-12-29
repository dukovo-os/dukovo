// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `hull create` builds from a [`Plan`] (ADR 0635): the container's
//! resource domain, number space, user map, host name and network space,
//! linuxd, the view of its root filesystem and the keeper, as kernel calls
//! in the order [`build`] makes them, and process 1, which the keeper makes
//! ([`make_process`]).
//!
//! The calls go through [`System`], so that the host's tests check the
//! plan-to-calls mapping against a recording fake: which object each
//! namespace becomes, that process 1 joins them before its filter and
//! credentials are set, and what each process is given. [`Kernel`] is the
//! real one, the radix-process(2), radix-directory(2) and
//! radix-resource-domain(2) calls.
//!
//! Process 1 is made, joined and set up but does not run: the kernel
//! installs a seccomp filter only at the exec of a Linux program, and
//! refuses the exec of a Dukovo program while one waits, so nothing native
//! can wait in it for `start`. The keeper makes it, as it makes `exec`'s
//! processes, because a process ends with the process that made it
//! (radix-process(2)) and `create` ends before `start`: `create` sends the
//! keeper process 1's descriptors and reads back its number (`keeper.rs`).
//! The keeper's `start` execs the container's program in it, which makes
//! it the keeper's child. The keeper never waits for it and ends after
//! it, so it passes to the nearest subreaper, which waits for it, as
//! runc's init does.
//!
//! A namespace the bundle names by path (`/proc/<pid>/ns/<name>`) is
//! that process's, found through `namespace_of`, and one it leaves out
//! is its maker's: the domain's cgroup namespace, the person's network
//! and IPC, the maker's own view. The IPC and cgroup namespaces of a
//! process are files, which the keeper holds and each process of the
//! container joins; `/dev/shm` of a container in another process's IPC
//! namespace is a memory filesystem of its own, as a new namespace's,
//! since it belongs to the mount table and not to the IPC namespace. The
//! network space is made from the
//! person's network capability, put on its segment and given its
//! settings and published ports while Hull still holds it; the keeper
//! keeps it for `connect`, `disconnect`, `publish` and `unpublish`, and
//! the processes are joined with the right to use it but not to change
//! it.
//!
//! The order matters in four places:
//!
//! - linuxd is serving before the view is built, as `proc` and `sys` are
//!   opened from its filesystem.
//! - process 1 joins the user map, which makes it the map's root with
//!   every capability, before `set_credentials` narrows it to
//!   `process.user` and `process.capabilities`.
//! - the network space is made, put on its segment, set and published
//!   before the keeper is given it, as the keeper's capability is the
//!   only one with the control right that outlives `create`.
//! - the keeper is started last, as it is given the view, the domain and
//!   the spaces, and a process can be given capabilities only before it
//!   runs.
//!
//! When a container is refused at a step, the message names the step's
//! kernel call.

pub(crate) mod kernel;
pub mod layout;

pub use kernel::Kernel;

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;

use radix_abi::capability::Rights;
use radix_abi::process::{Credentials, ExecFilterFlags, LimitKind, NamespaceKind};
use radix_abi::resource_domain::{NAME_MAX, NO_LIMIT, NO_THREAD_LIMIT, WEIGHT_DEFAULT};
use radix_abi::startup;
use ring::digest;

use self::layout::{Attach, Layout, Look, Source};
use super::checkpoint::image::hex;
use super::network::{Join, Prefixes};
use super::places::{self, Link, PlaceSpec, Route, SegmentSpec};
use super::plan::{
    CAPABILITIES, CpuCap, CpuLimits, IdRange, IoLimits, Limits, Membership, MountKind, NO_THREADS,
    Namespaces, Network, Plan, ProcessPlan, Protocol, Publish, Setting, clean,
};
use super::seccomp::Filter;

/// The flag of `exec_filter` that gives the process `no_new_privs` with
/// its filter, as `process.noNewPrivileges` asks.
pub const NO_NEW_PRIVS: ExecFilterFlags = ExecFilterFlags::NO_NEW_PRIVS;

/// To read and change, and to copy and pass on, as `fork` and `exec`
/// need; never the bypass right, and never control.
pub const GIVEN: Rights = Rights(
    Rights::READ.bits() | Rights::WRITE.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);
/// To read, and to copy and pass on.
pub const READ_ONLY: Rights =
    Rights(Rights::READ.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits());
/// A program's end of linuxd's endpoint: to send, and to pass the call's
/// own capability, and to copy and pass on, as `fork` needs; never to
/// receive.
const PROGRAM_ENDPOINT: Rights = Rights(
    Rights::SEND.bits() | Rights::GRANT.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);

/// To send and receive and read what is in a network space, and to copy
/// and pass on; never to control it. What a container's processes are
/// joined to, as Linux's `CAP_NET_ADMIN` is not theirs to take by holding
/// the space: linuxd asks the kernel for each caller's rights (ADR 0638).
const SPACE_GIVEN: Rights = Rights(
    Rights::SEND.bits()
        | Rights::RECEIVE.bits()
        | Rights::READ.bits()
        | Rights::COPY.bits()
        | Rights::TRANSFER.bits(),
);

/// The keeper's slot for linuxd's endpoint, with every right, from which
/// it gives linuxd the receive end each time it starts it. Free in
/// radix-startup(2)'s table, after SLOT_HOST.
pub const KEEPER_ENDPOINT: u32 = startup::SLOT_HOST + 1;
/// The keeper's slot for the container's network space, with every right,
/// which it joins each process to and changes for `hull network`. The
/// last free slot before the descriptors' (SLOT_FD_BASE).
pub const KEEPER_SPACE: u32 = startup::SLOT_HOST + 2;
/// The keeper's descriptors: the FUSE connection and its filesystem's
/// root, which it hands linuxd as linuxd's 3 and 4; the container's view;
/// linuxd's root; and linuxd's program.
pub const KEEPER_CONNECTION: u32 = 3;
pub const KEEPER_FS_ROOT: u32 = 4;
pub const KEEPER_VIEW: u32 = 5;
pub const KEEPER_LINUXD_ROOT: u32 = 6;
pub const KEEPER_LINUXD: u32 = 7;
/// The keeper's descriptors for the files of the IPC and cgroup namespaces
/// of another process that the container joins by path, each held only
/// when the container has one.
pub const KEEPER_IPC: u32 = 8;
pub const KEEPER_CGROUP: u32 = 9;
/// The keeper's descriptor of its end of linuxd's control socket, which it
/// asks for linuxd's state at a checkpoint and gives it back through at a
/// restore. linuxd ends the container when it closes, so the keeper holds
/// it for as long as linuxd runs.
pub const KEEPER_CONTROL: u32 = 10;
/// The keeper's descriptor of the container's own memory filesystem, its
/// `/dev/shm`, with every right `memory_filesystem` gave, the bypass
/// right among them, which a checkpoint reads the System V objects
/// through and a restore makes them again through: held only when the
/// container has an IPC namespace of its own.
pub const KEEPER_SHM: u32 = 11;

/// The metric of the default route of a container's place `eth0` on a
/// network of Hull's own; `ethN`'s is N more, as the kernel's
/// `join_segment` gives them (ADR 0943).
pub const FIRST_METRIC: u32 = 100;

/// The program the keeper is: systools, by this name.
pub const HULL: &str = "/system/commands/hull";
/// linuxd's program.
pub const LINUXD: &str = "/system/commands/linuxd";

/// The `PATH` runc looks in when the process's environment has none.
const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// The file mode mask of a process whose `process.user.umask` is not given,
/// as runc's (`finalizeRootfs` of its libcontainer/rootfs_linux.go).
const DEFAULT_UMASK: u32 = 0o022;

/// Something that failed, in words that name the call.
pub type Failed = String;

/// Why an exec did not run its program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRun {
    /// Whether it was that the program's mode does not let the process
    /// run it.
    pub denied: bool,
    /// The reason, in runc's words.
    pub why: Failed,
}

impl From<NotRun> for Failed {
    fn from(not_run: NotRun) -> Failed {
        not_run.why
    }
}

/// The kernel calls that put a network space on a segment and publish its
/// ports: the part of [`System`] that `hull-network` makes as well, when
/// Podman has it set a container's network up. Each that opens a segment
/// or a space returns the slot it put it in, which stays the caller's
/// until [`Spaces::close`].
pub trait Spaces {
    /// `process namespace_of` the `kind` of process `pid`'s, as the
    /// capability a process joins.
    fn namespace_of(&mut self, pid: u64, kind: NamespaceKind) -> Result<u32, Failed>;
    /// `network open_segment` of the person's segment `name`, which the
    /// first member makes with `prefixes`.
    fn open_segment(&mut self, name: &str, prefixes: &Prefixes) -> Result<u32, Failed>;
    /// `network_space join_segment` of `space` on the segment in
    /// `segment`, taking the address `v4` and `v6` give, or the next free
    /// host where one is empty.
    fn join_segment(
        &mut self,
        space: u32,
        segment: u32,
        v4: &[u8],
        v6: &[u8],
    ) -> Result<(), Failed>;
    /// `network_space publish`.
    fn publish(&mut self, space: u32, port: &Publish) -> Result<(), Failed>;
    /// `network_space unpublish` of `host` on `address`, or, for none, on
    /// every address it is published on.
    fn unpublish(
        &mut self,
        space: u32,
        protocol: Protocol,
        host: u16,
        address: Option<IpAddr>,
    ) -> Result<(), Failed>;
    /// `network make_segment`: the person's segment `spec` names, made as
    /// `spec` says if it is new, with its capability in a slot.
    fn make_segment(&mut self, spec: &SegmentSpec) -> Result<u32, Failed>;
    /// `network_space join_place` of `space` on the segment in `segment`,
    /// as `place` asks: the number of the link it made.
    fn join_place(&mut self, space: u32, segment: u32, place: &PlaceSpec) -> Result<u32, Failed>;
    /// `network_space leave_place` of the link numbered `index`.
    fn leave_place(&mut self, space: u32, index: u32) -> Result<(), Failed>;
    /// `network_space set_routes`: the static routes through the link
    /// numbered `index`, in place of those it had.
    fn set_routes(&mut self, space: u32, index: u32, routes: &[Route]) -> Result<(), Failed>;
    /// `network_space places`: each place of the space, in the order of
    /// their link numbers, with its routes and counters.
    fn places(&mut self, space: u32) -> Result<Vec<Link>, Failed>;
    /// `network_space set_place_address`: the address, prefix length and
    /// gateway a DHCP lease gives the link numbered `index`, or none to
    /// take its address away.
    fn set_place_address(
        &mut self,
        space: u32,
        index: u32,
        lease: Option<(Ipv4Addr, u8, Option<Ipv4Addr>)>,
    ) -> Result<(), Failed>;
    /// Deletes the capability in `slot`.
    fn close(&mut self, slot: u32);
}

/// The kernel calls `create`, the keeper and `exec` make, and the
/// keeper's requests to linuxd. Each that makes an object returns the
/// slot it put it in, which stays the caller's until [`Spaces::close`].
pub trait System: Spaces {
    /// `resource_domain create` below `parent`, with every right.
    fn create_domain(
        &mut self,
        parent: u32,
        name: &str,
        weight: u32,
        limit_pages: u64,
    ) -> Result<u32, Failed>;
    /// `resource_domain set_weight`.
    fn set_weight(&mut self, domain: u32, weight: u32) -> Result<(), Failed>;
    /// `resource_domain set_limit`: the memory limit in pages.
    fn set_memory_limit(&mut self, domain: u32, pages: u64) -> Result<(), Failed>;
    /// `resource_domain set_threads`.
    fn set_threads(&mut self, domain: u32, limit: u32) -> Result<(), Failed>;
    /// `resource_domain set_io`: the weight, and the rates read and
    /// written in bytes and in requests.
    fn set_io(&mut self, domain: u32, weight: u32, rates: [u64; 4]) -> Result<(), Failed>;
    /// `resource_domain io`: the weight and rates the domain has, in
    /// [`System::set_io`]'s order.
    fn io(&mut self, domain: u32) -> Result<(u32, [u64; 4]), Failed>;
    /// `resource_domain set_cpu`.
    fn set_cpu(&mut self, domain: u32, cap: CpuCap) -> Result<(), Failed>;
    /// `resource_domain cpu`: the cap the domain has now, without its
    /// weight.
    fn cpu_cap(&mut self, domain: u32) -> Result<CpuCap, Failed>;
    /// `resource_domain set_cpus`: the CPU mask and the memory nodes word.
    fn set_cpus(&mut self, domain: u32, cpus: &[u8], nodes: u64) -> Result<(), Failed>;
    /// `resource_domain cpus`: the domain's own CPU mask and nodes word.
    fn cpu_sets(&mut self, domain: u32) -> Result<(Vec<u8>, u64), Failed>;
    /// `resource_domain share_namespace`: the domain shows the cgroup
    /// namespace of the domain in slot `with`, its parent's.
    fn share_cgroup_namespace(&mut self, domain: u32, with: u32) -> Result<(), Failed>;
    /// `resource_domain processes`.
    fn processes(&mut self, domain: u32) -> Result<u32, Failed>;
    /// `process make_number_space`.
    fn make_number_space(&mut self) -> Result<u32, Failed>;
    /// `process make_user_map` of the triples.
    fn make_user_map(&mut self, users: &[u8], groups: &[u8]) -> Result<u32, Failed>;
    /// `process make_host_name`.
    fn make_host_name(&mut self, name: &str, domain: &str) -> Result<u32, Failed>;
    /// `network make_space`, through the person's network capabilities.
    fn make_network_space(&mut self) -> Result<u32, Failed>;
    /// `network_space setting` of `name`, changed to `value`.
    fn set_setting(&mut self, space: u32, name: &str, value: &str) -> Result<(), Failed>;
    /// `capability derive` of `slot` with `rights`.
    fn narrow(&mut self, slot: u32, rights: Rights) -> Result<u32, Failed>;
    /// `directory map_owners` of `tree` through the user map.
    fn map_owners(&mut self, tree: u32, map: u32) -> Result<u32, Failed>;
    /// `directory memory_filesystem`, acting for `of`'s name: one that
    /// holds `size` bytes at most, or 0 for no limit of its own, charged to
    /// `domain`.
    fn memory_filesystem(&mut self, of: u32, size: u64, domain: u32) -> Result<u32, Failed>;
    /// `directory pts_instance`, acting for `of`'s name: a folder of
    /// pseudo-terminals of its own.
    fn pts_instance(&mut self, of: u32) -> Result<u32, Failed>;
    /// `directory open` of `path` beneath `from`, a folder or a file that
    /// is no link, with [`GIVEN`] or [`READ_ONLY`].
    fn open(&mut self, from: u32, path: &str, folder: bool, write: bool) -> Result<u32, Failed>;
    /// `directory open` of a program to run, through links: `None` if
    /// nothing is there, or a folder is. A file that no one may execute and
    /// anything else that is no regular file are refused, without waiting
    /// for the other end of a pipe; one that this process may not read is
    /// not, as the process that is to run it may.
    fn open_program(&mut self, from: u32, path: &str) -> Result<Option<u32>, Failed>;
    /// `process create` of an endpoint.
    fn make_endpoint(&mut self) -> Result<u32, Failed>;
    /// `directory serve_fuse` of the connection, whose files' owners are
    /// ids inside the user map `map`: the filesystem's root.
    fn serve_fuse(&mut self, connection: u32, map: u32) -> Result<u32, Failed>;
    /// `directory make_view`, acting for `of`'s name.
    fn make_view(&mut self, of: u32) -> Result<u32, Failed>;
    /// `directory make_view_as` with `shared_namespace`: the view of a
    /// container with no mount namespace of its own, which shows its
    /// maker's.
    fn make_view_shared(&mut self, of: u32) -> Result<u32, Failed>;
    /// `directory attach` of `what` at `at`, a path in the view.
    fn attach(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed>;
    /// [`System::attach`] of a person's folder, or with `under`
    /// [`System::attach_under`]: `Ok(false)`, with nothing attached, when
    /// `what` is a view's own folder, which no view may attach
    /// (`not_supported`).
    fn attach_folder(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        under: bool,
    ) -> Result<bool, Failed>;
    /// `directory attach_under` of the folder `what` under the view's
    /// folder at `at`, `.` for its root.
    fn attach_under(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed>;
    /// `directory attach_link`.
    fn attach_link(&mut self, view: u32, at: &str, target: &str) -> Result<(), Failed>;
    /// `directory attach_names` of the folder `what`, with `names` alone.
    fn attach_names(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        names: &[String],
    ) -> Result<(), Failed>;
    /// `process create` of a process of this one's, in its domain.
    fn create_process(&mut self) -> Result<u32, Failed>;
    /// `resource_domain create_process`.
    fn create_process_in(&mut self, domain: u32) -> Result<u32, Failed>;
    /// `resource_domain set_server`: `child` is the domain's server, which
    /// a freeze never holds (ADR 0953).
    fn set_server(&mut self, domain: u32, child: u32) -> Result<(), Failed>;
    /// `process join`.
    fn join(&mut self, child: u32, what: u32) -> Result<(), Failed>;
    /// `process exec_filter`.
    fn exec_filter(
        &mut self,
        child: u32,
        program: &[u8],
        flags: ExecFilterFlags,
    ) -> Result<(), Failed>;
    /// `process set_credentials`.
    fn set_credentials(&mut self, child: u32, block: &[u8]) -> Result<(), Failed>;
    /// `process start_limit`, on the child's own capability.
    fn start_limit(
        &mut self,
        child: u32,
        kind: LimitKind,
        soft: u64,
        hard: u64,
    ) -> Result<(), Failed>;
    /// `process share` of `from` into the child's slot `to`.
    fn share(&mut self, child: u32, from: u32, to: u32, rights: Rights) -> Result<(), Failed>;
    /// The person's network, as a session gives it (`signin`).
    fn give_network(&mut self, child: u32) -> Result<(), Failed>;
    /// memory.jit, when the session holds it.
    fn give_jit(&mut self, child: u32) -> Result<(), Failed>;
    /// `process info`'s number: the machine's number of the process.
    fn number(&mut self, child: u32) -> Result<u64, Failed>;
    /// `number_space local`: the number in space `numbers` of the process
    /// whose machine number is `machine`.
    fn local_number(&mut self, numbers: u32, machine: u64) -> Result<u64, Failed>;
    /// `process exec` of the open program in `program`, which starts with
    /// the file mode mask `umask`, or this process's own.
    fn exec(
        &mut self,
        child: u32,
        program: u32,
        block: &[u8],
        umask: Option<u32>,
    ) -> Result<(), NotRun>;
    /// `resource_domain stop`: ends what a failed `create` started.
    fn stop(&mut self, domain: u32);
    /// A connected pair of Unix stream sockets (socketpair(2)): linuxd's
    /// control socket, and the end the keeper keeps.
    fn socket_pair(&mut self) -> Result<(u32, u32), Failed>;
    /// Sends `request`, one line of JSON, on linuxd's control socket in
    /// slot `control`, and reads the answer line (linuxd(8)): without its
    /// newline.
    fn ask_linuxd(&mut self, control: u32, request: &[u8]) -> Result<Vec<u8>, Failed>;
}

/// What `create` opened before the assembly, by slot.
#[derive(Debug, Clone, Default)]
pub struct Held {
    /// The `/devices/fuse` connection linuxd serves.
    pub connection: u32,
    /// systools, open: the keeper's program.
    pub hull: u32,
    /// linuxd's program, open.
    pub linuxd: u32,
    /// The keeper's and linuxd's 0, 1 and 2: nothing, and the keeper's
    /// log twice.
    pub daemon_stdio: [u32; 3],
}

/// Everything [`build`] works from.
#[derive(Clone)]
pub struct Input<'a> {
    pub id: &'a str,
    pub plan: &'a Plan,
    pub layout: &'a Layout,
    /// linuxd's root, as [`layout::linuxd_root`] lays it out.
    pub linuxd_root: &'a [Attach],
    /// What lists the person's folders, for one that is a view's own and
    /// is attached entry by entry.
    pub look: &'a dyn Look,
    /// The root filesystem's absolute path in the person's root.
    pub rootfs: &'a str,
    /// The machine's own host name, which linuxd shows a container with
    /// no `uts` namespace.
    pub machine_name: &'a str,
    /// The containers' folder, `--root`, which the keeper is given.
    pub root: &'a str,
    /// The file of the container's mounts, which linuxd reads.
    pub mounts_file: &'a str,
    /// The prefixes of the segment a network space of its own joins, as
    /// the network's file gives them: empty for the default's.
    pub prefixes: &'a Prefixes,
    pub held: &'a Held,
}

/// What [`build`] made, for `state.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Built {
    /// The keeper's machine number.
    pub keeper: u64,
    /// linuxd's machine number.
    pub linuxd: u64,
}

/// Refuses what Hull cannot leave out: a container without a `pid`
/// namespace, which `--pid=host` asks for, would number its processes as
/// the person's are, and linuxd shows its processes by the numbers of the
/// container's own number space. A type left out of the others shares its
/// maker's.
///
/// # Errors
///
/// The namespace that is missing, named as `config.json` names it.
pub fn check_namespaces(namespaces: Namespaces) -> Result<(), String> {
    if namespaces.pid == Membership::Maker {
        return Err("config.json: 'linux.namespaces' has no pid namespace, and Hull cannot run a \
                    container without one: a container's processes are numbered in a number \
                    space of its own."
            .into());
    }
    Ok(())
}

/// The domain's name: the ID, or for one longer than a domain's name holds
/// its start and a hash of the state's root and the ID, so that `ps` tells
/// apart containers whose IDs start alike. A name is for people: nothing
/// finds a domain by it. An ID is ASCII (`state::check_id`), so any cut is
/// whole characters.
#[must_use]
pub fn domain_name(root: &str, id: &str) -> String {
    let most = NAME_MAX as usize;
    if id.len() <= most {
        return id.to_string();
    }
    let hash = digest::digest(&digest::SHA256, format!("{root}/{id}").as_bytes());
    let hash = hex(&hash.as_ref()[..4]);
    format!("{}-{hash}", &id[..most - 1 - hash.len()])
}

/// The domain's thread limit for a container's `threads`: with room for
/// linuxd's above the container's own (`sysapi::domain`).
fn thread_limit(threads: u64) -> u32 {
    if threads == NO_THREADS {
        return NO_THREAD_LIMIT;
    }
    let own = u32::try_from(threads).unwrap_or(u32::MAX);
    sysapi::domain::domain_thread_limit(own).min(NO_THREAD_LIMIT - 1)
}

/// `update`: sets the limits of the domain that `limits` gives, and leaves
/// the others as they are.
///
/// # Errors
///
/// The call that failed, in the kernel's words.
pub fn update(sys: &mut dyn System, domain: u32, limits: &Limits) -> Result<(), Failed> {
    if let Some(weight) = limits.cpu_weight {
        sys.set_weight(domain, weight)?;
    }
    if let Some(pages) = limits.memory_pages {
        sys.set_memory_limit(domain, pages)?;
    }
    apply_limits(sys, domain, limits)
}

/// Sets those of `limits` that a domain is not made with: its threads', its
/// disks' and its CPUs'. `create` and `update` both call it.
fn apply_limits(sys: &mut dyn System, domain: u32, limits: &Limits) -> Result<(), Failed> {
    if let Some(threads) = limits.threads {
        sys.set_threads(domain, thread_limit(threads))?;
    }
    apply_io(sys, domain, &limits.io)?;
    apply_cpu(sys, domain, &limits.cpu)
}

/// Sets the domain's disk weight and rates that `io` gives, over what the
/// domain has: the kernel takes the five together.
fn apply_io(sys: &mut dyn System, domain: u32, io: &IoLimits) -> Result<(), Failed> {
    let given = [io.read_bytes, io.write_bytes, io.read_ios, io.write_ios];
    if io.weight.is_none() && given.iter().all(Option::is_none) {
        return Ok(());
    }
    let (weight, mut rates) = sys.io(domain)?;
    for (rate, given) in rates.iter_mut().zip(given) {
        match given {
            None => {}
            Some(0) => *rate = NO_LIMIT,
            Some(given) => *rate = given,
        }
    }
    sys.set_io(domain, io.weight.unwrap_or(weight), rates)
}

/// Sets the domain's CPU time cap, idle class, CPUs and memory nodes that
/// `cpu` gives, over what the domain has: the kernel takes the cap's four
/// fields together and the sets' two together, and a field `cpu` leaves
/// out stays as it is.
fn apply_cpu(sys: &mut dyn System, domain: u32, cpu: &CpuLimits) -> Result<(), Failed> {
    if cpu.gives_cap() {
        let current = sys.cpu_cap(domain)?;
        let cap = cpu.cap_over(current);
        if cap != current {
            sys.set_cpu(domain, cap)?;
        }
    }
    if cpu.cpus.is_some() || cpu.mems.is_some() {
        let (own_cpus, own_nodes) = sys.cpu_sets(domain)?;
        let cpus = cpu.cpus.as_ref().map_or(own_cpus, |asked| asked.list.mask());
        let nodes = cpu.mems.as_ref().map_or(own_nodes, |asked| asked.list.nodes_word());
        sys.set_cpus(domain, &cpus, nodes)?;
    }
    Ok(())
}

/// A user or group map as `make_user_map` takes it: little-endian
/// triples of inside, outside and count.
#[must_use]
pub fn triples(ranges: &[IdRange]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(ranges.len() * 12);
    for range in ranges {
        for word in [range.inside, range.outside, range.size] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes
}

/// The kernel's kind of a `process.rlimits` type.
#[must_use]
pub fn limit_kind(name: &str) -> Option<LimitKind> {
    Some(match name {
        "RLIMIT_CPU" => LimitKind::Cpu,
        "RLIMIT_FSIZE" => LimitKind::FileSize,
        "RLIMIT_DATA" => LimitKind::Data,
        "RLIMIT_STACK" => LimitKind::Stack,
        "RLIMIT_CORE" => LimitKind::Core,
        "RLIMIT_RSS" => LimitKind::Resident,
        "RLIMIT_NPROC" => LimitKind::Processes,
        "RLIMIT_NOFILE" => LimitKind::Files,
        "RLIMIT_MEMLOCK" => LimitKind::LockedMemory,
        "RLIMIT_AS" => LimitKind::AddressSpace,
        "RLIMIT_LOCKS" => LimitKind::Locks,
        "RLIMIT_SIGPENDING" => LimitKind::PendingSignals,
        "RLIMIT_MSGQUEUE" => LimitKind::MessageQueues,
        "RLIMIT_NICE" => LimitKind::Nice,
        "RLIMIT_RTPRIO" => LimitKind::RealtimePriority,
        "RLIMIT_RTTIME" => LimitKind::RealtimeTime,
        _ => return None,
    })
}

/// The bits of a capability set, Linux's numbering.
fn capability_bits(field: &str, names: &[String]) -> Result<u64, String> {
    names.iter().try_fold(0u64, |bits, name| {
        let number = CAPABILITIES.iter().position(|known| known == name).ok_or_else(|| {
            format!("config.json: 'process.capabilities.{field}' has {name}, which Linux has not")
        })?;
        Ok(bits | 1 << number)
    })
}

/// Every capability Linux has: what the user map's root holds.
const ALL_CAPABILITIES: u64 = (1 << CAPABILITIES.len()) - 1;

/// A process's capability sets: bounding, permitted, effective,
/// inheritable and ambient.
struct Sets {
    bounding: u64,
    permitted: u64,
    effective: u64,
    inheritable: u64,
    ambient: u64,
}

fn sets(process: &ProcessPlan) -> Result<Sets, String> {
    Ok(match &process.capabilities {
        Some(caps) => Sets {
            bounding: capability_bits("bounding", &caps.bounding)?,
            permitted: capability_bits("permitted", &caps.permitted)?,
            effective: capability_bits("effective", &caps.effective)?,
            inheritable: capability_bits("inheritable", &caps.inheritable)?,
            ambient: capability_bits("ambient", &caps.ambient)?,
        },
        // What Linux leaves the root of a user namespace, as runc leaves
        // it; another user keeps none, as Linux drops them when root's
        // ids change.
        None => {
            let held = if process.user.uid == 0 { ALL_CAPABILITIES } else { 0 };
            Sets {
                bounding: ALL_CAPABILITIES,
                permitted: held,
                effective: held,
                inheritable: 0,
                ambient: 0,
            }
        }
    })
}

/// The Credentials record `set_credentials` takes for `process`: its
/// user, group and other groups for every id, and its capability sets.
///
/// # Errors
///
/// More other groups than the record holds, a capability Linux has not,
/// or sets the kernel would refuse, named as `config.json` names them.
pub fn credentials(process: &ProcessPlan) -> Result<Vec<u8>, String> {
    let user = &process.user;
    let groups = &user.additional_gids;
    let most = 32;
    if groups.len() > most {
        return Err(format!(
            "config.json: 'process.user.additionalGids' has {} groups, and a process has at most \
             {most}",
            groups.len()
        ));
    }
    let sets = sets(process)?;
    if sets.effective & !sets.permitted != 0 {
        return Err("config.json: 'process.capabilities.effective' has capabilities that \
                    'permitted' has not"
            .into());
    }
    if sets.ambient & !(sets.permitted & sets.inheritable) != 0 {
        return Err("config.json: 'process.capabilities.ambient' has capabilities that \
                    'permitted' and 'inheritable' have not both"
            .into());
    }
    let mut block = vec![0u8; Credentials::SIZE];
    let mut put = |at: usize, bytes: &[u8]| block[at..at + bytes.len()].copy_from_slice(bytes);
    for at in [
        Credentials::OFFSET_USER,
        Credentials::OFFSET_EFFECTIVE_USER,
        Credentials::OFFSET_SAVED_USER,
        Credentials::OFFSET_FS_USER,
    ] {
        put(at, &user.uid.to_le_bytes());
    }
    for at in [
        Credentials::OFFSET_GROUP,
        Credentials::OFFSET_EFFECTIVE_GROUP,
        Credentials::OFFSET_SAVED_GROUP,
        Credentials::OFFSET_FS_GROUP,
    ] {
        put(at, &user.gid.to_le_bytes());
    }
    let count = u32::try_from(groups.len()).unwrap_or(u32::MAX);
    put(Credentials::OFFSET_GROUP_COUNT, &count.to_le_bytes());
    put(Credentials::OFFSET_PERMITTED, &sets.permitted.to_le_bytes());
    put(Credentials::OFFSET_EFFECTIVE, &sets.effective.to_le_bytes());
    put(Credentials::OFFSET_INHERITABLE, &sets.inheritable.to_le_bytes());
    put(Credentials::OFFSET_BOUNDING, &sets.bounding.to_le_bytes());
    put(Credentials::OFFSET_AMBIENT, &sets.ambient.to_le_bytes());
    for (index, group) in groups.iter().enumerate() {
        put(Credentials::OFFSET_GROUPS + 4 * index, &group.to_le_bytes());
    }
    Ok(block)
}

/// The flags of a process's `exec_filter` besides its profile's:
/// `no_new_privs` only when `process.noNewPrivileges` asks for it. The
/// kernel asks a filtered process for neither `no_new_privs` nor
/// CAP_SYS_ADMIN when it is in a user map, as a container's processes are
/// (ADR 0634), so a set-ID program in a container whose `noNewPrivileges`
/// is false, Podman's default, gains its ids as on Linux.
#[must_use]
pub fn filter_flags(process: &ProcessPlan) -> ExecFilterFlags {
    if process.no_new_privileges { NO_NEW_PRIVS } else { ExecFilterFlags::NONE }
}

/// Sets up a process that has joined a container's spaces and has not
/// run: its filter, its credentials and its limits. Shared by `create`'s
/// process 1 and `exec`'s. A process `exec` gives `no_new_privs` in a
/// container without a filter gets one that allows every call to carry it.
///
/// # Errors
///
/// The step that failed.
pub fn prepare(
    sys: &mut dyn System,
    child: u32,
    process: &ProcessPlan,
    filter: Option<&Filter>,
) -> Result<(), String> {
    let carrier = process.no_new_privileges.then(Filter::allowing_all);
    if let Some(filter) = filter.or(carrier.as_ref()) {
        let flags = filter.flags.union(filter_flags(process));
        sys.exec_filter(child, &filter.program, flags)?;
    }
    set_bounds(sys, child, process)
}

/// Gives `child` `process`'s credentials and limits: the bounds a restore
/// checks a record's against (radix-process(2)'s `restore`).
fn set_bounds(sys: &mut dyn System, child: u32, process: &ProcessPlan) -> Result<(), String> {
    sys.set_credentials(child, &credentials(process)?)?;
    for limit in &process.rlimits {
        let kind = limit_kind(&limit.kind).ok_or_else(|| {
            format!("config.json: 'process.rlimits' has {}, which Linux has not", limit.kind)
        })?;
        sys.start_limit(child, kind, limit.soft, limit.hard)?;
    }
    Ok(())
}

/// Builds the container: everything `create` makes, in order, up to the
/// keeper, which `create` then asks for process 1. On a failure the
/// domain is stopped, which ends linuxd.
///
/// # Errors
///
/// The step that failed, with the kernel's reason.
pub fn build(sys: &mut dyn System, input: &Input<'_>) -> Result<Built, String> {
    let plan = input.plan;
    check_namespaces(plan.namespaces)?;
    let weight = plan.limits.cpu_weight.unwrap_or(WEIGHT_DEFAULT);
    let pages = plan.limits.memory_pages.unwrap_or(NO_LIMIT);
    let name = domain_name(input.root, input.id);
    let domain = sys.create_domain(startup::SLOT_DOMAIN, &name, weight, pages)?;
    let built = assemble(sys, input, domain);
    if built.is_err() {
        sys.stop(domain);
    }
    built
}

/// What linuxd is started with, by `create` and by the keeper again.
#[derive(Debug, Clone)]
pub struct Daemon {
    pub domain: u32,
    pub numbers: u32,
    pub users: u32,
    pub host: u32,
    pub endpoint: u32,
    pub connection: u32,
    pub fs_root: u32,
    /// Its root, [`layout::linuxd_root`]'s view.
    pub root: u32,
    /// Its program, open.
    pub program: u32,
    /// Its 0, 1 and 2.
    pub stdio: [u32; 3],
    /// The file of the container's mounts.
    pub mounts_file: String,
    /// `process.oomScoreAdj`, which linuxd shows as each of the
    /// container's processes' `oom_score_adj`: kept and shown, as the
    /// kernel's out-of-memory policy is by domain (ADR 0029).
    pub oom_score_adj: i32,
}

/// A linuxd started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Linuxd {
    /// Its machine number.
    pub number: u64,
    /// The slot of the starter's end of its control socket, which the
    /// keeper asks for linuxd's state at a checkpoint and gives it back
    /// through at a restore.
    pub control: u32,
}

/// Starts linuxd for a container (`linuxd serve --container`, linuxd(8)),
/// in its domain, with the objects in the slots it looks in and one end
/// of a socket pair as its control socket, as the domain's server, which
/// `pause` and checkpoint leave running to answer the calls the
/// container's threads wait on.
///
/// # Errors
///
/// The step that failed.
pub fn start_linuxd(sys: &mut dyn System, daemon: &Daemon, again: bool) -> Result<Linuxd, String> {
    let (given, control) = sys.socket_pair()?;
    let started = run_linuxd(sys, daemon, again, given);
    // linuxd holds its own end now, and the starter's would keep it open
    // after the keeper closes the other.
    sys.close(given);
    match started {
        Ok(number) => Ok(Linuxd { number, control }),
        Err(why) => {
            sys.close(control);
            Err(why)
        }
    }
}

/// Makes linuxd's process with its objects and `control` as its
/// descriptor 5, and runs it: its machine number.
fn run_linuxd(
    sys: &mut dyn System,
    daemon: &Daemon,
    again: bool,
    control: u32,
) -> Result<u64, String> {
    let child = sys.create_process_in(daemon.domain)?;
    let fd = |n: u32| startup::SLOT_FD_BASE + n;
    let mut shares = vec![
        (daemon.root, startup::SLOT_ROOT, Rights::ALL),
        (startup::SLOT_RANDOM, startup::SLOT_RANDOM, Rights::ALL),
        (startup::SLOT_LOG, startup::SLOT_LOG, Rights::ALL),
        (daemon.connection, fd(3), Rights::ALL),
        (daemon.fs_root, fd(4), Rights::ALL),
        (control, fd(5), Rights::ALL),
        (daemon.endpoint, startup::SLOT_LINUX, Rights::RECEIVE),
        (daemon.numbers, startup::SLOT_NUMBERS, Rights::READ),
        (daemon.users, startup::SLOT_USERS, Rights::READ),
        (daemon.host, startup::SLOT_HOST, Rights::READ),
        (daemon.domain, startup::SLOT_DOMAIN, Rights::READ),
    ];
    for (n, &slot) in (0..).zip(&daemon.stdio) {
        shares.push((slot, fd(n), Rights::ALL));
    }
    for (from, to, rights) in shares {
        sys.share(child, from, to, rights)?;
    }
    let mut args: Vec<&[u8]> = vec![b"linuxd", b"serve", b"--container"];
    if again {
        args.push(b"--again");
    }
    let env = [
        format!("LINUXD_MOUNTS={}", daemon.mounts_file),
        format!("LINUXD_OOM_SCORE_ADJ={}", daemon.oom_score_adj),
        "PATH=/system/commands".into(),
    ];
    let block = crate::signin::exec_block_in(b"/", LINUXD.as_bytes(), &args, &env);
    // Before it runs, so that no pause between can hold it.
    sys.set_server(daemon.domain, child)?;
    sys.exec(child, daemon.program, &block, None)?;
    let number = sys.number(child)?;
    sys.close(child);
    Ok(number)
}

/// The objects the container's processes are given.
struct Objects {
    domain: u32,
    numbers: u32,
    users: u32,
    /// The container's host name, or the machine's for linuxd alone.
    host: u32,
    /// The container's network space, if it has one.
    space: Option<u32>,
    base: u32,
    mapped: u32,
    ipc: u32,
    /// The files of the IPC and cgroup namespaces of the processes the
    /// bundle's paths name.
    ipc_namespace: Option<u32>,
    cgroup_namespace: Option<u32>,
    endpoint: u32,
    fs_root: u32,
}

/// The container's number space: that of the process a path names, or one
/// of its own.
fn number_space(sys: &mut dyn System, pid: Membership) -> Result<u32, String> {
    match pid {
        Membership::Of(pid) => sys.namespace_of(pid, NamespaceKind::Numbers),
        Membership::New | Membership::Maker => sys.make_number_space(),
    }
}

/// The file of the namespace of `kind` of the process a path names, for
/// a container that joins one: its IPC and cgroup namespaces, which no
/// capability stands for.
fn namespace_file(
    sys: &mut dyn System,
    membership: Membership,
    kind: NamespaceKind,
) -> Result<Option<u32>, String> {
    match membership {
        Membership::Of(pid) => sys.namespace_of(pid, kind).map(Some),
        Membership::New | Membership::Maker => Ok(None),
    }
}

/// The container's user map: that of the process a path names, or one of
/// its own from the plan's ranges. A container with no `user` namespace
/// has one too, of the process's own ids, which `set_credentials` needs.
fn user_map(sys: &mut dyn System, plan: &Plan) -> Result<u32, String> {
    match plan.namespaces.user {
        Membership::Of(pid) => sys.namespace_of(pid, NamespaceKind::Users),
        Membership::New | Membership::Maker => {
            sys.make_user_map(&triples(&plan.id_maps.users), &triples(&plan.id_maps.groups))
        }
    }
}

/// The container's host name: that of the process a path names, its own,
/// or the machine's for a container with no `uts` namespace, which only
/// linuxd shows (its processes are in none).
fn host_name(sys: &mut dyn System, input: &Input<'_>) -> Result<u32, String> {
    let plan = input.plan;
    match plan.namespaces.uts {
        Membership::Of(pid) => sys.namespace_of(pid, NamespaceKind::Host),
        Membership::New => sys.make_host_name(
            plan.hostname.as_deref().unwrap_or_default(),
            plan.domainname.as_deref().unwrap_or_default(),
        ),
        Membership::Maker => sys.make_host_name(input.machine_name, ""),
    }
}

/// Sets each of `settings` in `space`.
fn apply_settings(sys: &mut dyn System, space: u32, settings: &[Setting]) -> Result<(), String> {
    for setting in settings {
        sys.set_setting(space, setting.name, &setting.value)?;
    }
    Ok(())
}

/// The container's network space, if it has one: the space of the process
/// a path names, or one made for it, with a place on its segment (none
/// for a space on no segment, which has its `lo` alone), the plan's
/// settings and its ports published. A container on the person's
/// own network has none: its parameters are recorded and not set.
fn network_space(sys: &mut dyn System, input: &Input<'_>) -> Result<Option<u32>, String> {
    let plan = input.plan;
    match &plan.network {
        Network::Host => Ok(None),
        Network::Join(pid) => {
            let space = sys.namespace_of(*pid, NamespaceKind::Network)?;
            apply_settings(sys, space, &plan.sysctl)?;
            Ok(Some(space))
        }
        Network::Space { segment, publish } => {
            let space = sys.make_network_space()?;
            if let Some(segment) = segment {
                join_named(sys, space, segment, input.prefixes, &[], &[])?;
            }
            apply_settings(sys, space, &plan.sysctl)?;
            publish_ports(sys, space, publish)?;
            Ok(Some(space))
        }
    }
}

/// Publishes each of `ports` of `space`. A port that fails takes the ones
/// published before it back, so that the failure leaves the space as it
/// was.
///
/// # Errors
///
/// The first port that could not be published, with why.
pub fn publish_ports(sys: &mut dyn Spaces, space: u32, ports: &[Publish]) -> Result<(), String> {
    for (done, port) in ports.iter().enumerate() {
        if let Err(why) = sys.publish(space, port) {
            // The refusal of the port is the failure to report; one the
            // takings back meet is no news beside it.
            let _ = unpublish_ports(sys, space, &ports[..done]);
            return Err(why);
        }
    }
    Ok(())
}

/// Takes the publication of each of `ports` back, the last first, and
/// goes on past one that fails.
///
/// # Errors
///
/// The first that could not be taken back.
pub fn unpublish_ports(sys: &mut dyn Spaces, space: u32, ports: &[Publish]) -> Result<(), String> {
    let mut first = None;
    for port in ports.iter().rev() {
        if let Err(why) = sys.unpublish(space, port.protocol, port.host, port.address) {
            first.get_or_insert(why);
        }
    }
    first.map_or(Ok(()), Err)
}

/// `hull network connect`: the space in `space` of the container `id`
/// takes one more place, on the network `join` names, at the address it
/// gives or the next free host, as the first `ethN` it has no link of,
/// with the metric 100 and N.
///
/// # Errors
///
/// That the space is on the network already, in Podman's words, or has
/// all its places, or the step that failed.
pub fn connect(sys: &mut dyn System, space: u32, id: &str, join: &Join) -> Result<(), String> {
    let links = sys.places(space)?;
    let name = &join.network.name;
    if links.iter().any(|link| &link.segment == name) {
        return Err(format!(
            "container {id} is already connected to network {name}: network is already connected"
        ));
    }
    let number = places::free_number(&links).ok_or_else(|| {
        format!(
            "container {id} is on {} networks, which is as many as a network space takes",
            links.len()
        )
    })?;
    let prefixes = join.network.prefixes()?;
    let (v4, v6) = match join.ip {
        Some(IpAddr::V4(address)) => (Some(address), None),
        Some(IpAddr::V6(address)) => (None, Some(address)),
        None => (None, None),
    };
    let place = PlaceSpec {
        name: format!("eth{number}"),
        metric: FIRST_METRIC + number,
        v4,
        v6,
        ..PlaceSpec::default()
    };
    let segment = sys.open_segment(name, &prefixes)?;
    let joined = sys.join_place(space, segment, &place);
    sys.close(segment);
    joined.map(drop)
}

/// Gives `space` a place on the segment `name`, which the first member
/// makes with `prefixes`, at the addresses `v4` and `v6` or the next free
/// host where one is empty. The segment's capability is let go at once:
/// the place keeps the segment alive.
///
/// # Errors
///
/// The step that failed.
pub fn join_named(
    sys: &mut dyn Spaces,
    space: u32,
    name: &str,
    prefixes: &Prefixes,
    v4: &[u8],
    v6: &[u8],
) -> Result<(), String> {
    let segment = sys.open_segment(name, prefixes)?;
    let joined = sys.join_segment(space, segment, v4, v6);
    sys.close(segment);
    joined
}

/// The network space of the process a namespace's `path` names, as a
/// container runtime names it to join it (`/proc/PID/ns/net`); `own` is
/// the number of `/proc/self`'s process.
///
/// # Errors
///
/// Why the path is not one Hull can join, that it names another kind of
/// namespace, or why the kernel refuses the space.
pub fn open_network_space(sys: &mut dyn Spaces, path: &str, own: u64) -> Result<u32, String> {
    let (pid, link) = super::plan::namespace_link(path, own)?;
    if link != "net" {
        return Err(format!(
            "the path '{path}' is the process's '{link}' namespace, not its network's"
        ));
    }
    sys.namespace_of(pid, NamespaceKind::Network)
}

/// Whether `why`, a failure of [`open_network_space`], says that the
/// process has ended (no_such_process) or has no network space of its own
/// (invalid_argument), as `namespace_of` fails (radix-process(2)): a
/// failure is text, which the kernel's calls end with the status's name.
#[must_use]
pub fn network_space_is_gone(why: &str) -> bool {
    let status = why.rsplit(": ").next().unwrap_or(why);
    ["no_such_process", "invalid_argument"].iter().any(|name| {
        status.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })
}

/// `hull network disconnect`: the space in `space` of the container `id`
/// leaves the network `name`, and stays on the others.
///
/// # Errors
///
/// That the space is not on the network, in Podman's words, or the step
/// that failed.
pub fn disconnect(sys: &mut dyn System, space: u32, id: &str, name: &str) -> Result<(), String> {
    let links = sys.places(space)?;
    let link = links
        .iter()
        .find(|link| link.segment == name)
        .ok_or_else(|| format!("container {id} is not connected to network {name}"))?;
    sys.leave_place(space, link.index)
}

fn assemble(sys: &mut dyn System, input: &Input<'_>, domain: u32) -> Result<Built, String> {
    let plan = input.plan;
    let held = input.held;
    apply_limits(sys, domain, &plan.limits)?;
    // Without a cgroup namespace of its own, the domain shows its
    // maker's: the person's domain, which it was made below.
    if plan.namespaces.cgroup == Membership::Maker {
        sys.share_cgroup_namespace(domain, startup::SLOT_DOMAIN)?;
    }
    let numbers = number_space(sys, plan.namespaces.pid)?;
    let users = user_map(sys, plan)?;
    let host = host_name(sys, input)?;
    let space = network_space(sys, input)?;
    // Without the bypass right or control: the views act for the person.
    let base = sys.narrow(startup::SLOT_ROOT, GIVEN)?;
    // The container's view is made through the map, so that owners show as
    // the container's ids (ADR 0632).
    let mapped = sys.map_owners(base, users)?;
    // The container's `/dev/shm` is its own memory filesystem in an IPC
    // namespace of its own and in another process's: a mount of the mount
    // table, which that namespace does not change. Its capability has the
    // bypass right, which the keeper keeps and the view never gets.
    let ipc_namespace = namespace_file(sys, plan.namespaces.ipc, NamespaceKind::Ipc)?;
    let cgroup_namespace = namespace_file(sys, plan.namespaces.cgroup, NamespaceKind::Cgroup)?;
    let ipc = if plan.namespaces.ipc == Membership::Maker {
        sys.open(mapped, "/devices/shm", true, true)?
    } else {
        let size = plan.mounts.iter().rev().find_map(|mount| match mount.kind {
            MountKind::SharedMemory { size } => Some(size),
            _ => None,
        });
        sys.memory_filesystem(base, size.unwrap_or(0), domain)?
    };
    let endpoint = sys.make_endpoint()?;
    let fs_root = sys.serve_fuse(held.connection, users)?;
    let o = Objects {
        domain,
        numbers,
        users,
        host,
        space,
        base,
        mapped,
        ipc,
        ipc_namespace,
        cgroup_namespace,
        endpoint,
        fs_root,
    };
    let processes = sys.processes(domain)?;
    let daemon_root = sys.make_view(base)?;
    let sources = Sources {
        rootfs: None,
        person: base,
        by_parts: false,
        fs_root,
        memory: base,
        domain,
        ipc,
        processes,
    };
    attach_all(sys, daemon_root, input.linuxd_root, &sources, input.look)?;
    let daemon_root_given = sys.narrow(daemon_root, GIVEN)?;
    let daemon = Daemon {
        domain,
        numbers,
        users,
        host,
        endpoint,
        connection: held.connection,
        fs_root,
        root: daemon_root_given,
        program: held.linuxd,
        stdio: held.daemon_stdio,
        mounts_file: input.mounts_file.into(),
        oom_score_adj: input.plan.process.oom_score_adj.unwrap_or(0),
    };
    let linuxd = start_linuxd(sys, &daemon, false)?;
    let view = build_view(sys, input, &o, processes)?;
    let keeper = start_keeper(sys, input, &o, &daemon, view, linuxd)?;
    Ok(Built { keeper, linuxd: linuxd.number })
}

/// Where each kind of [`Source`] is opened from.
struct Sources {
    /// The container's root filesystem, open.
    rootfs: Option<u32>,
    /// The person's root.
    person: u32,
    /// Whether a path in it is opened a part at a time, following no link
    /// ([`layout::checked_binds`]).
    by_parts: bool,
    fs_root: u32,
    /// What memory filesystems act for.
    memory: u32,
    /// The container's domain, which they are charged to.
    domain: u32,
    ipc: u32,
    processes: u32,
}

/// Opens `path` from the folder `from`, each part from the folder before
/// it, so that a link at any part fails.
fn open_by_parts(
    sys: &mut dyn System,
    from: u32,
    path: &str,
    folder: bool,
    write: bool,
) -> Result<u32, String> {
    let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
    let mut at = None;
    for part in above.split('/').filter(|part| !part.is_empty()) {
        let next = sys.open(at.unwrap_or(from), part, true, write);
        if let Some(at) = at {
            sys.close(at);
        }
        at = Some(next.map_err(|why| format!("on the way to {path}: {why}"))?);
    }
    let opened = sys.open(at.unwrap_or(from), name, folder, write);
    if let Some(at) = at {
        sys.close(at);
    }
    opened.map_err(|why| format!("on the way to {path}: {why}"))
}

/// Opens the source of `attach`, a path of the person's: one within a
/// folder from that folder, opened first, as the kernel keeps a walk from
/// an opened folder in it, links and all.
fn open_persons(sys: &mut dyn System, from: &Sources, attach: &Attach) -> Result<u32, String> {
    let from_root = |sys: &mut dyn System, path: &str, folder| {
        if from.by_parts {
            open_by_parts(sys, from.person, path, folder, attach.write)
        } else {
            sys.open(from.person, path, folder, attach.write)
        }
    };
    match &attach.source {
        Source::Person(path) => from_root(sys, path, attach.folder),
        Source::Within { folder, path } => {
            let within = from_root(sys, folder, true)?;
            let opened = sys.open(within, path, attach.folder, attach.write);
            sys.close(within);
            opened.map_err(|why| format!("in {folder}: {why}"))
        }
        source => Err(format!("{}: {source:?} is no path of the person's", attach.at)),
    }
}

/// Attaches each of `attaches` to `view`, in order: a folder that goes
/// under the view's comes before the places beneath it. A person's folder
/// that is a view's own, as the root of a session's or a service's view is
/// (ADRs 0255 and 0646), is attached entry by entry ([`layout::entries`]),
/// as `look` lists it, but for the entries `attaches` has places for.
fn attach_all(
    sys: &mut dyn System,
    view: u32,
    attaches: &[Attach],
    from: &Sources,
    look: &dyn Look,
) -> Result<(), String> {
    for attach in attaches {
        let at = match attach.at.trim_start_matches('/') {
            "" => ".",
            at => at,
        };
        let rights = if attach.write { GIVEN } else { READ_ONLY };
        let opened = match &attach.source {
            Source::Link(target) => {
                sys.attach_link(view, at, target)?;
                continue;
            }
            Source::Rootfs(path) => {
                let rootfs = from.rootfs.ok_or("the root filesystem is not open")?;
                if path.is_empty() {
                    sys.narrow(rootfs, rights)?
                } else {
                    sys.open(rootfs, path, attach.folder, attach.write)?
                }
            }
            Source::Person(_) | Source::Within { .. } if attach.folder => {
                let opened = open_persons(sys, from, attach)?;
                let attached = sys.attach_folder(view, at, opened, attach.under);
                sys.close(opened);
                if !attached? {
                    let mut entries =
                        layout::entries(look, &attach.at, &attach.source, attach.write)?;
                    entries.retain(|entry| {
                        !attaches.iter().any(|place| Path::new(&place.at).starts_with(&entry.at))
                    });
                    attach_all(sys, view, &entries, from, look)?;
                }
                continue;
            }
            Source::Person(_) | Source::Within { .. } => open_persons(sys, from, attach)?,
            Source::Linuxd(path) => sys.open(from.fs_root, path, true, attach.write)?,
            Source::Memory { size } if attach.write => {
                sys.memory_filesystem(from.memory, *size, from.domain)?
            }
            Source::Memory { size } => {
                let memory = sys.memory_filesystem(from.memory, *size, from.domain)?;
                let narrowed = sys.narrow(memory, READ_ONLY);
                sys.close(memory);
                narrowed?
            }
            Source::Ipc => sys.narrow(from.ipc, rights)?,
            Source::Pts => sys.pts_instance(from.memory)?,
            // The domain gives its processes with the read right alone,
            // which no copy can be made of, and attaching takes no more.
            Source::Processes => {
                sys.attach(view, at, from.processes)?;
                continue;
            }
            Source::Names { folder, names } => {
                let opened = sys.open(from.person, folder, true, attach.write)?;
                let attached = sys.attach_names(view, at, opened, names);
                sys.close(opened);
                attached?;
                continue;
            }
        };
        let attached = if attach.under {
            sys.attach_under(view, at, opened)
        } else {
            sys.attach(view, at, opened)
        };
        sys.close(opened);
        attached?;
    }
    Ok(())
}

/// Makes the container's view and attaches each place of the layout: the
/// view without control.
fn build_view(
    sys: &mut dyn System,
    input: &Input<'_>,
    o: &Objects,
    processes: u32,
) -> Result<u32, String> {
    // Made through the map: a walk from the view acts through its root's
    // name, so every call by path in the container shows owners through
    // the map and passes the mapped gate (ADR 0632), as a place attached
    // keeps no capability's map of its own.
    // Without a mount namespace of its own, its maker's.
    let view = if input.plan.namespaces.mount.is_new() {
        sys.make_view(o.mapped)?
    } else {
        sys.make_view_shared(o.mapped)?
    };
    // What the view is given is opened as this process, not through the
    // map: the kernel would check it as the container too, and a person who
    // keeps their own id (ADR 1153) is not its root, whose files Podman
    // binds for it; nor may root's container search a private folder that
    // root binds a part of. A place acts for the view's name once it is
    // attached, whatever it was opened through.
    let rootfs = sys.open(startup::SLOT_ROOT, input.rootfs, true, !input.plan.root_read_only)?;
    let sources = Sources {
        rootfs: Some(rootfs),
        person: startup::SLOT_ROOT,
        by_parts: layout::checked_binds(input.plan).is_some(),
        fs_root: o.fs_root,
        memory: o.base,
        domain: o.domain,
        ipc: o.ipc,
        processes,
    };
    let attached = attach_all(sys, view, &input.layout.attaches, &sources, input.look);
    sys.close(rootfs);
    attached?;
    // Without control: nothing more is attached to it.
    let given = sys.narrow(view, GIVEN)?;
    sys.close(view);
    Ok(given)
}

/// Starts the keeper, a process of this one's in the person's domain,
/// with every object the container needs for its life: it makes process
/// 1, which `create` asks it for, and starts it for `start`, makes and
/// starts the processes of `exec`, starts linuxd again if it ends, and
/// stops the domain once process 1 has ended. Its machine number.
fn start_keeper(
    sys: &mut dyn System,
    input: &Input<'_>,
    o: &Objects,
    daemon: &Daemon,
    view: u32,
    linuxd: Linuxd,
) -> Result<u64, String> {
    let child = sys.create_process()?;
    let held = input.held;
    let fd = |n: u32| startup::SLOT_FD_BASE + n;
    let mut shares = vec![
        (o.base, startup::SLOT_ROOT, Rights::ALL),
        (startup::SLOT_RANDOM, startup::SLOT_RANDOM, Rights::ALL),
        (startup::SLOT_LOG, startup::SLOT_LOG, Rights::ALL),
        (o.domain, startup::SLOT_DOMAIN, Rights::ALL),
        (o.numbers, startup::SLOT_NUMBERS, Rights::ALL),
        (o.users, startup::SLOT_USERS, Rights::ALL),
        (o.host, startup::SLOT_HOST, Rights::ALL),
        (o.endpoint, KEEPER_ENDPOINT, Rights::ALL),
        (held.connection, fd(KEEPER_CONNECTION), Rights::ALL),
        (o.fs_root, fd(KEEPER_FS_ROOT), Rights::ALL),
        (view, fd(KEEPER_VIEW), Rights::ALL),
        (daemon.root, fd(KEEPER_LINUXD_ROOT), Rights::ALL),
        (held.linuxd, fd(KEEPER_LINUXD), Rights::ALL),
        (linuxd.control, fd(KEEPER_CONTROL), Rights::ALL),
    ];
    if let Some(space) = o.space {
        shares.push((space, KEEPER_SPACE, Rights::ALL));
    }
    if let Some(file) = o.ipc_namespace {
        shares.push((file, fd(KEEPER_IPC), Rights::ALL));
    }
    if input.plan.namespaces.ipc == Membership::New {
        shares.push((o.ipc, fd(KEEPER_SHM), Rights::ALL));
    }
    if let Some(file) = o.cgroup_namespace {
        shares.push((file, fd(KEEPER_CGROUP), Rights::ALL));
    }
    for (n, &slot) in (0..).zip(&held.daemon_stdio) {
        shares.push((slot, fd(n), Rights::ALL));
    }
    for (from, to, rights) in shares {
        sys.share(child, from, to, rights)?;
    }
    // What it passes on to the processes `exec` starts, as process 1 has,
    // when the container is on the person's network; and what it opens
    // segments through for `hull network connect`, when it is not.
    sys.give_network(child)?;
    sys.give_jit(child)?;
    let args = keeper_args(input.root, input.id, linuxd.number, &daemon.mounts_file);
    let args: Vec<&[u8]> = args.iter().map(String::as_bytes).collect();
    let env = ["PATH=/system/commands".to_string()];
    let block = crate::signin::exec_block_in(b"/", HULL.as_bytes(), &args, &env);
    sys.exec(child, held.hull, &block, None)?;
    let number = sys.number(child)?;
    sys.close(child);
    Ok(number)
}

/// The keeper's command line: `hull --root ROOT keeper --linuxd N
/// --mounts FILE ID`.
#[must_use]
pub fn keeper_args(root: &str, id: &str, linuxd: u64, mounts: &str) -> Vec<String> {
    ["hull", "--root", root, "keeper", "--linuxd", &linuxd.to_string(), "--mounts", mounts, id]
        .map(String::from)
        .to_vec()
}

/// The paths a program named `program` is looked for at, in order, as
/// Go's `exec.LookPath` looks for it in `env`'s `PATH`, runc's default
/// without one: a name with a slash is its own path, against `cwd`.
#[must_use]
pub fn candidates(program: &str, env: &[String], cwd: &str) -> Vec<String> {
    let absolute = |path: &str| {
        if path.starts_with('/') { clean(path) } else { clean(&format!("{cwd}/{path}")) }
    };
    if program.contains('/') {
        return vec![absolute(program)];
    }
    let path =
        env.iter().rev().find_map(|entry| entry.strip_prefix("PATH=")).unwrap_or(DEFAULT_PATH);
    path.split(':')
        .map(|dir| if dir.is_empty() { "." } else { dir })
        .map(|dir| absolute(&format!("{dir}/{program}")))
        .collect()
}

/// What `start` and `exec` say when the program is nowhere, as runc says
/// it, which Podman reads to exit with 127.
#[must_use]
pub fn not_found(program: &str) -> String {
    if program.contains('/') {
        format!("exec: \"{program}\": stat {program}: no such file or directory")
    } else {
        format!("exec: \"{program}\": executable file not found in $PATH")
    }
}

/// What a program to start in a container is: its arguments, its
/// environment, its folder and its file mode mask.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Program {
    pub args: Vec<String>,
    pub env: Vec<String>,
    pub cwd: String,
    pub umask: u32,
}

/// Looks for `program`'s first argument in the view and execs it in
/// `child`, which has not run, trying each path [`candidates`] gives. A
/// search in `PATH` goes on past what is no program or may not be run by
/// `child`, as Go's `LookPath`, which runc searches with.
///
/// # Errors
///
/// [`not_found`]'s words if no path has a file, or the exec's failure.
pub fn exec_in_view(
    sys: &mut dyn System,
    view: u32,
    child: u32,
    program: &Program,
) -> Result<(), String> {
    let name = program.args.first().ok_or("the process has no program")?;
    for path in candidates(name, &program.env, &program.cwd) {
        let file = match sys.open_program(view, &path) {
            Ok(Some(file)) => file,
            Ok(None) => continue,
            Err(_) if !name.contains('/') => continue,
            Err(why) => return Err(format!("exec: \"{name}\": {why}")),
        };
        let args: Vec<&[u8]> = program.args.iter().map(String::as_bytes).collect();
        let block = crate::signin::exec_block_in(
            program.cwd.as_bytes(),
            path.as_bytes(),
            &args,
            &program.env,
        );
        let started = sys.exec(child, file, &block, Some(program.umask));
        sys.close(file);
        match started {
            Err(not_run) if not_run.denied && !name.contains('/') => {}
            done => return done.map_err(|NotRun { why, .. }| format!("exec: \"{name}\": {why}")),
        }
    }
    Err(not_found(name))
}

/// What the keeper puts each process of a container in, process 1 and
/// those of `exec`, as it holds them: the domain, the view, the number
/// space, user map, host name, network space and the files of the IPC and
/// cgroup namespaces it joined by path, and linuxd's endpoint.
#[derive(Debug, Clone, Copy)]
pub struct Joined {
    pub domain: u32,
    pub view: u32,
    pub numbers: u32,
    pub users: u32,
    /// The host name, for a container with a `uts` namespace.
    pub host: Option<u32>,
    /// The network space, for a container with a `network` namespace; the
    /// person's own network is given to a container without one.
    pub network: Option<u32>,
    /// The file of the IPC namespace of the process a path names, for a
    /// container that joined one: a process of its own has the IPC
    /// namespace its maker's, or one `unshare` makes.
    pub ipc: Option<u32>,
    /// The file of the cgroup namespace of the process a path names.
    pub cgroup: Option<u32>,
    pub endpoint: u32,
}

/// A process [`make_process`] made: its slot, which holds it, its number
/// in the container's number space and its machine number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    pub slot: u32,
    pub local: u64,
    pub machine: u64,
}

/// Makes `process` in a container, as the keeper makes process 1 and
/// each process of `exec`: a process in the container's domain, joined to
/// its spaces, set up, with the view as its root, linuxd's endpoint, and
/// `descriptors` as its own, not run. One with a terminal leads a session
/// of its own there once it runs, as runc's does, so that Ctrl+C and a new
/// window size reach what runs in it and a shell has job control (ADR
/// 1158); one without stays in the caller's. It belongs to the caller and ends
/// with it (radix-process(2)). A process that cannot be made goes with
/// its capability.
///
/// # Errors
///
/// The step that failed.
pub fn make_process(
    sys: &mut dyn System,
    joined: &Joined,
    process: &ProcessPlan,
    filter: Option<&Filter>,
    descriptors: &[(u32, u32)],
) -> Result<Made, String> {
    let slot = sys.create_process_in(joined.domain)?;
    match set_up(sys, slot, joined, process, filter, descriptors) {
        Ok((local, machine)) => Ok(Made { slot, local, machine }),
        Err(why) => {
            sys.close(slot);
            Err(why)
        }
    }
}

/// [`make_process`]'s steps from the joins on, in `child`: its numbers.
fn set_up(
    sys: &mut dyn System,
    child: u32,
    joined: &Joined,
    process: &ProcessPlan,
    filter: Option<&Filter>,
    descriptors: &[(u32, u32)],
) -> Result<(u64, u64), String> {
    sys.join(child, joined.numbers)?;
    join_spaces(sys, child, joined)?;
    prepare(sys, child, process, filter)?;
    if process.terminal
        && let Some(&(terminal, _)) = descriptors.iter().find(|&&(_, number)| number == 0)
    {
        sys.join(child, terminal)?;
    }
    give_objects(sys, child, joined, descriptors)?;
    // Read before the exec, while the process cannot have ended.
    let machine = sys.number(child)?;
    let local = sys.local_number(joined.numbers, machine)?;
    Ok((local, machine))
}

/// Puts `child` in the container's spaces but its number space.
fn join_spaces(sys: &mut dyn System, child: u32, joined: &Joined) -> Result<(), String> {
    sys.join(child, joined.users)?;
    if let Some(host) = joined.host {
        sys.join(child, host)?;
    }
    for file in [joined.ipc, joined.cgroup].into_iter().flatten() {
        sys.join(child, file)?;
    }
    if let Some(space) = joined.network {
        // Without the control right, as Linux's CAP_NET_ADMIN is not had
        // by holding the namespace: linuxd gives each caller what its
        // capabilities allow.
        let given = sys.narrow(space, SPACE_GIVEN)?;
        let joined = sys.join(child, given);
        sys.close(given);
        joined?;
    }
    Ok(())
}

/// Gives `child` what every process of the container has: the view as its
/// root, linuxd's endpoint, the network and the JIT capability, and
/// `descriptors`, the keeper's slots and the numbers they become.
fn give_objects(
    sys: &mut dyn System,
    child: u32,
    joined: &Joined,
    descriptors: &[(u32, u32)],
) -> Result<(), String> {
    let mut shares = vec![
        (joined.view, startup::SLOT_ROOT, Rights::ALL),
        (startup::SLOT_RANDOM, startup::SLOT_RANDOM, Rights::ALL),
        (startup::SLOT_LOG, startup::SLOT_LOG, Rights::ALL),
        (joined.endpoint, startup::SLOT_LINUX, PROGRAM_ENDPOINT),
    ];
    let fd = |n: u32| startup::SLOT_FD_BASE + n;
    shares.extend(descriptors.iter().map(|&(from, n)| (from, fd(n), Rights::ALL)));
    for (from, to, rights) in shares {
        sys.share(child, from, to, rights)?;
    }
    if joined.network.is_none() {
        sys.give_network(child)?;
    }
    sys.give_jit(child)
}

/// Sets up `child`, which a restore made in the container's domain, as
/// [`make_process`] sets up a process, but for what its record gives it
/// (radix-process(2)'s `restore`): its number, at which it joins the
/// number space, its seccomp filters, and its descriptors, which the
/// restore gives it after. It gets `process`'s credentials and limits and
/// memory.jit first, as the record's must lie within them: the kernel
/// takes no capability outside the bounding set the process has, no
/// limit above the one it started with, and memory.jit only for a process
/// that has it.
///
/// # Errors
///
/// The step that failed.
pub fn restore_base(
    sys: &mut dyn System,
    child: u32,
    joined: &Joined,
    process: &ProcessPlan,
) -> Result<(), String> {
    join_spaces(sys, child, joined)?;
    set_bounds(sys, child, process)?;
    give_objects(sys, child, joined, &[])
}

/// Starts `process` in a running container, as the keeper does for
/// `exec`: [`make_process`]'s process, which runs its program, looked for
/// in the view. It is the caller's child, to be waited for, and the
/// caller keeps no capability to it. Its number in the container's number
/// space, then its machine number. A process that fails to start goes
/// with its capability.
///
/// # Errors
///
/// The step that failed; [`not_found`]'s words for a missing program.
pub fn exec_process(
    sys: &mut dyn System,
    joined: &Joined,
    process: &ProcessPlan,
    filter: Option<&Filter>,
    descriptors: &[(u32, u32)],
) -> Result<(u64, u64), String> {
    let made = make_process(sys, joined, process, filter, descriptors)?;
    let started = exec_in_view(sys, joined.view, made.slot, &program_of(process));
    sys.close(made.slot);
    started.map(|()| (made.local, made.machine))
}

/// What `start` and `exec` run of a process.
#[must_use]
pub fn program_of(process: &ProcessPlan) -> Program {
    Program {
        args: process.args.clone(),
        env: process.env.clone(),
        cwd: process.cwd.clone(),
        umask: process.user.umask.unwrap_or(DEFAULT_UMASK),
    }
}

#[cfg(test)]
pub(crate) mod tests;
