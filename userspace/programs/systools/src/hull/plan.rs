// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `hull create` builds from `config.json` (ADR 0635): a [`Plan`]
//! that holds each value the assembly code needs in the form it needs it,
//! and a refusal, in words a person can act on, for each field Hull cannot
//! honor.
//!
//! `config.json` is runtime-spec 1.3.0. An `ociVersion` from 1.0.0 to
//! 1.3.x is accepted. A field the specification defines and Hull cannot
//! honor is refused by name, so that a container never starts with less
//! than its file asked for; a field Hull can only take and ignore (the
//! root filesystem's propagation, memory's swap) is accepted and leaves a
//! line in [`Plan::notes`] for the log. The tables below
//! ([`NAMESPACES`], [`MOUNT_OPTIONS`], [`CAPABILITIES`]) are what the
//! checks read and what `hull features` lists, so the two cannot differ.
//!
//! Nothing here touches the system: the person's own ids come in as an
//! argument, and a path stays text. When a container is refused, the
//! message starts `config.json:` and names the field as the file spells
//! it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use radix_abi::resource_domain::{NO_LIMIT, NO_QUOTA, PERIOD_DEFAULT_NS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{
    Capabilities, Config, Cpu, Device, DeviceRule, Hooks, IdMapping, Linux, Memory, Mount, Process,
    Resources, Rlimit, Root, User,
};
use super::cpuset::Requested;
use crate::util::parse_size;

/// The namespace types a `config.json` may name, in the order `hull
/// features` lists them. `time` is refused by name, since the kernel has
/// one clock.
pub const NAMESPACES: [&str; 7] = ["cgroup", "ipc", "mount", "network", "pid", "user", "uts"];

/// The mount option strings Hull recognizes on a bind mount, as the
/// specification lists them. Hull acts on `ro` and `rro`; the rest are
/// accepted so that a file written for runc is not refused for them.
/// `idmap` and `ridmap` are left out: Hull cannot map the ids of a mount.
/// So are [`UNKEPT_OPTIONS`].
pub const MOUNT_OPTIONS: [&str; 52] = [
    "async",
    "atime",
    "bind",
    "defaults",
    "dev",
    "diratime",
    "dirsync",
    "exec",
    "iversion",
    "lazytime",
    "loud",
    "mand",
    "noatime",
    "nodiratime",
    "noiversion",
    "nolazytime",
    "nomand",
    "norelatime",
    "nostrictatime",
    "private",
    "ratime",
    "rbind",
    "rdev",
    "rdiratime",
    "relatime",
    "remount",
    "rexec",
    "rnoatime",
    "rnodiratime",
    "rnorelatime",
    "rnostrictatime",
    "ro",
    "rprivate",
    "rrelatime",
    "rro",
    "rrw",
    "rshared",
    "rslave",
    "rstrictatime",
    "rsuid",
    "rsymfollow",
    "runbindable",
    "rw",
    "shared",
    "silent",
    "slave",
    "strictatime",
    "suid",
    "symfollow",
    "sync",
    "tmpcopyup",
    "unbindable",
];

/// The mount options that limit what the files of a mount may do, which no
/// place in a view can. A mount that asks for one is made with a note, not
/// refused: Podman gives them to every bind.
const UNKEPT_OPTIONS: [&str; 8] =
    ["nodev", "noexec", "nosuid", "nosymfollow", "rnodev", "rnoexec", "rnosuid", "rnosymfollow"];

/// The capabilities of capabilities(7) up to `CAP_CHECKPOINT_RESTORE`, in
/// their numbers' order. A name outside the list is dropped with a note,
/// as the specification asks: a runtime should not fail for a capability
/// it cannot grant.
pub const CAPABILITIES: [&str; 41] = [
    "CAP_CHOWN",
    "CAP_DAC_OVERRIDE",
    "CAP_DAC_READ_SEARCH",
    "CAP_FOWNER",
    "CAP_FSETID",
    "CAP_KILL",
    "CAP_SETGID",
    "CAP_SETUID",
    "CAP_SETPCAP",
    "CAP_LINUX_IMMUTABLE",
    "CAP_NET_BIND_SERVICE",
    "CAP_NET_BROADCAST",
    "CAP_NET_ADMIN",
    "CAP_NET_RAW",
    "CAP_IPC_LOCK",
    "CAP_IPC_OWNER",
    "CAP_SYS_MODULE",
    "CAP_SYS_RAWIO",
    "CAP_SYS_CHROOT",
    "CAP_SYS_PTRACE",
    "CAP_SYS_PACCT",
    "CAP_SYS_ADMIN",
    "CAP_SYS_BOOT",
    "CAP_SYS_NICE",
    "CAP_SYS_RESOURCE",
    "CAP_SYS_TIME",
    "CAP_SYS_TTY_CONFIG",
    "CAP_MKNOD",
    "CAP_LEASE",
    "CAP_AUDIT_WRITE",
    "CAP_AUDIT_CONTROL",
    "CAP_SETFCAP",
    "CAP_MAC_OVERRIDE",
    "CAP_MAC_ADMIN",
    "CAP_SYSLOG",
    "CAP_WAKE_ALARM",
    "CAP_BLOCK_SUSPEND",
    "CAP_AUDIT_READ",
    "CAP_PERFMON",
    "CAP_BPF",
    "CAP_CHECKPOINT_RESTORE",
];

/// The names `process.rlimits` may use, those of getrlimit(2).
const RLIMITS: [&str; 16] = [
    "RLIMIT_AS",
    "RLIMIT_CORE",
    "RLIMIT_CPU",
    "RLIMIT_DATA",
    "RLIMIT_FSIZE",
    "RLIMIT_LOCKS",
    "RLIMIT_MEMLOCK",
    "RLIMIT_MSGQUEUE",
    "RLIMIT_NICE",
    "RLIMIT_NOFILE",
    "RLIMIT_NPROC",
    "RLIMIT_RSS",
    "RLIMIT_RTPRIO",
    "RLIMIT_RTTIME",
    "RLIMIT_SIGPENDING",
    "RLIMIT_STACK",
];

/// The values of `linux.rootfsPropagation`, as mount(2) names them.
const PROPAGATIONS: [&str; 8] =
    ["shared", "slave", "private", "unbindable", "rshared", "rslave", "rprivate", "runbindable"];

/// The devices every container has, whatever `linux.devices` says.
pub const DEFAULT_DEVICES: [&str; 7] = ["null", "zero", "full", "random", "urandom", "tty", "ptmx"];

/// The size of a page, which memory limits are counted in.
const PAGE_SIZE: u64 = 4096;

/// The `linux.sysctl` keys Hull takes, each with the name of the setting
/// of a network space that holds it (`network_space`'s `setting`): the
/// four a space has. `net.ipv4.ping_group_range` is the one Podman sets by
/// default.
pub const SYSCTLS: [(&str, &str); 4] = [
    ("net.ipv4.ip_forward", "ip_forward"),
    ("net.ipv4.ip_local_port_range", "ip_local_port_range"),
    ("net.ipv4.ip_unprivileged_port_start", "ip_unprivileged_port_start"),
    (PING_GROUP_RANGE, "ping_group_range"),
];

/// The key whose value a container on the person's own network takes and
/// only records, as the person's network is not Hull's to set parameters
/// of.
const PING_GROUP_RANGE: &str = "net.ipv4.ping_group_range";

/// The annotation that names the segment a container's network space
/// joins, as Podman sets it for a network it made.
pub const NETWORK_ANNOTATION: &str = "org.dukovo.hull.network";

/// The annotation that lists the ports to publish, `HOST:CONTAINER/PROTO`
/// separated by commas, with the protocol `tcp` if left out.
pub const PORTS_ANNOTATION: &str = "org.dukovo.hull.ports";

/// The segment a container's space joins when its annotations name none.
pub const DEFAULT_SEGMENT: &str = "default";

/// The value of [`NETWORK_ANNOTATION`] for a container on no segment, as
/// Docker and Podman name such a network. It is no name a segment can have.
pub const NO_SEGMENT: &str = "none";

/// The types of namespace a path can name for a container to join: the
/// ones a process joins through `process join`, by a capability or, for
/// `cgroup` and `ipc`, by the file `namespace_of` gives. A `mount`
/// namespace is left out: Hull builds a container's root in the mount
/// namespace it has, and cannot do that inside another process's.
pub const JOINABLE: [&str; 6] = ["cgroup", "ipc", "network", "pid", "user", "uts"];

/// The person's own numbers, which a container with no user namespace
/// acts as, under the numbers its `config.json` gives the process, and the
/// number of the process that plans, which `/proc/self` in a namespace's
/// path names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ids {
    /// The person's user number.
    pub uid: u32,
    /// The person's group number.
    pub gid: u32,
    /// The planning process's own number, as the person's numbers read it.
    pub pid: u64,
}

/// Why a `config.json` is refused, in words for the person who wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// A field Hull cannot honor, with the reason a person can act on.
fn unsupported<T>(field: &str, why: &str) -> Result<T, ConfigError> {
    Err(ConfigError(format!("config.json: '{field}' is set, and Hull cannot honor it: {why}.")))
}

/// A field whose value is wrong, whatever the runtime.
fn invalid<T>(field: &str, problem: &str) -> Result<T, ConfigError> {
    Err(ConfigError(format!("config.json: '{field}' {problem}.")))
}

/// The fields of `linux.resources.cpu` Hull honors, which `hull features`
/// lists; `realtimeRuntime` and `realtimePeriod` are refused.
pub const CPU_FIELDS: [&str; 7] = ["shares", "quota", "period", "burst", "cpus", "mems", "idle"];

/// [`Limits::threads`] for no limit, which `pids.limit` cannot name as a
/// number.
pub const NO_THREADS: u64 = u64::MAX;

/// The limits of the container's resource domain. A field that is `None`
/// was not given: `create` leaves the domain the kernel's default, no
/// limit, and `update` what it has.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The domain's CPU weight, 1 to 10,000, from `cpu.shares`.
    pub cpu_weight: Option<u32>,
    /// The memory limit in pages, from `memory.limit`, [`NO_LIMIT`] to
    /// take it away.
    pub memory_pages: Option<u64>,
    /// The most threads, from `pids.limit`, [`NO_THREADS`] to take the
    /// limit away.
    pub threads: Option<u64>,
    /// The CPU time cap, idle class and CPU and node sets.
    pub cpu: CpuLimits,
    /// The disk's weight and rates.
    pub io: IoLimits,
}

/// What `linux.resources.cpu` asks of the domain besides its weight
/// (ADR 0940, ADR 0942). A field that is `None` is left as the domain has
/// it: `update` changes only what it is given.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CpuLimits {
    /// The nanoseconds of CPU time in a period, [`NO_QUOTA`] to take the
    /// cap away, from `quota`.
    pub quota_ns: Option<u64>,
    /// The period in nanoseconds, from `period`.
    pub period_ns: Option<u64>,
    /// The nanoseconds of a period's unused quota kept for later periods,
    /// from `burst`.
    pub burst_ns: Option<u64>,
    /// Whether the domain shares the CPUs as the idle class does, from
    /// `idle`.
    pub idle: Option<bool>,
    /// The CPUs the domain runs on, from `cpus`.
    pub cpus: Option<Requested>,
    /// The memory nodes it takes memory from, from `mems`.
    pub mems: Option<Requested>,
}

/// A domain's CPU time cap as `resource_domain set_cpu` takes it, whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuCap {
    /// Nanoseconds a period, [`NO_QUOTA`] for no cap.
    pub quota_ns: u64,
    /// The period in nanoseconds.
    pub period_ns: u64,
    /// The unused nanoseconds of a period kept for later periods.
    pub burst_ns: u64,
    /// Whether the domain is in the idle class.
    pub idle: bool,
}

impl Default for CpuCap {
    /// The cap of a domain nothing was set on: none, in periods of 100 ms.
    fn default() -> CpuCap {
        CpuCap { quota_ns: NO_QUOTA, period_ns: PERIOD_DEFAULT_NS, burst_ns: 0, idle: false }
    }
}

impl CpuLimits {
    /// Whether these limits give any field of the cap.
    #[must_use]
    pub fn gives_cap(&self) -> bool {
        self.quota_ns.is_some()
            || self.period_ns.is_some()
            || self.burst_ns.is_some()
            || self.idle.is_some()
    }

    /// The cap to set on a domain that has `current`: what these limits
    /// give over it. The kernel takes the cap's four fields together, and
    /// a runtime that sets the quota and the idle class in two calls
    /// expects each to leave the other alone.
    #[must_use]
    pub fn cap_over(&self, current: CpuCap) -> CpuCap {
        CpuCap {
            quota_ns: self.quota_ns.unwrap_or(current.quota_ns),
            period_ns: self.period_ns.unwrap_or(current.period_ns),
            burst_ns: self.burst_ns.unwrap_or(current.burst_ns),
            idle: self.idle.unwrap_or(current.idle),
        }
    }
}

/// The domain's disk limits, each summed over the devices a file names:
/// a domain has one weight and one rate of each kind, not one per device.
/// A rate of 0 is none, as runc reads it, and one that is `None` was not
/// given.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IoLimits {
    /// The weight, 1 to 10,000, from `blockIO.weight`.
    pub weight: Option<u32>,
    /// Bytes a second read, from `throttleReadBpsDevice`.
    pub read_bytes: Option<u64>,
    /// Bytes a second written, from `throttleWriteBpsDevice`.
    pub write_bytes: Option<u64>,
    /// Reads a second, from `throttleReadIOPSDevice`.
    pub read_ios: Option<u64>,
    /// Writes a second, from `throttleWriteIOPSDevice`.
    pub write_ios: Option<u64>,
}

/// One range of a user or group map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdRange {
    /// The first number inside the container.
    pub inside: u32,
    /// The first number outside it, the person's side.
    pub outside: u32,
    /// How many numbers the range holds.
    pub size: u32,
}

/// The user and group maps of the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdMaps {
    /// The user map.
    pub users: Vec<IdRange>,
    /// The group map.
    pub groups: Vec<IdRange>,
    /// Whether the file asked for a user namespace. Without one, the
    /// process's user and group stand for the person's own and each of
    /// its other groups for the overflow group, 65534, one entry each. A
    /// namespace joined by its path has a map of its own, and the lists
    /// are empty.
    pub namespace: bool,
}

/// How a container has the namespace of one type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    /// The type is left out of `linux.namespaces`: the container shares
    /// its maker's, as the specification says.
    Maker,
    /// The type is named without a path: a namespace of its own.
    New,
    /// The type is named with `/proc/PID/ns/NAME`: the namespace of that
    /// process, as the person's numbers number it.
    Of(u64),
}

impl Membership {
    /// Whether the container has a namespace of its own, made for it.
    #[must_use]
    pub fn is_new(self) -> bool {
        self == Membership::New
    }
}

/// Which namespaces the container has, other than the network's, which
/// [`Network`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Namespaces {
    /// Process numbers.
    pub pid: Membership,
    /// System V IPC and the message queue filesystem.
    pub ipc: Membership,
    /// A host name and domain name.
    pub uts: Membership,
    /// A mount table: the view.
    pub mount: Membership,
    /// A view of the cgroup hierarchy rooted at its domain.
    pub cgroup: Membership,
    /// A user map.
    pub user: Membership,
}

/// What a published port carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// TCP's.
    Tcp,
    /// UDP's.
    Udp,
}

impl Protocol {
    /// The protocol as `HOST:CONTAINER/PROTO` writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        }
    }
}

/// One port the machine's `host` port is published to: what comes to the
/// machine's port goes to the container's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publish {
    /// The machine's port.
    pub host: u16,
    /// The container's port.
    pub container: u16,
    /// What it carries.
    pub protocol: Protocol,
    /// The machine's address it is published on, `hull network publish`
    /// with one; all of them if none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<std::net::IpAddr>,
}

/// The container's network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Network {
    /// No `network` namespace: the person's own network.
    Host,
    /// A `network` namespace without a path: a network space of its own,
    /// with a place on the named segment and the ports published.
    Space {
        /// The segment's name, or `None` for a space with its `lo` alone
        /// that `hull network connect` can put on a segment later.
        segment: Option<String>,
        /// The ports to publish.
        publish: Vec<Publish>,
    },
    /// A `network` namespace with the path `/proc/PID/ns/net`: the space
    /// of that process.
    Join(u64),
}

/// One kernel parameter of the container's network, as `linux.sysctl`
/// gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// The setting's name in a network space (`ip_forward`).
    pub name: &'static str,
    /// Its value, as the kernel's file shows it.
    pub value: String,
}

/// The kind of a mount, as the view makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MountKind {
    /// `/proc`, from the container's linuxd.
    Proc,
    /// `/sys`, from the container's linuxd.
    Sysfs,
    /// A memory filesystem.
    Tmpfs {
        /// The bytes it holds at most (`size=`), 0 for no limit but the
        /// container's own.
        size: u64,
    },
    /// Pseudo-terminals.
    Devpts,
    /// POSIX message queues.
    Mqueue,
    /// The domain as cgroup v2 shows it, from the container's linuxd.
    Cgroup2,
    /// `/dev/shm`, which is the IPC filesystem of the container.
    SharedMemory {
        /// The bytes its files hold at most, as a [`MountKind::Tmpfs`]'s:
        /// `--shm-size`.
        size: u64,
    },
    /// A folder or file the person can reach, attached again.
    Bind {
        /// The path as the file spells it, absolute or relative to the
        /// bundle.
        source: String,
        /// `rbind`: what is mounted under the source comes too.
        recursive: bool,
        /// `ro` or `rro`: the right to write is dropped.
        read_only: bool,
    },
}

/// One of `mounts`, classified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountPlan {
    /// Where it goes in the container, absolute and cleaned.
    pub destination: String,
    /// What it is.
    pub kind: MountKind,
    /// The options as the file lists them.
    pub options: Vec<String>,
    /// The source as the file gives it, or its type where it gives none:
    /// what `/proc/mounts` shows as the mount's device, as Linux shows
    /// `shm` for runc's `/dev/shm`.
    pub source: String,
}

/// The kind of a device node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    /// `c` or `u`.
    Character,
    /// `b`.
    Block,
    /// `p`.
    Fifo,
}

/// One of `linux.devices`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevicePlan {
    /// Where it goes in the container, absolute and cleaned.
    pub path: String,
    /// The kind of node.
    pub kind: DeviceKind,
    /// The device's major number; 0 for a fifo.
    pub major: u32,
    /// The device's minor number; 0 for a fifo.
    pub minor: u32,
    /// The mode, if the file gives one.
    pub mode: Option<u32>,
    /// The owner inside the container, if the file gives one.
    pub uid: Option<u32>,
    /// The group inside the container, if the file gives one.
    pub gid: Option<u32>,
    /// Whether the container may write to it, as well as read it.
    pub write: bool,
}

/// `process`, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessPlan {
    /// Whether a terminal is attached as the process's 0, 1 and 2.
    pub terminal: bool,
    /// The program and its arguments; the program is not empty.
    pub args: Vec<String>,
    /// The environment, each entry `NAME=value`.
    pub env: Vec<String>,
    /// The working directory, absolute.
    pub cwd: String,
    /// The user, group, other groups and umask.
    pub user: User,
    /// The capability sets; `None` leaves them as they are.
    pub capabilities: Option<Capabilities>,
    /// The resource limits, each type once.
    pub rlimits: Vec<Rlimit>,
    /// Whether the process may never gain privileges.
    pub no_new_privileges: bool,
    /// The out-of-memory score, kept and shown: the kernel's policy is by
    /// domain.
    pub oom_score_adj: Option<i32>,
}

impl ProcessPlan {
    /// The process as `config.json`'s `process` holds it, which
    /// [`process_from`] reads back: what `exec` sends the keeper.
    #[must_use]
    pub fn process(&self) -> Process {
        Process {
            terminal: self.terminal,
            user: self.user.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            cwd: self.cwd.clone(),
            capabilities: self.capabilities.clone(),
            rlimits: self.rlimits.clone(),
            no_new_privileges: self.no_new_privileges,
            oom_score_adj: self.oom_score_adj,
            ..Process::default()
        }
    }
}

/// Everything `hull create` builds a container from.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The `ociVersion` of the file.
    pub oci_version: String,
    /// The root filesystem's path, absolute or relative to the bundle.
    pub root: String,
    /// Whether the root filesystem is read-only.
    pub root_read_only: bool,
    /// The host name, if the file gives one.
    pub hostname: Option<String>,
    /// The domain name, if the file gives one.
    pub domainname: Option<String>,
    /// The domain's limits.
    pub limits: Limits,
    /// The user and group maps.
    pub id_maps: IdMaps,
    /// The namespaces the container has, other than the network's.
    pub namespaces: Namespaces,
    /// The container's network.
    pub network: Network,
    /// The mounts, in the order the file lists them.
    pub mounts: Vec<MountPlan>,
    /// The devices beyond [`DEFAULT_DEVICES`].
    pub devices: Vec<DevicePlan>,
    /// The paths an empty file or folder is attached over.
    pub masked_paths: Vec<String>,
    /// The paths attached again without the right to write.
    pub readonly_paths: Vec<String>,
    /// The process that runs as process 1.
    pub process: ProcessPlan,
    /// `linux.sysctl`, the parameters of the network, by key. On the
    /// person's own network, only `net.ipv4.ping_group_range`, which is
    /// recorded and not set.
    pub sysctl: Vec<Setting>,
    /// `linux.seccomp` as written, for the seccomp compiler.
    pub seccomp: Option<Value>,
    /// The hooks of all six kinds.
    pub hooks: Hooks,
    /// The annotations, kept as they are and shown by `state`.
    pub annotations: BTreeMap<String, String>,
    /// Fields that were taken and ignored, one line each, for the log.
    pub notes: Vec<String>,
}

/// Reads `config.json`'s text and plans the container.
///
/// `own` is the person's user and group number, for a container with no
/// user namespace.
///
/// # Errors
///
/// If the text is not a `config.json`, its `ociVersion` is outside 1.0.0
/// to 1.3.x, or a field is refused. The message names the field.
pub fn from_json(text: &[u8], own: Ids) -> Result<Plan, ConfigError> {
    let config: Config = serde_json::from_slice(text)
        .map_err(|error| ConfigError(format!("config.json is not valid: {error}")))?;
    plan(config, own)
}

/// Plans the container `config` describes.
///
/// # Errors
///
/// As [`from_json`], after the parse.
pub fn plan(config: Config, own: Ids) -> Result<Plan, ConfigError> {
    check_version(&config.oci_version)?;
    for (field, section) in [
        ("solaris", &config.solaris),
        ("windows", &config.windows),
        ("vm", &config.vm),
        ("zos", &config.zos),
    ] {
        if section.is_some() {
            return unsupported(field, "Hull runs Linux containers, which use the 'linux' section");
        }
    }
    let Some(root) = config.root else {
        return invalid("root", "is missing, and a container needs a root filesystem");
    };
    let Some(process) = config.process else {
        return invalid("process", "is missing, and a container needs a program to run");
    };
    let linux = config.linux.unwrap_or_default();
    let mut notes = Vec::new();
    let (namespaces, joined) = namespaces(&linux, own)?;
    let network = network(joined, &config.annotations)?;
    let id_maps = id_maps(&linux, namespaces.user, &process.user, own)?;
    check_host_names(&config.hostname, &config.domainname, namespaces.uts)?;
    check_linux(&linux, &mut notes)?;
    let sysctl = sysctl(&linux, &network)?;
    let limits = match &linux.resources {
        Some(resources) => limits(resources, &mut notes)?,
        None => Limits::default(),
    };
    let device_rules = linux.resources.as_ref().map_or(&[][..], |resources| &resources.devices);
    let hooks = config.hooks.unwrap_or_default();
    check_hooks(&hooks)?;
    Ok(Plan {
        oci_version: config.oci_version,
        root: root_path(&root)?,
        root_read_only: root.readonly,
        hostname: config.hostname,
        domainname: config.domainname,
        limits,
        id_maps,
        namespaces,
        network,
        mounts: mounts(&config.mounts, &mut notes)?,
        devices: devices(&linux.devices, device_rules, &mut notes)?,
        masked_paths: absolute_paths("linux.maskedPaths", &linux.masked_paths)?,
        readonly_paths: absolute_paths("linux.readonlyPaths", &linux.readonly_paths)?,
        process: process_plan(process, &mut notes)?,
        sysctl,
        seccomp: linux.seccomp.filter(|seccomp| !seccomp.is_null()),
        hooks,
        annotations: config.annotations,
        notes,
    })
}

/// Accepts `ociVersion` 1.0.0 to 1.3.x, with a pre-release or build suffix
/// such as `1.0.2-dev`.
fn check_version(version: &str) -> Result<(), ConfigError> {
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<Option<u32>> = numbers.split('.').map(|part| part.parse().ok()).collect();
    let accepted = matches!(parts.as_slice(), [Some(1), Some(minor), Some(_)] if *minor <= 3);
    if accepted {
        return Ok(());
    }
    invalid(
        "ociVersion",
        &format!("is '{version}', and Hull reads runtime-spec versions 1.0.0 to 1.3.x only"),
    )
}

fn root_path(root: &Root) -> Result<String, ConfigError> {
    if root.path.is_empty() {
        return invalid("root.path", "is empty, and a container needs a root filesystem");
    }
    Ok(root.path.clone())
}

/// The name a type of namespace has under `/proc/PID/ns`, which the
/// kernel shows for each of a process's namespaces.
fn link_name(kind: &str) -> &str {
    match kind {
        "mount" => "mnt",
        "network" => "net",
        other => other,
    }
}

/// The process and the link's name that a namespace's `path` gives,
/// `/proc/PID/ns/NAME` or `/proc/self/ns/NAME` (the process `own` is
/// `self`): the way a container runtime names a namespace to join, and
/// that `hull-network` is given for a container's network.
///
/// Only a path that names a process's own link is taken: a namespace is
/// joined through its process (`namespace_of`), and the kernel gives each
/// process's namespaces to its own person alone.
///
/// # Errors
///
/// Why the path is not one Hull can join, to follow `its path '...'`.
pub fn namespace_link(path: &str, own: u64) -> Result<(u64, &str), String> {
    let form = "of the form /proc/PID/ns/NAME or /proc/self/ns/NAME";
    let Some((process, link)) = path
        .strip_prefix("/proc/")
        .and_then(|rest| rest.split_once("/ns/"))
        .filter(|(process, link)| !process.is_empty() && !link.contains('/'))
    else {
        return Err(format!(
            "its path '{path}' is not a path Hull can join: a namespace is joined by a path {form}"
        ));
    };
    if process == "self" {
        return Ok((own, link));
    }
    // A number as /proc writes it: digits alone, none leading with 0.
    let digits = process.bytes().all(|byte| byte.is_ascii_digit()) && !process.starts_with('0');
    match process.parse::<u64>() {
        Ok(pid) if digits => Ok((pid, link)),
        _ => {
            Err(format!("its path '{path}' names '{process}' for a process, and a path is {form}"))
        }
    }
}

/// The process a namespace's `path` names, for the type `kind`.
///
/// The link's name must be the type's, as the specification asks, and a
/// type Hull cannot join (`mount`) is refused here, with why.
fn namespace_pid(field: &str, kind: &str, path: &str, own: Ids) -> Result<u64, ConfigError> {
    let name = link_name(kind);
    let (pid, link) = namespace_link(path, own.pid).or_else(|why| unsupported(field, &why))?;
    if link != name {
        let why = if NAMESPACES.iter().any(|other| link_name(other) == link) || link == "time" {
            format!("it is the process's '{link}' namespace, and the type is '{kind}'")
        } else {
            format!("'{link}' is no namespace's name, and the type '{kind}' is '{name}'")
        };
        return invalid(field, &format!("has the path '{path}', which does not match: {why}"));
    }
    if !JOINABLE.contains(&kind) {
        return unsupported(
            field,
            "Hull sets up a container's root in a mount namespace of its own or its maker's, \
             and cannot set one up inside another process's; leave the path out, or the type",
        );
    }
    Ok(pid)
}

/// The namespaces the file asks for, and how it has the network.
fn namespaces(linux: &Linux, own: Ids) -> Result<(Namespaces, Membership), ConfigError> {
    let mut have = Namespaces {
        pid: Membership::Maker,
        ipc: Membership::Maker,
        uts: Membership::Maker,
        mount: Membership::Maker,
        cgroup: Membership::Maker,
        user: Membership::Maker,
    };
    let mut network = Membership::Maker;
    let mut seen: Vec<&str> = Vec::new();
    for (at, namespace) in linux.namespaces.iter().enumerate() {
        let field = format!("linux.namespaces[{at}]");
        let kind = namespace.kind.as_str();
        if kind == "time" {
            return unsupported(
                &field,
                "it asks for a 'time' namespace, and the kernel has one clock for every container",
            );
        }
        if !NAMESPACES.contains(&kind) {
            return invalid(&field, &format!("names the type '{kind}', which no namespace has"));
        }
        if seen.contains(&kind) {
            return invalid(&field, &format!("repeats the type '{kind}'"));
        }
        seen.push(kind);
        let membership = match &namespace.path {
            // An empty path is none, as runc reads it.
            None => Membership::New,
            Some(path) if path.is_empty() => Membership::New,
            Some(path) => Membership::Of(namespace_pid(&field, kind, path, own)?),
        };
        match kind {
            "pid" => have.pid = membership,
            "ipc" => have.ipc = membership,
            "uts" => have.uts = membership,
            "mount" => have.mount = membership,
            "cgroup" => have.cgroup = membership,
            "user" => have.user = membership,
            _ => network = membership,
        }
    }
    Ok((have, network))
}

/// The container's network, from how the file has the `network`
/// namespace and its annotations: the segment of a space of its own and
/// the ports published.
fn network(
    membership: Membership,
    annotations: &BTreeMap<String, String>,
) -> Result<Network, ConfigError> {
    let space = membership.is_new();
    for key in [NETWORK_ANNOTATION, PORTS_ANNOTATION] {
        if !space && annotations.get(key).is_some_and(|value| !value.is_empty()) {
            return invalid(
                &format!("annotations[\"{key}\"]"),
                "is set, and the container has no 'network' namespace of its own to put on a \
                 segment or to publish ports of",
            );
        }
    }
    Ok(match membership {
        Membership::Maker => Network::Host,
        Membership::Of(pid) => Network::Join(pid),
        Membership::New => Network::Space {
            segment: segment(annotations.get(NETWORK_ANNOTATION))?,
            publish: publish(annotations.get(PORTS_ANNOTATION))?,
        },
    })
}

/// The longest name of a segment, in bytes.
const SEGMENT_NAME_MAX: usize = 15;

/// The segment a name in the annotation says: [`DEFAULT_SEGMENT`] when
/// there is none, and `None` for [`NO_SEGMENT`].
///
/// # Errors
///
/// A name the kernel does not take: 1 to 15 letters, digits, `.`, `-` and
/// `_`.
pub fn segment(name: Option<&String>) -> Result<Option<String>, ConfigError> {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return Ok(Some(DEFAULT_SEGMENT.into()));
    };
    if name == NO_SEGMENT {
        return Ok(None);
    }
    check_segment(name).map_err(|problem| {
        ConfigError(format!("config.json: 'annotations[\"{NETWORK_ANNOTATION}\"]' {problem}."))
    })?;
    Ok(Some(name.clone()))
}

/// Whether `name` can name a segment. [`NO_SEGMENT`] cannot: it is the
/// name of no segment.
///
/// # Errors
///
/// The problem, to follow the name's own words.
pub fn check_segment(name: &str) -> Result<(), String> {
    if name == NO_SEGMENT {
        return Err(format!("is '{NO_SEGMENT}', which is kept for a container on no segment"));
    }
    let letters = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if name.is_empty() || name.len() > SEGMENT_NAME_MAX || !name.chars().all(letters) {
        return Err(format!(
            "has '{name}', which is no name of a segment: it is 1 to {SEGMENT_NAME_MAX} letters, \
             digits, '.', '-' and '_'"
        ));
    }
    Ok(())
}

/// The ports the annotation lists, `HOST:CONTAINER/PROTO` each, the
/// protocol `tcp` if left out.
fn publish(list: Option<&String>) -> Result<Vec<Publish>, ConfigError> {
    let field = format!("annotations[\"{PORTS_ANNOTATION}\"]");
    let mut ports: Vec<Publish> = Vec::new();
    for entry in list.map_or("", String::as_str).split(',').filter(|entry| !entry.is_empty()) {
        let port = publication(entry).map_err(|problem| {
            ConfigError(format!("config.json: '{field}' has '{entry}', which {problem}."))
        })?;
        if ports.iter().any(|other| other.host == port.host && other.protocol == port.protocol) {
            return invalid(
                &field,
                &format!("publishes {} port {} twice", port.protocol.name(), port.host),
            );
        }
        ports.push(port);
    }
    Ok(ports)
}

/// The port `HOST:CONTAINER/PROTO` says, as `hull network publish` takes
/// it, with `/PROTO` left out for `tcp`.
///
/// # Errors
///
/// What is wrong with it, to follow `which`.
pub fn publication(text: &str) -> Result<Publish, String> {
    let (ports, protocol) = match text.split_once('/') {
        None => (text, Protocol::Tcp),
        Some((ports, "tcp")) => (ports, Protocol::Tcp),
        Some((ports, "udp")) => (ports, Protocol::Udp),
        Some(_) => return Err("has a protocol that is neither tcp nor udp".into()),
    };
    let Some((host, container)) = ports.split_once(':') else {
        return Err("is not HOST:CONTAINER, with the protocol after a slash".into());
    };
    let port = |text: &str| {
        text.parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| format!("has '{text}' for a port, which is a number from 1 to 65535"))
    };
    Ok(Publish { host: port(host)?, container: port(container)?, protocol, address: None })
}

/// The id a group outside the map shows as, Linux's overflow id: the
/// group that the container's other groups stand for outside.
const OVERFLOW_ID: u32 = 65534;

/// How many ids Linux's first user map holds, `0 0 4294967295`: every id
/// but the invalid one, `(uid_t)-1`.
const ALL_IDS: u32 = u32::MAX;

/// The user and group maps: the file's, checked, or, with no user
/// namespace, the process's own numbers.
///
/// A container with no user namespace acts as the person who runs it, as
/// every container does, so its maps hold the numbers the process runs
/// under: its user and group stand for the person's own, as Linux's
/// `unshare --map-root-user` maps root, and so show the person's files
/// as the process's own; each of its other groups stands for the
/// overflow group, which no file of the person's is in. A person's
/// container thus runs as root, or as any user `config.json` names,
/// without a user namespace, as runtime-tools' tests run it.
///
/// Root's container with no user namespace has Linux's first map instead,
/// in which every id stands for itself, as a container's ids are the
/// machine's when root runs it on Linux: its programs take any user and
/// give files to any owner (nginx's master gives its folders to the user
/// its workers run as), while what it makes is root's in truth, its
/// owners kept in records (ADR 0632).
fn id_maps(
    linux: &Linux,
    namespace: Membership,
    user: &User,
    own: Ids,
) -> Result<IdMaps, ConfigError> {
    if let Membership::Of(_) = namespace {
        for (field, mappings) in
            [("linux.uidMappings", &linux.uid_mappings), ("linux.gidMappings", &linux.gid_mappings)]
        {
            if !mappings.is_empty() {
                return invalid(
                    field,
                    "is set, and the container joins an existing 'user' namespace, whose map is \
                     its own",
                );
            }
        }
        return Ok(IdMaps { users: Vec::new(), groups: Vec::new(), namespace: true });
    }
    if namespace == Membership::Maker {
        for (field, mappings) in
            [("linux.uidMappings", &linux.uid_mappings), ("linux.gidMappings", &linux.gid_mappings)]
        {
            if !mappings.is_empty() {
                return invalid(
                    field,
                    "is set, and the container has no 'user' namespace to apply it to",
                );
            }
        }
        if own.uid == 0 {
            let all = vec![IdRange { inside: 0, outside: 0, size: ALL_IDS }];
            return Ok(IdMaps { users: all.clone(), groups: all, namespace: false });
        }
        let users = vec![IdRange { inside: user.uid, outside: own.uid, size: 1 }];
        let mut groups = vec![IdRange { inside: user.gid, outside: own.gid, size: 1 }];
        for &gid in &user.additional_gids {
            if groups.iter().all(|range| range.inside != gid) {
                groups.push(IdRange { inside: gid, outside: OVERFLOW_ID, size: 1 });
            }
        }
        return Ok(IdMaps { users, groups, namespace: false });
    }
    Ok(IdMaps {
        users: ranges("linux.uidMappings", &linux.uid_mappings)?,
        groups: ranges("linux.gidMappings", &linux.gid_mappings)?,
        namespace: true,
    })
}

/// A map's ranges, none empty, none past the end of the numbers, none
/// overlapping another on either side.
fn ranges(field: &str, mappings: &[IdMapping]) -> Result<Vec<IdRange>, ConfigError> {
    if mappings.is_empty() {
        return invalid(field, "is empty, and a 'user' namespace needs at least one range");
    }
    let mut ranges: Vec<IdRange> = Vec::new();
    for (at, mapping) in mappings.iter().enumerate() {
        let entry = format!("{field}[{at}]");
        if mapping.size == 0 {
            return invalid(&entry, "has a size of 0");
        }
        let range =
            IdRange { inside: mapping.container_id, outside: mapping.host_id, size: mapping.size };
        let end = |first: u32| u64::from(first) + u64::from(range.size);
        if end(range.inside) > 1 << 32 || end(range.outside) > 1 << 32 {
            return invalid(&entry, "runs past the largest number, 4294967295");
        }
        for other in &ranges {
            let overlap = |a: u32, b: u32| {
                u64::from(a) < u64::from(b) + u64::from(other.size)
                    && u64::from(b) < u64::from(a) + u64::from(range.size)
            };
            if overlap(range.inside, other.inside) || overlap(range.outside, other.outside) {
                return invalid(&entry, "overlaps an earlier range");
            }
        }
        ranges.push(range);
    }
    Ok(ranges)
}

/// A host name or domain name belongs to a 'uts' namespace of its own: the
/// container's names are its own object, which the person's are not, and a
/// namespace joined by its path keeps the names it has.
fn check_host_names(
    hostname: &Option<String>,
    domainname: &Option<String>,
    uts: Membership,
) -> Result<(), ConfigError> {
    for (field, name) in [("hostname", hostname), ("domainname", domainname)] {
        if name.as_deref().is_none_or(str::is_empty) {
            continue;
        }
        match uts {
            Membership::New => {}
            Membership::Maker => {
                return invalid(
                    field,
                    "is set, and the container has no 'uts' namespace to hold it",
                );
            }
            Membership::Of(_) => {
                return invalid(
                    field,
                    "is set, and the container joins an existing 'uts' namespace, whose names \
                     are not Hull's to change",
                );
            }
        }
    }
    Ok(())
}

/// The kernel parameters of `linux.sysctl`, which are those of the
/// network ([`SYSCTLS`]): a network space holds them. On the person's own
/// network Hull sets no parameter in the kernel, so `ping_group_range`,
/// which Podman sets for every container, is recorded and the others are
/// refused. Every other key is refused, all named.
fn sysctl(linux: &Linux, network: &Network) -> Result<Vec<Setting>, ConfigError> {
    let refused: Vec<&str> = linux
        .sysctl
        .keys()
        .map(String::as_str)
        .filter(|key| SYSCTLS.iter().all(|(known, _)| known != key))
        .collect();
    if !refused.is_empty() {
        let known: Vec<String> = SYSCTLS.iter().map(|(key, _)| format!("'{key}'")).collect();
        return unsupported(
            "linux.sysctl",
            &format!(
                "Hull sets the kernel parameters {} for a container, and no other, so remove {}",
                known.join(", "),
                refused.iter().map(|key| format!("'{key}'")).collect::<Vec<_>>().join(", ")
            ),
        );
    }
    let mut settings = Vec::new();
    for (key, name) in SYSCTLS {
        let Some(value) = linux.sysctl.get(key) else { continue };
        if *network == Network::Host && key != PING_GROUP_RANGE {
            return unsupported(
                "linux.sysctl",
                &format!(
                    "'{key}' is a parameter of a network of the container's own, and the \
                     container has no 'network' namespace, so it is on the person's network"
                ),
            );
        }
        let value = setting_value(key, value).ok_or_else(|| {
            ConfigError(format!(
                "config.json: 'linux.sysctl' has '{value}' for '{key}', which needs {}.",
                setting_needs(name)
            ))
        })?;
        settings.push(Setting { name, value });
    }
    Ok(settings)
}

/// What the setting `name` takes, to follow "which needs".
fn setting_needs(name: &str) -> &'static str {
    match name {
        "ip_forward" => "0 or 1",
        "ip_unprivileged_port_start" => "one port, 0 to 65535",
        "ip_local_port_range" => "two ports, 1 to 65535, the first not above the last",
        _ => "two group numbers",
    }
}

/// The value of the network space's setting `name` (`ip_forward`) as
/// `linux.sysctl` takes it for the key that holds it, or `None` for a name
/// no key holds or a value the setting does not take: a checkpoint's
/// image is held to what a bundle may set.
#[must_use]
pub fn setting_value_of(name: &str, text: &str) -> Option<String> {
    let (key, _) = SYSCTLS.iter().find(|(_, held)| *held == name)?;
    setting_value(key, text)
}

/// The value of `key` as the kernel's file shows it, or `None` if it is
/// not one the setting takes.
fn setting_value(key: &str, text: &str) -> Option<String> {
    let numbers: Vec<u32> =
        text.split_whitespace().map(str::parse).collect::<Result<_, _>>().ok()?;
    match (key, numbers.as_slice()) {
        ("net.ipv4.ip_forward", [flag @ (0 | 1)]) => Some(flag.to_string()),
        ("net.ipv4.ip_unprivileged_port_start", [port]) if *port <= 65535 => Some(port.to_string()),
        ("net.ipv4.ip_local_port_range", [first, last])
            if (1..=65535).contains(first) && first <= last && *last <= 65535 =>
        {
            Some(format!("{first} {last}"))
        }
        (PING_GROUP_RANGE, [first, last]) => Some(format!("{first} {last}")),
        _ => None,
    }
}

/// The refusals and notes of the `linux` section outside resources.
fn check_linux(linux: &Linux, notes: &mut Vec<String>) -> Result<(), ConfigError> {
    if linux.time_offsets.is_some() {
        return unsupported(
            "linux.timeOffsets",
            "it belongs to a 'time' namespace, and the kernel has one clock for every container",
        );
    }
    if linux.net_devices.is_some() {
        return unsupported(
            "linux.netDevices",
            "Hull cannot move a network device into a container",
        );
    }
    if linux.intel_rdt.is_some() {
        return unsupported(
            "linux.intelRdt",
            "the kernel has no Resource Director Technology groups",
        );
    }
    if linux.memory_policy.is_some() {
        return unsupported("linux.memoryPolicy", "the kernel has no NUMA memory policy");
    }
    if let Some(personality) = &linux.personality
        && (personality.domain != "LINUX" || !personality.flags.is_empty())
    {
        return unsupported(
            "linux.personality",
            "Hull runs 64-bit Linux programs only, so the only personality is 'LINUX' with no flags",
        );
    }
    if linux.mount_label.as_deref().is_some_and(is_label) {
        return unsupported(
            "linux.mountLabel",
            "Dukovo has no SELinux labels; leave it empty or use 'unconfined'",
        );
    }
    if let Some(propagation) = &linux.rootfs_propagation {
        if !PROPAGATIONS.contains(&propagation.as_str()) {
            return invalid(
                "linux.rootfsPropagation",
                &format!("is '{propagation}', and mount(2) knows {}", PROPAGATIONS.join(", ")),
            );
        }
        notes.push(format!(
            "linux.rootfsPropagation '{propagation}' is ignored: nothing propagates between views"
        ));
    }
    if linux.cgroups_path.as_deref().is_some_and(|path| !path.is_empty()) {
        notes.push(
            "linux.cgroupsPath is ignored: the container's domain is named after its ID".into(),
        );
    }
    Ok(())
}

/// Whether a label is one Hull cannot give: neither empty nor
/// `unconfined`.
fn is_label(label: &str) -> bool {
    !label.is_empty() && label != "unconfined"
}

/// The limits `resources` asks for, with a note for what is ignored. `hull
/// update` reads its resources through this too, so a field is refused the
/// same way at both.
///
/// # Errors
///
/// If a field Hull cannot honor is set, or a limit is out of range.
pub fn limits(resources: &Resources, notes: &mut Vec<String>) -> Result<Limits, ConfigError> {
    let cpu = resources.cpu.as_ref().map(check_cpu).transpose()?;
    check_resources(resources)?;
    let mut limits = Limits::default();
    if let Some(memory) = &resources.memory {
        limits.memory_pages = memory_pages(memory, notes)?;
    }
    if let Some(shares) = resources.cpu.as_ref().and_then(|cpu| cpu.shares) {
        limits.cpu_weight = Some(shares).filter(|&shares| shares > 0).map(cpu_weight);
    }
    limits.cpu = cpu.unwrap_or_default();
    if let Some(pids) = &resources.pids {
        limits.threads = match pids.limit {
            None => None,
            Some(-1) => Some(NO_THREADS),
            Some(limit) => match u64::try_from(limit) {
                Ok(limit) => Some(limit),
                Err(_) => {
                    return invalid(
                        "linux.resources.pids.limit",
                        &format!("is {limit}, and the only negative value is -1, for no limit"),
                    );
                }
            },
        };
    }
    if let Some(block) = &resources.block_io {
        limits.io = io_limits(block, notes)?;
    }
    Ok(limits)
}

/// The refusals of `linux.resources`.
fn check_resources(resources: &Resources) -> Result<(), ConfigError> {
    if resources.memory.as_ref().is_some_and(|memory| memory.disable_oom_killer == Some(true)) {
        return unsupported(
            "linux.resources.memory.disableOOMKiller",
            "the kernel ends a process that passes its domain's memory limit, and that cannot be \
             turned off",
        );
    }
    if !resources.hugepage_limits.is_empty() {
        return unsupported(
            "linux.resources.hugepageLimits",
            "the kernel has no huge page limit for a container",
        );
    }
    if resources.rdma.as_ref().is_some_and(|rdma| !is_empty_json(rdma)) {
        return unsupported("linux.resources.rdma", "the kernel has no RDMA limit for a container");
    }
    if resources.network.as_ref().is_some_and(|network| !is_empty_json(network)) {
        return unsupported(
            "linux.resources.network",
            "the kernel has no network class or priority for a container",
        );
    }
    if resources.unified.as_ref().is_some_and(|unified| !is_empty_json(unified)) {
        return unsupported(
            "linux.resources.unified",
            "Hull writes no cgroup files, so use the fields of 'linux.resources' it supports",
        );
    }
    Ok(())
}

/// `linux.resources.cpu`'s CPU time cap, idle class and sets, in the
/// terms of `resource_domain set_cpu` and `set_cpus`: microseconds become
/// nanoseconds, and a period or quota of 0 is left as it is, as runc does.
/// Whether a period or quota is in the kernel's range is the kernel's to
/// say, so that `update` and Linux's `cpu.max` fail alike.
fn check_cpu(cpu: &Cpu) -> Result<CpuLimits, ConfigError> {
    let base = "linux.resources.cpu";
    if cpu.realtime_runtime.is_some_and(|runtime| runtime > 0) {
        return unsupported(&format!("{base}.realtimeRuntime"), REALTIME);
    }
    if cpu.realtime_period.is_some_and(|period| period > 0) {
        return unsupported(&format!("{base}.realtimePeriod"), REALTIME);
    }
    let quota_ns = match cpu.quota {
        None | Some(0) => None,
        Some(-1) => Some(NO_QUOTA),
        Some(quota) => match u64::try_from(quota) {
            Ok(quota) => Some(nanoseconds(&format!("{base}.quota"), quota)?),
            Err(_) => {
                return invalid(
                    &format!("{base}.quota"),
                    &format!("is {quota}, and the only negative value is -1, for no quota"),
                );
            }
        },
    };
    let period_ns = match cpu.period {
        None | Some(0) => None,
        Some(period) => Some(nanoseconds(&format!("{base}.period"), period)?),
    };
    let burst_ns = match cpu.burst {
        None => None,
        Some(burst) => Some(nanoseconds(&format!("{base}.burst"), burst)?),
    };
    let idle = match cpu.idle {
        None => None,
        Some(0) => Some(false),
        Some(1) => Some(true),
        Some(idle) => {
            return invalid(&format!("{base}.idle"), &format!("is {idle}, and it is 0 or 1"));
        }
    };
    let list = |field: &str, text: &Option<String>| {
        let given = text.as_deref().unwrap_or_default();
        Requested::parse(given)
            .or_else(|error| invalid(&format!("{base}.{field}"), &error.to_string()))
    };
    Ok(CpuLimits {
        quota_ns,
        period_ns,
        burst_ns,
        idle,
        cpus: list("cpus", &cpu.cpus)?,
        mems: list("mems", &cpu.mems)?,
    })
}

/// Why `realtimeRuntime` and `realtimePeriod` are refused.
const REALTIME: &str = "cgroup v2 has no real-time group budget, and the kernel has none for a \
                        container";

/// `microseconds` of a cap field as nanoseconds, which must stay below
/// the number that means no cap.
fn nanoseconds(field: &str, microseconds: u64) -> Result<u64, ConfigError> {
    match microseconds.checked_mul(1000) {
        Some(nanoseconds) if nanoseconds < NO_QUOTA => Ok(nanoseconds),
        _ => invalid(field, &format!("is {microseconds} microseconds, which is too many")),
    }
}

/// Whether a section the file may leave `{}`, `[]` or `null` says nothing.
fn is_empty_json(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// The memory limit in pages: [`NO_LIMIT`] for one of -1, and none given
/// for one of 0, as in runc.
fn memory_pages(memory: &Memory, notes: &mut Vec<String>) -> Result<Option<u64>, ConfigError> {
    let field = "linux.resources.memory.limit";
    if memory.swap.is_some_and(|swap| swap != 0) {
        notes.push(
            "linux.resources.memory.swap is ignored: a domain has no swap, so the memory limit \
             is all it has"
                .into(),
        );
    }
    let mut ignored = Vec::new();
    if memory.reservation.is_some_and(|bytes| bytes != 0) {
        ignored.push("reservation");
    }
    if memory.kernel.is_some_and(|bytes| bytes != 0) {
        ignored.push("kernel");
    }
    if memory.kernel_tcp.is_some_and(|bytes| bytes != 0) {
        ignored.push("kernelTCP");
    }
    if memory.swappiness.is_some() {
        ignored.push("swappiness");
    }
    if !ignored.is_empty() {
        notes.push(format!(
            "linux.resources.memory.{} {} ignored: a domain has the one limit",
            ignored.join(", "),
            if ignored.len() == 1 { "is" } else { "are" }
        ));
    }
    let Some(limit) = memory.limit else { return Ok(None) };
    match limit {
        -1 => return Ok(Some(NO_LIMIT)),
        0 => return Ok(None),
        _ => {}
    }
    let Ok(bytes) = u64::try_from(limit) else {
        return invalid(
            field,
            &format!("is {limit}, and the only negative value is -1, for no limit"),
        );
    };
    if bytes < PAGE_SIZE {
        return invalid(field, &format!("is {bytes} bytes, below one page of {PAGE_SIZE}"));
    }
    Ok(Some(bytes / PAGE_SIZE))
}

/// The weight of a domain from `cpu.shares`, as runc converts it for
/// cgroup v2: Linux's 2 to 262,144, default 1,024, to 1 to 10,000,
/// default 100, on a curve that passes through the three.
#[must_use]
pub fn cpu_weight(shares: u64) -> u32 {
    if shares <= 2 {
        return 1;
    }
    if shares >= 262_144 {
        return 10_000;
    }
    // The shares are below 2^18, which a double holds exactly.
    #[allow(clippy::cast_precision_loss)]
    let log = (shares as f64).log2();
    let exponent = (log * log + 125.0 * log) / 612.0 - 7.0 / 34.0;
    // The exponent is between 0 and 4, so the power is between 1 and
    // 10,000 and fits the type.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let weight = 10f64.powf(exponent).ceil() as u32;
    weight
}

/// The weight of a domain's disk use from `blockIO.weight`, as runc
/// converts it: Linux's 10 to 1,000 to 1 to 10,000, in a line.
fn io_weight(weight: u16) -> u32 {
    1 + (u32::from(weight).saturating_sub(10)) * 9999 / 990
}

fn io_limits(
    block: &super::config::BlockIo,
    notes: &mut Vec<String>,
) -> Result<IoLimits, ConfigError> {
    let mut io = IoLimits::default();
    if let Some(weight) = block.weight.filter(|&weight| weight != 0) {
        if !(10..=1000).contains(&weight) {
            return invalid(
                "linux.resources.blockIO.weight",
                &format!("is {weight}, and Linux takes 10 to 1000"),
            );
        }
        io.weight = Some(io_weight(weight));
    }
    if !block.weight_device.is_empty() || block.leaf_weight.is_some_and(|weight| weight != 0) {
        notes.push(
            "linux.resources.blockIO.weightDevice and leafWeight are ignored: a domain has one \
             disk weight"
                .into(),
        );
    }
    let sum = |list: &[super::config::Throttle]| {
        (!list.is_empty())
            .then(|| list.iter().fold(0u64, |total, device| total.saturating_add(device.rate)))
    };
    io.read_bytes = sum(&block.throttle_read_bps_device);
    io.write_bytes = sum(&block.throttle_write_bps_device);
    io.read_ios = sum(&block.throttle_read_iops_device);
    io.write_ios = sum(&block.throttle_write_iops_device);
    Ok(io)
}

/// A hook needs an absolute path and, if it has one, a timeout above 0.
fn check_hooks(hooks: &Hooks) -> Result<(), ConfigError> {
    for (name, list) in hooks.kinds() {
        for (at, hook) in list.iter().enumerate() {
            let field = format!("hooks.{name}[{at}]");
            if !hook.path.starts_with('/') {
                return invalid(&field, "has a path that is not absolute");
            }
            if hook.timeout.is_some_and(|timeout| timeout <= 0) {
                return invalid(&field, "has a timeout that is not above 0 seconds");
            }
            if let Some(entry) = hook.env.iter().find(|entry| !entry.contains('=')) {
                return invalid(
                    &field,
                    &format!("has the environment entry '{entry}' with no '='"),
                );
            }
        }
    }
    Ok(())
}

/// The mounts, in order, each classified.
fn mounts(mounts: &[Mount], notes: &mut Vec<String>) -> Result<Vec<MountPlan>, ConfigError> {
    let plans: Vec<MountPlan> = mounts
        .iter()
        .enumerate()
        .map(|(at, mount)| mount_plan(at, mount, notes))
        .collect::<Result<_, _>>()?;
    notes.extend(unkept_options(&plans));
    Ok(plans)
}

/// The note on the [`UNKEPT_OPTIONS`] of the binds and memory filesystems a
/// person asked for. Those of `/dev` and in it have the options in every
/// file, `hull spec`'s too, so a note on them would tell no one anything:
/// hull(1) says that they are not kept.
fn unkept_options(plans: &[MountPlan]) -> Option<String> {
    let unkept: Vec<String> = plans
        .iter()
        .filter(|plan| matches!(plan.kind, MountKind::Bind { .. } | MountKind::Tmpfs { .. }))
        .filter(|plan| !Path::new(&plan.destination).starts_with("/dev"))
        .filter_map(|plan| {
            let options: Vec<&str> = plan
                .options
                .iter()
                .map(String::as_str)
                .filter(|option| UNKEPT_OPTIONS.contains(option))
                .collect();
            (!options.is_empty()).then(|| format!("{} of {}", options.join(", "), plan.destination))
        })
        .collect();
    (!unkept.is_empty()).then(|| {
        format!(
            "mount options are ignored: {}: programs, set-ID files, device nodes and links work \
             in every place of a view",
            unkept.join("; ")
        )
    })
}

fn mount_plan(at: usize, mount: &Mount, notes: &mut Vec<String>) -> Result<MountPlan, ConfigError> {
    let field = format!("mounts[{at}]");
    if mount.destination.is_empty() {
        return invalid(&field, "has no destination");
    }
    let destination = clean(&mount.destination);
    if !mount.uid_mappings.is_empty() || !mount.gid_mappings.is_empty() {
        return unsupported(
            &field,
            &format!("'{destination}' maps its ids, and Hull cannot map the ids of one mount"),
        );
    }
    if let Some(option) =
        mount.options.iter().find(|option| matches!(option.as_str(), "idmap" | "ridmap"))
    {
        return unsupported(
            &field,
            &format!(
                "'{destination}' has the option '{option}', and Hull cannot map the ids of one mount"
            ),
        );
    }
    let kind_name = mount.kind.as_deref().unwrap_or_default();
    let binds = mount.options.iter().any(|option| option == "bind" || option == "rbind");
    let kind = if binds || kind_name == "bind" {
        bind(&field, &destination, mount)?
    } else {
        match kind_name {
            "proc" => MountKind::Proc,
            "sysfs" => MountKind::Sysfs,
            "tmpfs" => {
                let size = tmpfs_size(&field, &destination, &mount.options, notes)?;
                match destination.as_str() {
                    "/dev/shm" => MountKind::SharedMemory { size },
                    _ => MountKind::Tmpfs { size },
                }
            }
            "devpts" => MountKind::Devpts,
            "mqueue" => MountKind::Mqueue,
            "cgroup" | "cgroup2" => MountKind::Cgroup2,
            other => {
                return unsupported(
                    &field,
                    &format!(
                        "'{destination}' has the type '{other}', and Hull mounts proc, sysfs, \
                         tmpfs, devpts, mqueue, cgroup and bind mounts only; bind a folder instead"
                    ),
                );
            }
        }
    };
    let source = match mount.source.as_deref() {
        Some(source) if !source.is_empty() => source.to_string(),
        _ => kind_name.to_string(),
    };
    Ok(MountPlan { destination, kind, options: mount.options.clone(), source })
}

/// The bytes a `tmpfs` mount with `options` holds at most, 0 for no limit
/// of its own, as on Linux. Each of tmpfs's own options that the kernel's
/// memory filesystems have no such setting for gets a note, but the
/// `mode=` of `/dev`, which every container's file has.
fn tmpfs_size(
    field: &str,
    destination: &str,
    options: &[String],
    notes: &mut Vec<String>,
) -> Result<u64, ConfigError> {
    let mut size = 0;
    for option in options {
        let Some((name, value)) = option.split_once('=') else { continue };
        let why = match name {
            "size" if !value.ends_with('%') => {
                let Some(bytes) = parse_size(value) else {
                    let problem =
                        format!("mounts '{destination}' with '{option}', which is no size");
                    return invalid(field, &problem);
                };
                size = bytes;
                continue;
            }
            "size" => "the size of a memory filesystem is in bytes",
            // The mode it has: anyone makes files, and their owners alone
            // remove them.
            "mode" if value.trim_start_matches('0') == "1777" => continue,
            "mode" if destination == "/dev" => continue,
            "mode" => "the mode of a memory filesystem's folder is 1777",
            "uid" | "gid" => "the folder of a memory filesystem is root's",
            "nr_inodes" | "nr_blocks" => "a memory filesystem's size is its one limit",
            _ => "a memory filesystem has no such option",
        };
        notes.push(format!("{field}: '{option}' of {destination} is ignored: {why}"));
    }
    Ok(size)
}

fn bind(field: &str, destination: &str, mount: &Mount) -> Result<MountKind, ConfigError> {
    let source = mount.source.clone().unwrap_or_default();
    if source.is_empty() {
        return invalid(field, &format!("binds '{destination}' and has no source"));
    }
    if let Some(option) = mount.options.iter().find(|option| {
        !option.contains('=')
            && !MOUNT_OPTIONS.contains(&option.as_str())
            && !UNKEPT_OPTIONS.contains(&option.as_str())
    }) {
        return invalid(
            field,
            &format!("binds '{destination}' with the option '{option}', which no mount takes"),
        );
    }
    let has = |name: &str| mount.options.iter().any(|option| option == name);
    Ok(MountKind::Bind { source, recursive: has("rbind"), read_only: has("ro") || has("rro") })
}

/// The devices of the list, with the access that `rules`, those of
/// `linux.resources.devices`, give the container to each. A view can only
/// hold a device or not, to read or to change, so one that the rules let no
/// one read is left out, and a rule for a device that the list lacks gives
/// nothing. A note says so for each.
fn devices(
    devices: &[Device],
    rules: &[DeviceRule],
    notes: &mut Vec<String>,
) -> Result<Vec<DevicePlan>, ConfigError> {
    let mut plans = Vec::new();
    for (at, device) in devices.iter().enumerate() {
        let mut plan = device_plan(at, device)?;
        let (read, write) = access(&plan, rules);
        plan.write = write;
        plans.push((read, plan));
    }
    let listed = |rule: &DeviceRule| plans.iter().any(|(_, plan)| covers(rule, plan));
    if rules.iter().any(|rule| rule.allow && !listed(rule)) {
        notes.push(
            "linux.resources.devices allows a device that linux.devices does not have: a \
             container has the devices of linux.devices and the defaults"
                .into(),
        );
    }
    plans.retain(|(read, plan)| {
        if !read {
            notes.push(format!(
                "{} is left out: linux.resources.devices does not let the container read it",
                plan.path
            ));
        }
        *read
    });
    Ok(plans.into_iter().map(|(_, plan)| plan).collect())
}

/// Whether `rules` let a container read `device` and write to it. They are
/// taken in order, as Linux's control group takes them: each that covers the
/// device adds what it allows to what those before it gave, or takes away
/// what it denies. A device that no rule covers may be read and written.
fn access(device: &DevicePlan, rules: &[DeviceRule]) -> (bool, bool) {
    let mut given = None;
    for rule in rules.iter().filter(|rule| covers(rule, device)) {
        let (read, write) = given.unwrap_or((!rule.allow, !rule.allow));
        let all = rule.access.as_deref().is_none_or(str::is_empty);
        let names = |letter| all || rule.access.iter().any(|access| access.contains(letter));
        given = Some((
            if names('r') { rule.allow } else { read },
            if names('w') { rule.allow } else { write },
        ));
    }
    given.unwrap_or((true, true))
}

/// Whether `rule` is for `device`: one with no type or number, or with -1
/// for a number, is for all. A fifo is no device to a control group.
fn covers(rule: &DeviceRule, device: &DevicePlan) -> bool {
    let kind = match rule.kind.as_deref() {
        None | Some("" | "a") => device.kind != DeviceKind::Fifo,
        Some("c" | "u") => device.kind == DeviceKind::Character,
        Some("b") => device.kind == DeviceKind::Block,
        Some(_) => false,
    };
    let is = |asked: Option<i64>, number: u32| {
        asked.is_none_or(|asked| asked == -1 || asked == i64::from(number))
    };
    kind && is(rule.major, device.major) && is(rule.minor, device.minor)
}

fn device_plan(at: usize, device: &Device) -> Result<DevicePlan, ConfigError> {
    let field = format!("linux.devices[{at}]");
    if !device.path.starts_with('/') {
        return invalid(&field, "has a path that is not absolute");
    }
    let kind = match device.kind.as_str() {
        "c" | "u" => DeviceKind::Character,
        "b" => DeviceKind::Block,
        "p" => DeviceKind::Fifo,
        other => {
            return invalid(
                &field,
                &format!("has the type '{other}', and a device is c, u, b or p"),
            );
        }
    };
    let number = |name: &str, value: Option<i64>| -> Result<u32, ConfigError> {
        match value {
            None if kind == DeviceKind::Fifo => Ok(0),
            None => invalid(&field, &format!("has no {name} number")),
            Some(value) => u32::try_from(value).or_else(|_| {
                invalid(&field, &format!("has the {name} number {value}, out of range"))
            }),
        }
    };
    Ok(DevicePlan {
        path: clean(&device.path),
        kind,
        major: number("major", device.major)?,
        minor: number("minor", device.minor)?,
        mode: device.file_mode,
        uid: device.uid,
        gid: device.gid,
        write: true,
    })
}

fn absolute_paths(field: &str, paths: &[String]) -> Result<Vec<String>, ConfigError> {
    paths
        .iter()
        .enumerate()
        .map(|(at, path)| {
            if path.starts_with('/') {
                Ok(clean(path))
            } else {
                invalid(
                    &format!("{field}[{at}]"),
                    &format!("is '{path}', which is not an absolute path"),
                )
            }
        })
        .collect()
}

/// `exec --process FILE`'s process, `config.json`'s `process` alone,
/// checked as `create` checks it.
///
/// # Errors
///
/// If the text is not a `process`, or a field of it is refused.
pub fn process_from_json(text: &[u8]) -> Result<ProcessPlan, ConfigError> {
    let process: Process = serde_json::from_slice(text)
        .map_err(|error| ConfigError(format!("the process file is not valid: {error}")))?;
    process_from(process)
}

/// A `process` alone, checked as `create` checks it: the keeper's check of
/// the process `exec` sends it.
///
/// # Errors
///
/// If a field of it is refused.
pub fn process_from(process: Process) -> Result<ProcessPlan, ConfigError> {
    process_plan(process, &mut Vec::new())
}

/// The process: its program, its environment and what it is limited to.
fn process_plan(mut process: Process, notes: &mut Vec<String>) -> Result<ProcessPlan, ConfigError> {
    check_process(&process)?;
    if let Some(capabilities) = &mut process.capabilities {
        let mut unknown: Vec<String> = Vec::new();
        for set in [
            &mut capabilities.bounding,
            &mut capabilities.effective,
            &mut capabilities.inheritable,
            &mut capabilities.permitted,
            &mut capabilities.ambient,
        ] {
            unknown.extend(set.extract_if(.., |name| !CAPABILITIES.contains(&name.as_str())));
        }
        if !unknown.is_empty() {
            notes.push(format!(
                "process.capabilities names {} which Linux does not have, and they are dropped",
                unknown.join(", ")
            ));
        }
    }
    Ok(ProcessPlan {
        terminal: process.terminal,
        args: process.args,
        env: process.env,
        cwd: process.cwd,
        user: process.user,
        capabilities: process.capabilities,
        rlimits: process.rlimits,
        no_new_privileges: process.no_new_privileges,
        oom_score_adj: process.oom_score_adj,
    })
}

fn check_process(process: &Process) -> Result<(), ConfigError> {
    if process.args.is_empty() || process.args[0].is_empty() {
        return invalid("process.args", "is empty, and a container needs a program to run");
    }
    if !process.cwd.starts_with('/') {
        return invalid("process.cwd", "is not an absolute path");
    }
    if let Some(entry) = process.env.iter().find(|entry| !entry.contains('=')) {
        return invalid("process.env", &format!("has the entry '{entry}' with no '='"));
    }
    for (field, label) in [
        ("process.selinuxLabel", &process.selinux_label),
        ("process.apparmorProfile", &process.apparmor_profile),
    ] {
        if label.as_deref().is_some_and(is_label) {
            return unsupported(
                field,
                "Dukovo has no SELinux or AppArmor labels; leave it empty or use 'unconfined'",
            );
        }
    }
    for (field, section, why) in [
        ("process.scheduler", &process.scheduler, "Hull sets no scheduling policy for a process"),
        ("process.ioPriority", &process.io_priority, "Hull sets no disk priority for a process"),
        (
            "process.execCPUAffinity",
            &process.exec_cpu_affinity,
            "Hull gives one process no CPUs of its own; linux.resources.cpu.cpus gives the \
             container's",
        ),
    ] {
        if section.is_some() {
            return unsupported(field, why);
        }
    }
    if process.oom_score_adj.is_some_and(|score| !(-1000..=1000).contains(&score)) {
        return invalid("process.oomScoreAdj", "is outside -1000 to 1000");
    }
    check_rlimits(&process.rlimits)
}

fn check_rlimits(rlimits: &[Rlimit]) -> Result<(), ConfigError> {
    for (at, rlimit) in rlimits.iter().enumerate() {
        let field = format!("process.rlimits[{at}]");
        if !RLIMITS.contains(&rlimit.kind.as_str()) {
            return invalid(
                &field,
                &format!("has the type '{}', which getrlimit(2) does not have", rlimit.kind),
            );
        }
        if rlimits[..at].iter().any(|earlier| earlier.kind == rlimit.kind) {
            return invalid(&field, &format!("repeats the type '{}'", rlimit.kind));
        }
        if rlimit.soft > rlimit.hard {
            return invalid(
                &field,
                &format!(
                    "has a soft limit of {} above its hard limit of {}",
                    rlimit.soft, rlimit.hard
                ),
            );
        }
    }
    Ok(())
}

/// A path as Go's `path.Clean` makes it, under `/`: no `.`, no empty
/// parts, and `..` stops at the root. A relative path is taken as relative
/// to `/`, as the specification allows for a mount's destination.
#[must_use]
pub fn clean(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: Ids = Ids { uid: 1000, gid: 1001, pid: 4242 };

    /// A file Hull accepts, with `extra` as more members of the top.
    fn config(extra: &str) -> String {
        format!(
            r#"{{"ociVersion": "1.3.0",
                "process": {{"cwd": "/", "args": ["sh"]}},
                "root": {{"path": "rootfs"}}
                {extra}}}"#
        )
    }

    /// A file with `linux` as given.
    fn with_linux(linux: &str) -> String {
        config(&format!(r#", "linux": {linux}"#))
    }

    fn planned(text: &str) -> Result<Plan, ConfigError> {
        from_json(text.as_bytes(), OWN)
    }

    fn refusal(text: &str) -> String {
        planned(text).expect_err("the file is refused").to_string()
    }

    /// A file with a network of its own and `sysctl` as given.
    fn with_sysctl(sysctl: &str) -> String {
        with_linux(&format!(r#"{{"namespaces": [{{"type": "network"}}], "sysctl": {sysctl}}}"#))
    }

    fn setting(name: &'static str, value: &str) -> Setting {
        Setting { name, value: value.into() }
    }

    #[test]
    fn the_ping_group_range_of_the_sysctl_is_taken_and_recorded() {
        let on_the_persons_network =
            planned(&with_linux(r#"{"sysctl": {"net.ipv4.ping_group_range": "0 2147483647"}}"#))
                .unwrap();
        // Recorded, as no space holds it.
        assert_eq!(on_the_persons_network.network, Network::Host);
        assert_eq!(on_the_persons_network.sysctl, [setting("ping_group_range", "0 2147483647")]);
        assert!(on_the_persons_network.notes.is_empty());
        let in_a_space =
            planned(&with_sysctl(r#"{"net.ipv4.ping_group_range": "0  2147483647"}"#)).unwrap();
        assert_eq!(in_a_space.sysctl, [setting("ping_group_range", "0 2147483647")]);
        assert!(planned(&config("")).unwrap().sysctl.is_empty());
    }

    #[test]
    fn each_network_sysctl_is_taken_for_a_container_with_a_network_of_its_own() {
        let plan = planned(&with_sysctl(
            r#"{"net.ipv4.ip_forward": "1",
                "net.ipv4.ip_unprivileged_port_start": "1024",
                "net.ipv4.ip_local_port_range": "32768 60999",
                "net.ipv4.ping_group_range": "1000 1001"}"#,
        ))
        .unwrap();
        // In the order of the table, whatever the file's.
        assert_eq!(
            plan.sysctl,
            [
                setting("ip_forward", "1"),
                setting("ip_local_port_range", "32768 60999"),
                setting("ip_unprivileged_port_start", "1024"),
                setting("ping_group_range", "1000 1001"),
            ]
        );
        // A network joined by its path takes them too, in that space.
        let joined = with_linux(
            r#"{"namespaces": [{"type": "network", "path": "/proc/77/ns/net"}],
                "sysctl": {"net.ipv4.ip_forward": "0"}}"#,
        );
        assert_eq!(planned(&joined).unwrap().sysctl, [setting("ip_forward", "0")]);
    }

    #[test]
    fn a_network_parameter_needs_a_network_of_the_containers_own() {
        for key in [
            "net.ipv4.ip_forward",
            "net.ipv4.ip_unprivileged_port_start",
            "net.ipv4.ip_local_port_range",
        ] {
            let value = if key.ends_with("range") { "1 2" } else { "1" };
            let message = refusal(&with_linux(&format!(r#"{{"sysctl": {{"{key}": "{value}"}}}}"#)));
            assert_eq!(
                message,
                format!(
                    "config.json: 'linux.sysctl' is set, and Hull cannot honor it: '{key}' is a \
                     parameter of a network of the container's own, and the container has no \
                     'network' namespace, so it is on the person's network."
                )
            );
        }
    }

    #[test]
    fn another_sysctl_key_is_refused_beside_the_ones_hull_takes() {
        let message = refusal(&with_sysctl(
            r#"{"net.ipv4.ping_group_range": "0 1", "net.core.somaxconn": "9"}"#,
        ));
        assert_eq!(
            message,
            "config.json: 'linux.sysctl' is set, and Hull cannot honor it: Hull sets the kernel \
             parameters 'net.ipv4.ip_forward', 'net.ipv4.ip_local_port_range', \
             'net.ipv4.ip_unprivileged_port_start', 'net.ipv4.ping_group_range' for a \
             container, and no other, so remove 'net.core.somaxconn'."
        );
    }

    #[test]
    fn a_sysctl_value_the_setting_does_not_take_is_refused_with_what_it_takes() {
        for (key, value, needs) in [
            ("net.ipv4.ping_group_range", "", "two group numbers"),
            ("net.ipv4.ping_group_range", "0", "two group numbers"),
            ("net.ipv4.ping_group_range", "0 1 2", "two group numbers"),
            ("net.ipv4.ping_group_range", "0 many", "two group numbers"),
            ("net.ipv4.ping_group_range", "-1 5", "two group numbers"),
            ("net.ipv4.ip_forward", "2", "0 or 1"),
            ("net.ipv4.ip_forward", "on", "0 or 1"),
            ("net.ipv4.ip_forward", "", "0 or 1"),
            ("net.ipv4.ip_unprivileged_port_start", "65536", "one port, 0 to 65535"),
            ("net.ipv4.ip_unprivileged_port_start", "1 2", "one port, 0 to 65535"),
            ("net.ipv4.ip_local_port_range", "9 5", "two ports, 1 to 65535, the first not above"),
            ("net.ipv4.ip_local_port_range", "0 5", "two ports, 1 to 65535, the first not above"),
            (
                "net.ipv4.ip_local_port_range",
                "1 65536",
                "two ports, 1 to 65535, the first not above",
            ),
            ("net.ipv4.ip_local_port_range", "1024", "two ports, 1 to 65535, the first not above"),
        ] {
            let message = refusal(&with_sysctl(&format!(r#"{{"{key}": "{value}"}}"#)));
            assert!(
                message.starts_with(&format!(
                    "config.json: 'linux.sysctl' has '{value}' for '{key}', which needs {needs}"
                )),
                "{key} {value}: {message}"
            );
        }
    }

    #[test]
    fn a_minimal_file_plans_a_container_on_the_persons_network() {
        let plan = planned(&config("")).unwrap();
        assert_eq!(plan.root, "rootfs");
        assert!(!plan.root_read_only);
        assert_eq!(plan.network, Network::Host);
        assert_eq!(plan.process.args, ["sh"]);
        assert_eq!(plan.limits, Limits::default());
        assert!(plan.notes.is_empty());
    }

    #[test]
    fn versions_from_1_0_0_to_1_3_x_are_accepted() {
        for version in ["1.0.0", "1.0.2-dev", "1.1.0-rc.1", "1.2.1", "1.3.0", "1.3.7"] {
            let text = config("").replace("1.3.0", version);
            assert!(planned(&text).is_ok(), "{version}");
        }
    }

    #[test]
    fn other_versions_are_refused_with_the_range_hull_reads() {
        for version in ["0.9.0", "1.4.0", "2.0.0", "1.3", "one", ""] {
            let text = config("").replace("1.3.0", version);
            assert_eq!(
                refusal(&text),
                format!(
                    "config.json: 'ociVersion' is '{version}', and Hull reads runtime-spec \
                     versions 1.0.0 to 1.3.x only."
                ),
                "{version}"
            );
        }
    }

    #[test]
    fn text_that_is_not_json_is_refused_with_its_place() {
        let message = refusal("{\"ociVersion\": ");
        assert!(message.starts_with("config.json is not valid: "), "{message}");
        assert!(message.contains("line 1 column"), "{message}");
    }

    #[test]
    fn a_missing_root_or_process_is_refused() {
        let no_root = r#"{"ociVersion": "1.3.0", "process": {"cwd": "/", "args": ["sh"]}}"#;
        assert_eq!(
            refusal(no_root),
            "config.json: 'root' is missing, and a container needs a root filesystem."
        );
        let no_process = r#"{"ociVersion": "1.3.0", "root": {"path": "rootfs"}}"#;
        assert_eq!(
            refusal(no_process),
            "config.json: 'process' is missing, and a container needs a program to run."
        );
    }

    /// One fragment of `linux`, `process` or the top of the file, and the
    /// message Hull answers.
    struct Refusal {
        what: &'static str,
        text: String,
        message: &'static str,
    }

    fn resources(fragment: &str) -> String {
        with_linux(&format!(r#"{{"resources": {fragment}}}"#))
    }

    fn process(fragment: &str) -> String {
        format!(
            r#"{{"ociVersion": "1.3.0", "root": {{"path": "rootfs"}},
                "process": {{"cwd": "/", "args": ["sh"] {fragment}}}}}"#
        )
    }

    #[test]
    fn every_field_hull_cannot_honor_is_refused_by_name() {
        let table = [
            Refusal {
                what: "real-time runtime",
                text: resources(r#"{"cpu": {"realtimeRuntime": 950000}}"#),
                message: "config.json: 'linux.resources.cpu.realtimeRuntime' is set, and Hull cannot honor it: cgroup v2 has no real-time group budget, and the kernel has none for a container.",
            },
            Refusal {
                what: "real-time period",
                text: resources(r#"{"cpu": {"realtimePeriod": 1000000}}"#),
                message: "config.json: 'linux.resources.cpu.realtimePeriod' is set, and Hull cannot honor it: cgroup v2 has no real-time group budget, and the kernel has none for a container.",
            },
            Refusal {
                what: "oom killer off",
                text: resources(r#"{"memory": {"disableOOMKiller": true}}"#),
                message: "config.json: 'linux.resources.memory.disableOOMKiller' is set, and Hull cannot honor it: the kernel ends a process that passes its domain's memory limit, and that cannot be turned off.",
            },
            Refusal {
                what: "huge pages",
                text: resources(r#"{"hugepageLimits": [{"pageSize": "2MB", "limit": 1}]}"#),
                message: "config.json: 'linux.resources.hugepageLimits' is set, and Hull cannot honor it: the kernel has no huge page limit for a container.",
            },
            Refusal {
                what: "rdma",
                text: resources(r#"{"rdma": {"mlx5_1": {"hcaHandles": 3}}}"#),
                message: "config.json: 'linux.resources.rdma' is set, and Hull cannot honor it: the kernel has no RDMA limit for a container.",
            },
            Refusal {
                what: "net_cls",
                text: resources(r#"{"network": {"classID": 1048577}}"#),
                message: "config.json: 'linux.resources.network' is set, and Hull cannot honor it: the kernel has no network class or priority for a container.",
            },
            Refusal {
                what: "raw cgroup values",
                text: resources(r#"{"unified": {"memory.high": "1"}}"#),
                message: "config.json: 'linux.resources.unified' is set, and Hull cannot honor it: Hull writes no cgroup files, so use the fields of 'linux.resources' it supports.",
            },
            Refusal {
                what: "intel rdt",
                text: with_linux(r#"{"intelRdt": {"closID": "x"}}"#),
                message: "config.json: 'linux.intelRdt' is set, and Hull cannot honor it: the kernel has no Resource Director Technology groups.",
            },
            Refusal {
                what: "32-bit personality",
                text: with_linux(r#"{"personality": {"domain": "LINUX32"}}"#),
                message: "config.json: 'linux.personality' is set, and Hull cannot honor it: Hull runs 64-bit Linux programs only, so the only personality is 'LINUX' with no flags.",
            },
            Refusal {
                what: "mount label",
                text: with_linux(r#"{"mountLabel": "system_u:object_r:svirt_sandbox_file_t:s0"}"#),
                message: "config.json: 'linux.mountLabel' is set, and Hull cannot honor it: Dukovo has no SELinux labels; leave it empty or use 'unconfined'.",
            },
            Refusal {
                what: "selinux label",
                text: process(r#", "selinuxLabel": "system_u:system_r:container_t:s0""#),
                message: "config.json: 'process.selinuxLabel' is set, and Hull cannot honor it: Dukovo has no SELinux or AppArmor labels; leave it empty or use 'unconfined'.",
            },
            Refusal {
                what: "apparmor profile",
                text: process(r#", "apparmorProfile": "docker-default""#),
                message: "config.json: 'process.apparmorProfile' is set, and Hull cannot honor it: Dukovo has no SELinux or AppArmor labels; leave it empty or use 'unconfined'.",
            },
            Refusal {
                what: "time namespace",
                text: with_linux(r#"{"namespaces": [{"type": "pid"}, {"type": "time"}]}"#),
                message: "config.json: 'linux.namespaces[1]' is set, and Hull cannot honor it: it asks for a 'time' namespace, and the kernel has one clock for every container.",
            },
            Refusal {
                what: "time offsets",
                text: with_linux(r#"{"timeOffsets": {"monotonic": {"secs": 1}}}"#),
                message: "config.json: 'linux.timeOffsets' is set, and Hull cannot honor it: it belongs to a 'time' namespace, and the kernel has one clock for every container.",
            },
            Refusal {
                what: "namespace path that is not of a process",
                text: with_linux(
                    r#"{"namespaces": [{"type": "network", "path": "/var/run/netns/blue"}]}"#,
                ),
                message: "config.json: 'linux.namespaces[0]' is set, and Hull cannot honor it: its path '/var/run/netns/blue' is not a path Hull can join: a namespace is joined by a path of the form /proc/PID/ns/NAME or /proc/self/ns/NAME.",
            },
            Refusal {
                what: "mount namespace path",
                text: with_linux(
                    r#"{"namespaces": [{"type": "mount", "path": "/proc/1/ns/mnt"}]}"#,
                ),
                message: "config.json: 'linux.namespaces[0]' is set, and Hull cannot honor it: Hull sets up a container's root in a mount namespace of its own or its maker's, and cannot set one up inside another process's; leave the path out, or the type.",
            },
            Refusal {
                what: "sysctl",
                text: with_linux(
                    r#"{"sysctl": {"net.ipv4.ip_forward": "1", "kernel.msgmax": "8192"}}"#,
                ),
                message: "config.json: 'linux.sysctl' is set, and Hull cannot honor it: Hull sets the kernel parameters 'net.ipv4.ip_forward', 'net.ipv4.ip_local_port_range', 'net.ipv4.ip_unprivileged_port_start', 'net.ipv4.ping_group_range' for a container, and no other, so remove 'kernel.msgmax'.",
            },
            Refusal {
                what: "network devices",
                text: with_linux(r#"{"netDevices": {"eth0": {}}}"#),
                message: "config.json: 'linux.netDevices' is set, and Hull cannot honor it: Hull cannot move a network device into a container.",
            },
            Refusal {
                what: "memory policy",
                text: with_linux(r#"{"memoryPolicy": {"mode": "MPOL_BIND"}}"#),
                message: "config.json: 'linux.memoryPolicy' is set, and Hull cannot honor it: the kernel has no NUMA memory policy.",
            },
            Refusal {
                what: "scheduler",
                text: process(r#", "scheduler": {"policy": "SCHED_FIFO"}"#),
                message: "config.json: 'process.scheduler' is set, and Hull cannot honor it: Hull sets no scheduling policy for a process.",
            },
            Refusal {
                what: "io priority",
                text: process(r#", "ioPriority": {"class": "IOPRIO_CLASS_BE", "priority": 4}"#),
                message: "config.json: 'process.ioPriority' is set, and Hull cannot honor it: Hull sets no disk priority for a process.",
            },
            Refusal {
                what: "cpu affinity",
                text: process(r#", "execCPUAffinity": {"initial": "0"}"#),
                message: "config.json: 'process.execCPUAffinity' is set, and Hull cannot honor it: Hull gives one process no CPUs of its own; linux.resources.cpu.cpus gives the container's.",
            },
            Refusal {
                what: "windows section",
                text: config(r#", "windows": {}"#),
                message: "config.json: 'windows' is set, and Hull cannot honor it: Hull runs Linux containers, which use the 'linux' section.",
            },
            Refusal {
                what: "mount that maps ids",
                text: config(
                    r#", "mounts": [{"destination": "/data", "type": "bind", "source": "/d", "uidMappings": [{"containerID": 0, "hostID": 1, "size": 1}]}]"#,
                ),
                message: "config.json: 'mounts[0]' is set, and Hull cannot honor it: '/data' maps its ids, and Hull cannot map the ids of one mount.",
            },
            Refusal {
                what: "idmap option",
                text: config(
                    r#", "mounts": [{"destination": "/data", "type": "bind", "source": "/d", "options": ["rbind", "idmap"]}]"#,
                ),
                message: "config.json: 'mounts[0]' is set, and Hull cannot honor it: '/data' has the option 'idmap', and Hull cannot map the ids of one mount.",
            },
            Refusal {
                what: "mount type",
                text: config(
                    r#", "mounts": [{"destination": "/merged", "type": "overlay", "source": "overlay"}]"#,
                ),
                message: "config.json: 'mounts[0]' is set, and Hull cannot honor it: '/merged' has the type 'overlay', and Hull mounts proc, sysfs, tmpfs, devpts, mqueue, cgroup and bind mounts only; bind a folder instead.",
            },
        ];
        for case in table {
            assert_eq!(refusal(&case.text), case.message, "{}", case.what);
        }
    }

    #[test]
    fn a_value_that_is_wrong_is_refused_by_name() {
        let table = [
            (
                with_linux(r#"{"namespaces": [{"type": "pid"}, {"type": "pid"}]}"#),
                "config.json: 'linux.namespaces[1]' repeats the type 'pid'.",
            ),
            (
                with_linux(r#"{"namespaces": [{"type": "fruit"}]}"#),
                "config.json: 'linux.namespaces[0]' names the type 'fruit', which no namespace has.",
            ),
            (
                with_linux(r#"{"uidMappings": [{"containerID": 0, "hostID": 1000, "size": 1}]}"#),
                "config.json: 'linux.uidMappings' is set, and the container has no 'user' namespace to apply it to.",
            ),
            (
                with_linux(r#"{"namespaces": [{"type": "user"}]}"#),
                "config.json: 'linux.uidMappings' is empty, and a 'user' namespace needs at least one range.",
            ),
            (
                config(r#", "hostname": "box""#),
                "config.json: 'hostname' is set, and the container has no 'uts' namespace to hold it.",
            ),
            (
                with_linux(r#"{"rootfsPropagation": "sideways"}"#),
                "config.json: 'linux.rootfsPropagation' is 'sideways', and mount(2) knows shared, slave, private, unbindable, rshared, rslave, rprivate, runbindable.",
            ),
            (
                resources(r#"{"memory": {"limit": 100}}"#),
                "config.json: 'linux.resources.memory.limit' is 100 bytes, below one page of 4096.",
            ),
            (
                resources(r#"{"memory": {"limit": -5}}"#),
                "config.json: 'linux.resources.memory.limit' is -5, and the only negative value is -1, for no limit.",
            ),
            (
                resources(r#"{"pids": {"limit": -2}}"#),
                "config.json: 'linux.resources.pids.limit' is -2, and the only negative value is -1, for no limit.",
            ),
            (
                resources(r#"{"blockIO": {"weight": 5}}"#),
                "config.json: 'linux.resources.blockIO.weight' is 5, and Linux takes 10 to 1000.",
            ),
            (
                process(r#", "rlimits": [{"type": "RLIMIT_FOO", "hard": 1, "soft": 1}]"#),
                "config.json: 'process.rlimits[0]' has the type 'RLIMIT_FOO', which getrlimit(2) does not have.",
            ),
            (
                process(
                    r#", "rlimits": [{"type": "RLIMIT_NOFILE", "hard": 9, "soft": 9}, {"type": "RLIMIT_NOFILE", "hard": 9, "soft": 9}]"#,
                ),
                "config.json: 'process.rlimits[1]' repeats the type 'RLIMIT_NOFILE'.",
            ),
            (
                process(r#", "rlimits": [{"type": "RLIMIT_CORE", "hard": 1, "soft": 2}]"#),
                "config.json: 'process.rlimits[0]' has a soft limit of 2 above its hard limit of 1.",
            ),
            (
                process(r#", "env": ["PATH"]"#),
                "config.json: 'process.env' has the entry 'PATH' with no '='.",
            ),
            (
                process(r#", "oomScoreAdj": 2000"#),
                "config.json: 'process.oomScoreAdj' is outside -1000 to 1000.",
            ),
            (
                process("").replace(r#""cwd": "/""#, r#""cwd": "work""#),
                "config.json: 'process.cwd' is not an absolute path.",
            ),
            (
                process("").replace(r#""args": ["sh"]"#, r#""args": []"#),
                "config.json: 'process.args' is empty, and a container needs a program to run.",
            ),
            (
                config(r#", "hooks": {"poststop": [{"path": "bin/true"}]}"#),
                "config.json: 'hooks.poststop[0]' has a path that is not absolute.",
            ),
            (
                config(r#", "hooks": {"prestart": [{"path": "/bin/true", "timeout": 0}]}"#),
                "config.json: 'hooks.prestart[0]' has a timeout that is not above 0 seconds.",
            ),
            (
                with_linux(r#"{"devices": [{"path": "/dev/x", "type": "c", "minor": 1}]}"#),
                "config.json: 'linux.devices[0]' has no major number.",
            ),
            (
                with_linux(r#"{"maskedPaths": ["proc/kcore"]}"#),
                "config.json: 'linux.maskedPaths[0]' is 'proc/kcore', which is not an absolute path.",
            ),
            (
                config(
                    r#", "mounts": [{"destination": "/d", "type": "bind", "options": ["rbind"]}]"#,
                ),
                "config.json: 'mounts[0]' binds '/d' and has no source.",
            ),
            (
                config(
                    r#", "mounts": [{"destination": "/d", "source": "/s", "options": ["bind", "shiny"]}]"#,
                ),
                "config.json: 'mounts[0]' binds '/d' with the option 'shiny', which no mount takes.",
            ),
        ];
        for (text, message) in table {
            assert_eq!(refusal(&text), message);
        }
    }

    #[test]
    fn fields_that_say_nothing_are_not_refused() {
        // Podman and runc write empty or zero values for what they leave unset.
        let text = with_linux(
            r#"{"resources": {"cpu": {"quota": 0, "period": 0, "cpus": "", "idle": 0},
                              "hugepageLimits": [], "rdma": {}, "unified": {},
                              "devices": [{"allow": false, "access": "rwm"}]},
                "personality": {"domain": "LINUX"}, "mountLabel": "unconfined"}"#,
        );
        let plan = planned(&text).unwrap();
        // An idle of 0 is a setting: it takes a domain out of the idle class.
        let cpu = CpuLimits { idle: Some(false), ..CpuLimits::default() };
        assert_eq!(plan.limits, Limits { cpu, ..Limits::default() });
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
    }

    fn space(segment: &str) -> Network {
        Network::Space { segment: Some(segment.into()), publish: Vec::new() }
    }

    #[test]
    fn namespaces_decide_the_network() {
        let own = with_linux(r#"{"namespaces": [{"type": "network"}, {"type": "pid"}]}"#);
        let plan = planned(&own).unwrap();
        assert_eq!(plan.network, space("default"));
        assert_eq!(plan.namespaces.pid, Membership::New);
        assert_eq!(plan.namespaces.ipc, Membership::Maker);
        let host = with_linux(r#"{"namespaces": [{"type": "pid"}]}"#);
        assert_eq!(planned(&host).unwrap().network, Network::Host);
        // An empty path is none, as runc reads it.
        let empty = with_linux(r#"{"namespaces": [{"type": "network", "path": ""}]}"#);
        assert_eq!(planned(&empty).unwrap().network, space("default"));
    }

    #[test]
    fn a_type_left_out_is_the_makers_and_one_named_is_new() {
        let plan = planned(&config("")).unwrap();
        let namespaces = plan.namespaces;
        for membership in [
            namespaces.pid,
            namespaces.ipc,
            namespaces.uts,
            namespaces.mount,
            namespaces.cgroup,
            namespaces.user,
        ] {
            assert_eq!(membership, Membership::Maker);
        }
        let all = NAMESPACES.map(|kind| format!(r#"{{"type": "{kind}"}}"#)).join(",");
        let plan = planned(&with_linux(&format!(
            r#"{{"namespaces": [{all}], "uidMappings": [{{"containerID": 0, "hostID": 1, "size": 1}}],
                "gidMappings": [{{"containerID": 0, "hostID": 1, "size": 1}}]}}"#
        )))
        .unwrap();
        let namespaces = plan.namespaces;
        for membership in [
            namespaces.pid,
            namespaces.ipc,
            namespaces.uts,
            namespaces.mount,
            namespaces.cgroup,
            namespaces.user,
        ] {
            assert_eq!(membership, Membership::New);
        }
        assert_eq!(plan.network, space("default"));
    }

    /// A file that names one namespace by `path`.
    fn with_path(kind: &str, path: &str) -> String {
        with_linux(&format!(r#"{{"namespaces": [{{"type": "{kind}", "path": "{path}"}}]}}"#))
    }

    #[test]
    fn a_path_names_the_process_whose_namespace_the_container_joins() {
        for kind in ["pid", "user", "uts", "ipc", "cgroup"] {
            let plan = planned(&with_path(kind, &format!("/proc/77/ns/{kind}"))).unwrap();
            let namespaces = plan.namespaces;
            let member = match kind {
                "pid" => namespaces.pid,
                "user" => namespaces.user,
                "ipc" => namespaces.ipc,
                "cgroup" => namespaces.cgroup,
                _ => namespaces.uts,
            };
            assert_eq!(member, Membership::Of(77), "{kind}");
            assert_eq!(plan.network, Network::Host);
        }
        let net = planned(&with_path("network", "/proc/77/ns/net")).unwrap();
        assert_eq!(net.network, Network::Join(77));
        // `self` is the process that plans.
        let own = planned(&with_path("network", "/proc/self/ns/net")).unwrap();
        assert_eq!(own.network, Network::Join(4242));
        let own = planned(&with_path("pid", "/proc/self/ns/pid")).unwrap();
        assert_eq!(own.namespaces.pid, Membership::Of(4242));
    }

    #[test]
    fn a_path_whose_name_is_another_types_is_refused_for_every_type() {
        // runtime-tools' linux_ns_path_type: the link of another type.
        for (kind, wrong) in [
            ("cgroup", "ipc"),
            ("ipc", "mnt"),
            ("mount", "net"),
            ("network", "pid"),
            ("pid", "user"),
            ("user", "uts"),
            ("uts", "cgroup"),
        ] {
            let message = refusal(&with_path(kind, &format!("/proc/self/ns/{wrong}")));
            assert!(
                message.starts_with(&format!(
                    "config.json: 'linux.namespaces[0]' has the path '/proc/self/ns/{wrong}', \
                     which does not match: it is the process's '{wrong}' namespace, and the \
                     type is '{kind}'"
                )),
                "{kind}: {message}"
            );
        }
        // The type's own link in the wrong spelling is no link either.
        let message = refusal(&with_path("network", "/proc/self/ns/network"));
        assert!(
            message.contains("'network' is no namespace's name, and the type 'network' is 'net'")
        );
        let message = refusal(&with_path("mount", "/proc/self/ns/mount"));
        assert!(message.contains("the type 'mount' is 'mnt'"), "{message}");
        let message = refusal(&with_path("uts", "/proc/self/ns/time"));
        assert!(message.contains("it is the process's 'time' namespace"), "{message}");
    }

    #[test]
    fn a_path_that_is_not_a_processs_namespace_link_is_refused() {
        for path in [
            "/var/run/netns/blue",
            "ns/net",
            "/proc/ns/net",
            "/proc/77/net",
            "/proc/77/ns/net/x",
            "/proc/77/ns/",
            "/proc//ns/net",
            "/proc/thread-self/ns/net",
            "/proc/abc/ns/net",
            "/proc/077/ns/net",
            "/proc/+7/ns/net",
            "/proc/0/ns/net",
            "/proc/99999999999999999999999/ns/net",
            "/proc/77/ns/net/",
        ] {
            let message = refusal(&with_path("network", path));
            assert!(
                message.starts_with("config.json: 'linux.namespaces[0]' "),
                "{path}: {message}"
            );
            assert!(message.contains(path), "{path}: {message}");
        }
    }

    #[test]
    fn a_namespace_link_gives_its_process_and_name() {
        assert_eq!(namespace_link("/proc/4242/ns/net", 7), Ok((4242, "net")));
        assert_eq!(namespace_link("/proc/self/ns/user", 7), Ok((7, "user")));
        let refused = namespace_link("/proc/077/ns/net", 7).unwrap_err();
        assert_eq!(
            refused,
            "its path '/proc/077/ns/net' names '077' for a process, and a path is of the form \
             /proc/PID/ns/NAME or /proc/self/ns/NAME"
        );
        let refused = namespace_link("/var/run/netns/blue", 7).unwrap_err();
        assert!(refused.starts_with("its path '/var/run/netns/blue' is not a path Hull can join"));
    }

    #[test]
    fn a_mount_namespace_path_is_refused_with_its_reason() {
        let message = refusal(&with_path("mount", "/proc/77/ns/mnt"));
        assert_eq!(
            message,
            "config.json: 'linux.namespaces[0]' is set, and Hull cannot honor it: Hull sets up \
             a container's root in a mount namespace of its own or its maker's, and cannot set \
             one up inside another process's; leave the path out, or the type."
        );
        // A path of another process's own is refused the same: the type is
        // what Hull cannot join.
        let own = refusal(&with_path("mount", "/proc/self/ns/mnt"));
        assert_eq!(own, message);
    }

    #[test]
    fn a_user_namespace_joined_has_a_map_of_its_own_and_takes_no_ranges() {
        let joined = planned(&with_path("user", "/proc/77/ns/user")).unwrap();
        assert_eq!(joined.namespaces.user, Membership::Of(77));
        assert!(joined.id_maps.namespace);
        assert!(joined.id_maps.users.is_empty() && joined.id_maps.groups.is_empty());
        for field in ["uidMappings", "gidMappings"] {
            let linux = format!(
                r#"{{"namespaces": [{{"type": "user", "path": "/proc/77/ns/user"}}],
                    "{field}": [{{"containerID": 0, "hostID": 1, "size": 1}}]}}"#
            );
            let message = refusal(&with_linux(&linux));
            assert_eq!(
                message,
                format!(
                    "config.json: 'linux.{field}' is set, and the container joins an existing \
                     'user' namespace, whose map is its own."
                )
            );
        }
    }

    #[test]
    fn a_uts_namespace_joined_keeps_its_names() {
        let linux = r#"{"namespaces": [{"type": "uts", "path": "/proc/77/ns/uts"}]}"#;
        let named = |field: &str| {
            format!(
                r#"{{"ociVersion": "1.3.0", "process": {{"cwd": "/", "args": ["sh"]}},
                "root": {{"path": "rootfs"}}, "{field}": "box", "linux": {linux}}}"#
            )
        };
        for field in ["hostname", "domainname"] {
            assert_eq!(
                refusal(&named(field)),
                format!(
                    "config.json: '{field}' is set, and the container joins an existing 'uts' \
                     namespace, whose names are not Hull's to change."
                )
            );
        }
        assert!(planned(&with_linux(linux)).is_ok());
    }

    /// A file with a network of its own and `annotations` as given.
    fn with_annotations(annotations: &str) -> String {
        config(&format!(
            r#", "linux": {{"namespaces": [{{"type": "network"}}]}}, "annotations": {annotations}"#
        ))
    }

    fn port(host: u16, container: u16, protocol: Protocol) -> Publish {
        Publish { host, container, protocol, address: None }
    }

    #[test]
    fn the_annotations_name_the_segment_and_the_ports_of_a_network_of_its_own() {
        let plan = planned(&with_annotations(
            r#"{"org.dukovo.hull.network": "lab",
                "org.dukovo.hull.ports": "8080:80/tcp,5353:53/udp,9000:9000"}"#,
        ))
        .unwrap();
        assert_eq!(
            plan.network,
            Network::Space {
                segment: Some("lab".into()),
                publish: vec![
                    port(8080, 80, Protocol::Tcp),
                    port(5353, 53, Protocol::Udp),
                    port(9000, 9000, Protocol::Tcp),
                ],
            }
        );
        // They stay the annotations of the file, which `state` shows.
        assert_eq!(plan.annotations["org.dukovo.hull.network"], "lab");
        let plain = planned(&with_annotations(r#"{"org.dukovo.hull.network": ""}"#)).unwrap();
        assert_eq!(plain.network, space("default"));
        let no_ports = planned(&with_annotations(r#"{"org.dukovo.hull.ports": ""}"#)).unwrap();
        assert_eq!(no_ports.network, space("default"));
        let absent = planned(&with_annotations(r#"{"org.dukovo.hull.x": "y"}"#)).unwrap();
        assert_eq!(absent.network, space("default"));
    }

    #[test]
    fn the_annotation_none_is_a_space_on_no_segment() {
        let alone = planned(&with_annotations(r#"{"org.dukovo.hull.network": "none"}"#)).unwrap();
        assert_eq!(alone.network, Network::Space { segment: None, publish: Vec::new() });
        let published = planned(&with_annotations(
            r#"{"org.dukovo.hull.network": "none", "org.dukovo.hull.ports": "8080:80"}"#,
        ))
        .unwrap();
        assert_eq!(
            published.network,
            Network::Space { segment: None, publish: vec![port(8080, 80, Protocol::Tcp)] }
        );
        // Only the whole word: a name that starts with it names a segment.
        let named = planned(&with_annotations(r#"{"org.dukovo.hull.network": "none2"}"#)).unwrap();
        assert_eq!(named.network, space("none2"));
        assert_eq!(
            check_segment("none").unwrap_err(),
            "is 'none', which is kept for a container on no segment"
        );
    }

    #[test]
    fn a_segment_or_port_the_kernel_would_refuse_is_refused_by_the_annotation() {
        for (key, value, says) in [
            ("network", "sixteen-letters-x", "no name of a segment"),
            ("network", "a b", "no name of a segment"),
            ("network", "a/b", "no name of a segment"),
            ("ports", "8080", "is not HOST:CONTAINER"),
            ("ports", "8080:80/sctp", "has a protocol that is neither tcp nor udp"),
            ("ports", "0:80", "has '0' for a port"),
            ("ports", "8080:65536", "has '65536' for a port"),
            ("ports", "web:80", "has 'web' for a port"),
            ("ports", "8080:80,8080:81", "publishes tcp port 8080 twice"),
            ("ports", "8080:80/tcp,8080:80/tcp", "publishes tcp port 8080 twice"),
        ] {
            let message =
                refusal(&with_annotations(&format!(r#"{{"org.dukovo.hull.{key}": "{value}"}}"#)));
            assert!(
                message.starts_with(&format!(
                    "config.json: 'annotations[\"org.dukovo.hull.{key}\"]' "
                )),
                "{key} {value}: {message}"
            );
            assert!(message.contains(says), "{key} {value}: {message}");
        }
        // The same port of the other protocol is another port.
        assert!(
            planned(&with_annotations(r#"{"org.dukovo.hull.ports": "53:53/tcp,53:53/udp"}"#))
                .is_ok()
        );
    }

    #[test]
    fn the_annotations_need_a_network_of_the_containers_own() {
        for linux in [
            r#"{"namespaces": [{"type": "pid"}]}"#,
            r#"{"namespaces": [{"type": "network", "path": "/proc/77/ns/net"}]}"#,
        ] {
            for key in ["network", "ports"] {
                let text = config(&format!(
                    r#", "linux": {linux}, "annotations": {{"org.dukovo.hull.{key}": "x:1"}}"#
                ));
                assert_eq!(
                    refusal(&text),
                    format!(
                        "config.json: 'annotations[\"org.dukovo.hull.{key}\"]' is set, and the \
                         container has no 'network' namespace of its own to put on a segment or \
                         to publish ports of."
                    )
                );
            }
        }
        // Another annotation is only kept.
        let other = config(r#", "annotations": {"org.example.key": "x"}"#);
        assert_eq!(planned(&other).unwrap().network, Network::Host);
    }

    #[test]
    fn without_a_user_namespace_the_process_s_numbers_stand_for_the_person_s_own() {
        let plan = planned(&config("")).unwrap();
        assert!(!plan.id_maps.namespace);
        assert_eq!(plan.id_maps.users, [IdRange { inside: 0, outside: 1000, size: 1 }]);
        assert_eq!(plan.id_maps.groups, [IdRange { inside: 0, outside: 1001, size: 1 }]);

        // runtime-tools' process_user: user 10, group 10, other group 5.
        let user = r#"{"ociVersion": "1.3.0",
            "process": {"cwd": "/", "args": ["sh"],
                        "user": {"uid": 10, "gid": 10, "additionalGids": [5, 10, 5]}},
            "root": {"path": "rootfs"}}"#;
        let plan = planned(user).unwrap();
        assert_eq!(plan.id_maps.users, [IdRange { inside: 10, outside: 1000, size: 1 }]);
        assert_eq!(
            plan.id_maps.groups,
            [
                IdRange { inside: 10, outside: 1001, size: 1 },
                IdRange { inside: 5, outside: OVERFLOW_ID, size: 1 },
            ]
        );
    }

    #[test]
    fn without_a_user_namespace_root_s_container_has_linux_s_first_map() {
        let root = Ids { uid: 0, gid: 0, ..OWN };
        let user = r#"{"ociVersion": "1.3.0",
            "process": {"cwd": "/", "args": ["nginx"],
                        "user": {"uid": 101, "gid": 101, "additionalGids": [5]}},
            "root": {"path": "rootfs"}}"#;
        let plan = from_json(user.as_bytes(), root).unwrap();
        let all = [IdRange { inside: 0, outside: 0, size: u32::MAX }];
        assert!(!plan.id_maps.namespace);
        assert_eq!(plan.id_maps.users, all);
        assert_eq!(plan.id_maps.groups, all);
    }

    #[test]
    fn a_user_namespace_takes_the_files_maps() {
        let text = with_linux(
            r#"{"namespaces": [{"type": "user"}],
                "uidMappings": [{"containerID": 0, "hostID": 1000, "size": 1},
                                {"containerID": 1, "hostID": 100000, "size": 65535}],
                "gidMappings": [{"containerID": 0, "hostID": 1001, "size": 1}]}"#,
        );
        let plan = planned(&text).unwrap();
        assert!(plan.id_maps.namespace && plan.namespaces.user.is_new());
        assert_eq!(
            plan.id_maps.users,
            [
                IdRange { inside: 0, outside: 1000, size: 1 },
                IdRange { inside: 1, outside: 100_000, size: 65535 },
            ]
        );
        assert_eq!(plan.id_maps.groups, [IdRange { inside: 0, outside: 1001, size: 1 }]);
    }

    #[test]
    fn map_ranges_that_overlap_or_run_past_the_numbers_are_refused() {
        let user = |mappings: &str| {
            with_linux(&format!(
                r#"{{"namespaces": [{{"type": "user"}}], "uidMappings": {mappings},
                     "gidMappings": [{{"containerID": 0, "hostID": 1, "size": 1}}]}}"#
            ))
        };
        assert_eq!(
            refusal(&user(
                r#"[{"containerID": 0, "hostID": 10, "size": 5}, {"containerID": 4, "hostID": 50, "size": 5}]"#
            )),
            "config.json: 'linux.uidMappings[1]' overlaps an earlier range."
        );
        assert_eq!(
            refusal(&user(
                r#"[{"containerID": 0, "hostID": 10, "size": 5}, {"containerID": 5, "hostID": 12, "size": 5}]"#
            )),
            "config.json: 'linux.uidMappings[1]' overlaps an earlier range."
        );
        assert_eq!(
            refusal(&user(r#"[{"containerID": 4294967295, "hostID": 0, "size": 2}]"#)),
            "config.json: 'linux.uidMappings[0]' runs past the largest number, 4294967295."
        );
        assert_eq!(
            refusal(&user(r#"[{"containerID": 0, "hostID": 0, "size": 0}]"#)),
            "config.json: 'linux.uidMappings[0]' has a size of 0."
        );
    }

    #[test]
    fn limits_come_from_the_resources_in_the_domains_terms() {
        let text = resources(
            r#"{"cpu": {"shares": 1024},
                "memory": {"limit": 67108864, "swap": 134217728},
                "pids": {"limit": 32},
                "blockIO": {"weight": 500,
                    "throttleReadBpsDevice": [{"major": 8, "minor": 0, "rate": 1000},
                                              {"major": 8, "minor": 16, "rate": 500}],
                    "throttleWriteBpsDevice": [{"major": 8, "minor": 0, "rate": 7}],
                    "throttleReadIOPSDevice": [{"major": 8, "minor": 0, "rate": 30}],
                    "throttleWriteIOPSDevice": [{"major": 8, "minor": 0, "rate": 0}]}}"#,
        );
        let plan = planned(&text).unwrap();
        assert_eq!(
            plan.limits,
            Limits {
                cpu_weight: Some(100),
                memory_pages: Some(16384),
                threads: Some(32),
                cpu: CpuLimits::default(),
                io: IoLimits {
                    weight: Some(1 + 490 * 9999 / 990),
                    read_bytes: Some(1500),
                    write_bytes: Some(7),
                    read_ios: Some(30),
                    write_ios: Some(0),
                },
            }
        );
        assert_eq!(
            plan.notes,
            [
                "linux.resources.memory.swap is ignored: a domain has no swap, so the memory limit is all it has"
            ]
        );
    }

    #[test]
    fn limits_of_minus_one_are_no_limit() {
        let text = resources(r#"{"memory": {"limit": -1}, "pids": {"limit": -1}}"#);
        let limits = planned(&text).unwrap().limits;
        assert_eq!((limits.memory_pages, limits.threads), (Some(NO_LIMIT), Some(NO_THREADS)));
        // Which `update` tells from limits that were not given.
        let limits = planned(&resources("{}")).unwrap().limits;
        assert_eq!((limits.memory_pages, limits.threads), (None, None));
    }

    #[test]
    fn a_pids_limit_of_zero_is_a_limit() {
        let plan = planned(&resources(r#"{"pids": {"limit": 0}}"#)).unwrap();
        assert_eq!(plan.limits.threads, Some(0));
    }

    fn cpu_limits(fragment: &str) -> CpuLimits {
        planned(&resources(&format!(r#"{{"cpu": {fragment}}}"#))).unwrap().limits.cpu
    }

    fn cpu_refusal(fragment: &str) -> String {
        planned(&resources(&format!(r#"{{"cpu": {fragment}}}"#))).unwrap_err().to_string()
    }

    #[test]
    fn a_quota_period_and_burst_in_microseconds_become_nanoseconds() {
        let cpu = cpu_limits(r#"{"quota": 50000, "period": 100000, "burst": 20000}"#);
        assert_eq!(
            (cpu.quota_ns, cpu.period_ns, cpu.burst_ns, cpu.idle),
            (Some(50_000_000), Some(100_000_000), Some(20_000_000), None)
        );
    }

    #[test]
    fn a_quota_of_minus_one_takes_the_cap_away_and_zero_or_none_leaves_it() {
        assert_eq!(cpu_limits(r#"{"quota": -1}"#).quota_ns, Some(NO_QUOTA));
        assert_eq!(cpu_limits(r#"{"quota": 0}"#).quota_ns, None);
        assert_eq!(cpu_limits(r#"{"shares": 512}"#).quota_ns, None);
        assert_eq!(cpu_limits(r#"{"period": 0}"#).period_ns, None);
        assert_eq!(cpu_limits(r#"{"burst": 0}"#).burst_ns, Some(0));
    }

    #[test]
    fn a_quota_the_kernel_would_refuse_for_its_range_is_the_kernels_to_refuse() {
        let cpu = cpu_limits(r#"{"quota": 500, "period": 500, "burst": 9}"#);
        assert_eq!((cpu.quota_ns, cpu.period_ns), (Some(500_000), Some(500_000)));
        assert_eq!(cpu_limits(r#"{"period": 2000000}"#).period_ns, Some(2_000_000_000));
    }

    #[test]
    fn a_quota_below_minus_one_or_too_large_to_count_in_nanoseconds_is_refused() {
        assert_eq!(
            cpu_refusal(r#"{"quota": -5}"#),
            "config.json: 'linux.resources.cpu.quota' is -5, and the only negative value is -1, for no quota."
        );
        assert_eq!(
            cpu_refusal(r#"{"quota": 9223372036854775807}"#),
            "config.json: 'linux.resources.cpu.quota' is 9223372036854775807 microseconds, which is too many."
        );
        assert_eq!(
            cpu_refusal(r#"{"period": 18446744073709551615}"#),
            "config.json: 'linux.resources.cpu.period' is 18446744073709551615 microseconds, which is too many."
        );
        assert_eq!(
            cpu_refusal(r#"{"burst": 18446744073709551615}"#),
            "config.json: 'linux.resources.cpu.burst' is 18446744073709551615 microseconds, which is too many."
        );
    }

    #[test]
    fn idle_is_zero_or_one() {
        assert_eq!(cpu_limits(r#"{"idle": 0}"#).idle, Some(false));
        assert_eq!(cpu_limits(r#"{"idle": 1}"#).idle, Some(true));
        assert_eq!(cpu_limits("{}").idle, None);
        assert_eq!(
            cpu_refusal(r#"{"idle": 2}"#),
            "config.json: 'linux.resources.cpu.idle' is 2, and it is 0 or 1."
        );
        assert_eq!(
            cpu_refusal(r#"{"idle": -1}"#),
            "config.json: 'linux.resources.cpu.idle' is -1, and it is 0 or 1."
        );
    }

    #[test]
    fn real_time_budgets_stay_refused_with_the_reason_cgroup_v2_gives() {
        let why =
            "cgroup v2 has no real-time group budget, and the kernel has none for a container.";
        assert_eq!(
            cpu_refusal(r#"{"realtimeRuntime": 950000}"#),
            format!(
                "config.json: 'linux.resources.cpu.realtimeRuntime' is set, and Hull cannot honor it: {why}"
            )
        );
        assert_eq!(
            cpu_refusal(r#"{"realtimePeriod": 1000000}"#),
            format!(
                "config.json: 'linux.resources.cpu.realtimePeriod' is set, and Hull cannot honor it: {why}"
            )
        );
        assert_eq!(
            cpu_limits(r#"{"realtimeRuntime": 0, "realtimePeriod": 0}"#),
            CpuLimits::default()
        );
        assert_eq!(cpu_limits(r#"{"realtimeRuntime": -1}"#), CpuLimits::default());
    }

    #[test]
    fn cpus_and_mems_are_lists_and_empty_ones_leave_the_parents() {
        let cpu = cpu_limits(r#"{"cpus": "5,0-2", "mems": "1"}"#);
        let (cpus, mems) = (cpu.cpus.unwrap(), cpu.mems.unwrap());
        assert_eq!((cpus.text.as_str(), cpus.list.to_string().as_str()), ("5,0-2", "0-2,5"));
        assert_eq!(mems.list.nodes_word(), 0b10);
        let none = cpu_limits(r#"{"cpus": "", "mems": ""}"#);
        assert_eq!((none.cpus, none.mems), (None, None));
        assert_eq!(
            cpu_refusal(r#"{"cpus": "0-"}"#),
            "config.json: 'linux.resources.cpu.cpus' is '0-', which is no list such as '0-2,5'."
        );
        assert_eq!(
            cpu_refusal(r#"{"mems": "a"}"#),
            "config.json: 'linux.resources.cpu.mems' is 'a', which is no list such as '0-2,5'."
        );
    }

    #[test]
    fn a_cap_over_the_domains_own_changes_only_what_is_given() {
        let own = CpuCap { quota_ns: 50_000_000, period_ns: 200_000_000, burst_ns: 1, idle: false };
        assert!(!CpuLimits::default().gives_cap());
        let cpus_only = CpuLimits { cpus: Requested::parse("0").unwrap(), ..CpuLimits::default() };
        assert!(!cpus_only.gives_cap());
        let idle = CpuLimits { idle: Some(true), ..CpuLimits::default() };
        assert!(idle.gives_cap());
        assert_eq!(idle.cap_over(own), CpuCap { idle: true, ..own });
        let quota = CpuLimits { quota_ns: Some(NO_QUOTA), ..CpuLimits::default() };
        assert_eq!(quota.cap_over(own), CpuCap { quota_ns: NO_QUOTA, ..own });
        let all = CpuLimits {
            quota_ns: Some(3),
            period_ns: Some(4),
            burst_ns: Some(0),
            idle: Some(true),
            ..CpuLimits::default()
        };
        assert_eq!(
            all.cap_over(own),
            CpuCap { quota_ns: 3, period_ns: 4, burst_ns: 0, idle: true }
        );
    }

    #[test]
    fn every_field_features_lists_for_cpu_is_taken_and_the_real_time_ones_are_not() {
        for field in CPU_FIELDS {
            let value = match field {
                "cpus" | "mems" => r#""0""#,
                _ => "1",
            };
            let fragment = format!(r#"{{"{field}": {value}}}"#);
            assert!(planned(&resources(&format!(r#"{{"cpu": {fragment}}}"#))).is_ok(), "{field}");
        }
        for field in ["realtimeRuntime", "realtimePeriod"] {
            assert!(!CPU_FIELDS.contains(&field));
        }
    }

    #[test]
    fn a_domain_nothing_was_set_on_has_no_cap_in_periods_of_100_ms() {
        let cap = CpuCap::default();
        assert_eq!(
            (cap.quota_ns, cap.period_ns, cap.burst_ns, cap.idle),
            (NO_QUOTA, 100_000_000, 0, false)
        );
    }

    #[test]
    fn cpu_shares_become_a_weight_as_runc_converts_them() {
        // The cases of runc's TestConvertCPUSharesToCgroupV2Value, and the
        // curve's neighbors.
        for (shares, weight) in [
            (1, 1),
            (2, 1),
            (3, 2),
            (1024, 100),
            (262_143, 10_000),
            (262_144, 10_000),
            (300_000, 10_000),
        ] {
            assert_eq!(cpu_weight(shares), weight, "{shares}");
        }
        let weights: Vec<u32> = (2..=262_144u64).step_by(997).map(cpu_weight).collect();
        assert!(weights.windows(2).all(|pair| pair[0] <= pair[1]), "the weight never falls");
    }

    #[test]
    fn zero_cpu_shares_set_no_weight() {
        let plan = planned(&resources(r#"{"cpu": {"shares": 0}}"#)).unwrap();
        assert_eq!(plan.limits.cpu_weight, None);
    }

    #[test]
    fn block_io_weights_span_the_cgroup_v2_range() {
        assert_eq!(io_weight(10), 1);
        assert_eq!(io_weight(1000), 10_000);
        assert_eq!(io_weight(100), 1 + 90 * 9999 / 990);
    }

    #[test]
    fn mounts_are_classified_in_order() {
        let text = config(
            r#", "mounts": [
                {"destination": "/proc", "type": "proc", "source": "proc"},
                {"destination": "/dev", "type": "tmpfs", "source": "tmpfs", "options": ["mode=755", "size=65536k"]},
                {"destination": "/dev/pts", "type": "devpts", "source": "devpts"},
                {"destination": "/dev/shm", "type": "tmpfs", "source": "shm", "options": ["size=65536k"]},
                {"destination": "/dev/mqueue", "type": "mqueue", "source": "mqueue"},
                {"destination": "/sys", "type": "sysfs", "source": "sysfs", "options": ["ro"]},
                {"destination": "/sys/fs/cgroup", "type": "cgroup", "source": "cgroup"},
                {"destination": "/data/../srv/", "type": "bind", "source": "data", "options": ["rbind", "ro", "rprivate"]},
                {"destination": "etc/hosts", "type": "none", "source": "/h", "options": ["bind"]}
            ]"#,
        );
        let kinds: Vec<(String, MountKind)> =
            planned(&text).unwrap().mounts.into_iter().map(|m| (m.destination, m.kind)).collect();
        let bind = |source: &str, recursive, read_only| MountKind::Bind {
            source: source.into(),
            recursive,
            read_only,
        };
        assert_eq!(
            kinds,
            [
                ("/proc".to_string(), MountKind::Proc),
                ("/dev".to_string(), MountKind::Tmpfs { size: 65536 << 10 }),
                ("/dev/pts".to_string(), MountKind::Devpts),
                ("/dev/shm".to_string(), MountKind::SharedMemory { size: 65536 << 10 }),
                ("/dev/mqueue".to_string(), MountKind::Mqueue),
                ("/sys".to_string(), MountKind::Sysfs),
                ("/sys/fs/cgroup".to_string(), MountKind::Cgroup2),
                ("/srv".to_string(), bind("data", true, true)),
                ("/etc/hosts".to_string(), bind("/h", false, false)),
            ]
        );
    }

    /// The plan of a container with a tmpfs of `options` at `destination`.
    fn with_tmpfs(destination: &str, options: &str) -> Result<Plan, ConfigError> {
        planned(&config(&format!(
            r#", "mounts": [{{"destination": "{destination}", "type": "tmpfs", "options": [{options}]}}]"#
        )))
    }

    #[test]
    fn a_tmpfs_holds_the_size_its_options_give() {
        for (options, size) in [
            (r#""rw", "size=1m""#, 1 << 20),
            (r#""size=65536k""#, 65536 << 10),
            (r#""size=67108864", "mode=1777""#, 64 << 20),
            (r#""size=1m", "size=2G""#, 2 << 30),
            // No limit of its own, as on Linux.
            (r#""size=0""#, 0),
            (r#""rw""#, 0),
        ] {
            let plan = with_tmpfs("/tmp", options).unwrap();
            assert_eq!(plan.mounts[0].kind, MountKind::Tmpfs { size }, "{options}");
            assert!(plan.notes.is_empty(), "{:?}", plan.notes);
            let plan = with_tmpfs("/dev/shm", options).unwrap();
            assert_eq!(plan.mounts[0].kind, MountKind::SharedMemory { size }, "{options}");
        }
        for options in [r#""size=""#, r#""size=-1""#, r#""size=much""#, r#""size=99999999999G""#] {
            let error = with_tmpfs("/tmp", options).unwrap_err();
            assert!(error.to_string().contains("which is no size"), "{error}");
        }
    }

    #[test]
    fn the_options_of_a_tmpfs_that_change_nothing_are_noted() {
        let options = r#""size=50%", "mode=700", "uid=5", "nr_inodes=10k", "huge=always", "ro""#;
        assert_eq!(
            with_tmpfs("/tmp", options).unwrap().notes,
            [
                "mounts[0]: 'size=50%' of /tmp is ignored: the size of a memory filesystem is \
                 in bytes",
                "mounts[0]: 'mode=700' of /tmp is ignored: the mode of a memory filesystem's \
                 folder is 1777",
                "mounts[0]: 'uid=5' of /tmp is ignored: the folder of a memory filesystem is \
                 root's",
                "mounts[0]: 'nr_inodes=10k' of /tmp is ignored: a memory filesystem's size is \
                 its one limit",
                "mounts[0]: 'huge=always' of /tmp is ignored: a memory filesystem has no such \
                 option",
            ]
        );
        // Every container's file has it.
        assert!(with_tmpfs("/dev", r#""mode=755""#).unwrap().notes.is_empty());
    }

    #[test]
    fn devices_and_paths_are_kept_cleaned() {
        let text = with_linux(
            r#"{"devices": [{"path": "/dev/fuse", "type": "c", "major": 10, "minor": 229, "fileMode": 438, "uid": 0, "gid": 0},
                            {"path": "/dev/ring", "type": "p"}],
                "maskedPaths": ["/proc/kcore", "/sys//firmware/"],
                "readonlyPaths": ["/proc/sys"]}"#,
        );
        let plan = planned(&text).unwrap();
        assert_eq!(
            plan.devices,
            [
                DevicePlan {
                    path: "/dev/fuse".into(),
                    kind: DeviceKind::Character,
                    major: 10,
                    minor: 229,
                    mode: Some(438),
                    uid: Some(0),
                    gid: Some(0),
                    write: true,
                },
                DevicePlan {
                    path: "/dev/ring".into(),
                    kind: DeviceKind::Fifo,
                    major: 0,
                    minor: 0,
                    mode: None,
                    uid: None,
                    gid: None,
                    write: true,
                },
            ]
        );
        assert_eq!(plan.masked_paths, ["/proc/kcore", "/sys/firmware"]);
        assert_eq!(plan.readonly_paths, ["/proc/sys"]);
    }

    #[test]
    fn the_devices_rules_decide_what_a_container_may_do_with_each() {
        let with = |rules: &str| {
            planned(&with_linux(&format!(
                r#"{{"devices": [{{"path": "/dev/disk", "type": "b", "major": 8, "minor": 1}}],
                    "resources": {{"devices": [{rules}]}}}}"#
            )))
            .unwrap()
        };
        let none = r#"{"allow": false, "access": "rwm"}"#;
        for (rules, write) in [
            (String::new(), true),
            (
                format!(
                    r#"{none}, {{"allow": true, "type": "b", "major": 8, "minor": 1, "access": "rwm"}}"#
                ),
                true,
            ),
            (
                format!(
                    r#"{none}, {{"allow": true, "type": "b", "major": 8, "minor": 1, "access": "r"}}"#
                ),
                false,
            ),
            (
                format!(
                    r#"{none}, {{"allow": true, "type": "b", "major": 8, "minor": -1, "access": "rm"}}"#
                ),
                false,
            ),
            (
                r#"{"allow": true, "type": "b", "major": 8, "minor": 1, "access": "r"}"#.into(),
                false,
            ),
            (r#"{"allow": false, "type": "a", "access": "w"}"#.into(), false),
            (r#"{"allow": false, "type": "b", "major": 8, "minor": 2}"#.into(), true),
        ] {
            let plan = with(&rules);
            assert_eq!(
                plan.devices.iter().map(|device| device.write).collect::<Vec<_>>(),
                [write],
                "{rules}"
            );
            assert!(plan.notes.is_empty(), "{rules}: {:?}", plan.notes);
        }
        // One the container may not read is left out, and a rule gives no
        // device that the list lacks.
        let other = r#"{"allow": true, "type": "c", "major": 8, "minor": 1, "access": "rwm"}"#;
        let plan = with(&format!("{none}, {other}"));
        assert!(plan.devices.is_empty());
        assert_eq!(
            plan.notes,
            [
                "linux.resources.devices allows a device that linux.devices does not have: a \
                 container has the devices of linux.devices and the defaults",
                "/dev/disk is left out: linux.resources.devices does not let the container read it",
            ]
        );
    }

    #[test]
    fn a_limit_on_a_mounts_files_that_no_view_keeps_is_noted() {
        let mounts = r#", "mounts": [
            {"destination": "/dev", "type": "tmpfs", "options": ["nosuid", "strictatime"]},
            {"destination": "/proc", "type": "proc", "options": ["nosuid", "noexec", "nodev"]},
            {"destination": "/plain", "source": "/s", "options": ["rbind", "ro"]},
            {"destination": "/data", "source": "/s", "options": ["rbind", "noexec", "ro", "rnosuid"]},
            {"destination": "/tmp", "type": "tmpfs", "options": ["nodev", "size=1m"]}]"#;
        assert_eq!(
            planned(&config(mounts)).unwrap().notes,
            ["mount options are ignored: noexec, rnosuid of /data; nodev of /tmp: programs, \
                 set-ID files, device nodes and links work in every place of a view"]
        );
        for option in UNKEPT_OPTIONS {
            assert!(!MOUNT_OPTIONS.contains(&option), "{option}");
        }
    }

    #[test]
    fn the_process_keeps_what_it_is_given() {
        let text = r#"{"ociVersion": "1.3.0", "root": {"path": "rootfs", "readonly": true},
                "hostname": "box", "domainname": "lab",
                "process": {
                    "terminal": true, "cwd": "/work", "args": ["sh", "-c", "id"],
                    "env": ["PATH=/bin", "TERM=xterm"],
                    "user": {"uid": 33, "gid": 34, "umask": 18, "additionalGids": [5, 6]},
                    "capabilities": {"bounding": ["CAP_KILL"], "effective": ["CAP_KILL", "CAP_FOO"]},
                    "rlimits": [{"type": "RLIMIT_NOFILE", "hard": 2048, "soft": 1024}],
                    "noNewPrivileges": true, "oomScoreAdj": 100},
                "annotations": {"a": "b"},
                "linux": {"namespaces": [{"type": "uts"}], "seccomp": {"defaultAction": "SCMP_ACT_ERRNO"},
                          "rootfsPropagation": "rslave"}}"#;
        let plan = planned(text).unwrap();
        assert!(plan.root_read_only);
        assert_eq!(plan.hostname.as_deref(), Some("box"));
        assert_eq!(plan.domainname.as_deref(), Some("lab"));
        let process = &plan.process;
        assert!(process.terminal && process.no_new_privileges);
        assert_eq!((process.cwd.as_str(), process.oom_score_adj), ("/work", Some(100)));
        assert_eq!(process.args, ["sh", "-c", "id"]);
        assert_eq!(process.env, ["PATH=/bin", "TERM=xterm"]);
        assert_eq!(
            process.user,
            User { uid: 33, gid: 34, umask: Some(18), additional_gids: vec![5, 6] }
        );
        assert_eq!(process.rlimits[0].kind, "RLIMIT_NOFILE");
        // The credentials are made of these: a name no one knows fails them.
        let sets = process.capabilities.as_ref().unwrap();
        assert_eq!(
            (&sets.bounding, &sets.effective),
            (&vec!["CAP_KILL".into()], &vec!["CAP_KILL".into()])
        );
        assert_eq!(plan.annotations["a"], "b");
        assert_eq!(plan.seccomp.unwrap()["defaultAction"], "SCMP_ACT_ERRNO");
        assert_eq!(
            plan.notes,
            [
                "linux.rootfsPropagation 'rslave' is ignored: nothing propagates between views",
                "process.capabilities names CAP_FOO which Linux does not have, and they are dropped",
            ]
        );
    }

    #[test]
    fn hooks_of_all_six_kinds_are_kept() {
        let hook = |name: &str| {
            format!(r#""{name}": [{{"path": "/bin/{name}", "args": ["{name}"], "timeout": 5}}]"#)
        };
        let kinds = [
            "prestart",
            "createRuntime",
            "createContainer",
            "startContainer",
            "poststart",
            "poststop",
        ];
        let all: Vec<String> = kinds.iter().map(|kind| hook(kind)).collect();
        let text = config(&format!(r#", "hooks": {{{}}}"#, all.join(",")));
        let plan = planned(&text).unwrap();
        for (name, list) in plan.hooks.kinds() {
            assert_eq!(list.len(), 1, "{name}");
            assert_eq!(list[0].path, format!("/bin/{name}"));
            assert_eq!(list[0].timeout, Some(5));
        }
        let names: Vec<&str> = plan.hooks.kinds().iter().map(|(name, _)| *name).collect();
        assert_eq!(names, kinds);
    }

    #[test]
    fn clean_makes_a_rooted_path_as_go_does() {
        for (path, cleaned) in [
            ("/", "/"),
            ("", "/"),
            ("/a//b/", "/a/b"),
            ("/a/./b", "/a/b"),
            ("/a/../../b", "/b"),
            ("a/b", "/a/b"),
            ("/..", "/"),
        ] {
            assert_eq!(clean(path), cleaned, "{path}");
        }
    }
}
