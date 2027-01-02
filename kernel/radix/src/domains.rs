// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Resource domains: groups of threads that share a CPU weight and a
//! memory limit, after Linux's cgroups (v2), and their class for the
//! out-of-memory policy (spec 4.1).
//!
//! Domains form a tree under the root domain, `system`, which holds the
//! kernel's own threads. Each domain has:
//!
//! - a CPU weight, 1 to 10,000 (default 100): on each CPU, the fair class
//!   splits a domain's time between its own threads and its child domains
//!   in proportion to their weights, its own threads together counting as
//!   one child of the default weight (`sched::queue`);
//! - a memory limit, in pages, that its charges and its children's
//!   together may not pass: a charge that would is refused and the
//!   allocation fails with an error for the caller, never a kill;
//! - a thread limit, that its threads and its children's together may not
//!   pass, as Linux's `pids.max`: a thread that would is not made, and
//!   `fork` or `pthread_create` fails with EAGAIN (ADR 0476);
//! - what its threads have read from disks and written to them
//!   ([`DiskUse`], ADR 0476): counted in the domain alone as it goes, so
//!   that a request costs no more than its own domain's counters, and
//!   summed over the domains below it when asked; a domain that goes
//!   hands its counts to its parent;
//! - a disk I/O weight, 1 to 10,000 (default 100), and rates of bytes and
//!   requests each second, read and written (ADR 0476). A domain's rates
//!   hold its threads' requests and those of the domains below it, across
//!   all disks together, as Linux's `io.max` holds a cgroup's on each
//!   disk: a thread waits before a request until the slowest allows it.
//!   While any domain has a weight other than the default, each disk
//!   serves the domains whose requests wait for it in proportion to their
//!   weights, level by level down the tree ([`Domain::io_path`]), as
//!   `io.weight` shares a disk out: a weight counts among the domains
//!   beside it alone;
//! - a CPU quota (ADR 0940), as Linux's `cpu.max` and `cpu.max.burst`:
//!   at most a quota of CPU time in each period for its threads and those
//!   of the domains below it together ([`radix_sched::bandwidth`]); a CPU
//!   running one of their threads takes grants of the time
//!   (`sched::queue`), and once the time is spent the domain is
//!   *throttled* and its threads wait on their way back to user mode
//!   (`user::hold`) until the period ends. It may also be *idle*, sharing
//!   the CPUs as Linux's SCHED_IDLE does ([`Domain::share_weight`]);
//! - a freeze (ADR 0941), as Linux's `cgroup.freeze`: its threads and
//!   those of the domains below it run no user code until it is thawed
//!   (`user::hold`);
//! - CPUs and memory nodes (ADR 0942), as Linux's `cpuset.cpus` and
//!   `cpuset.mems`: its own, none for its parent's, narrow those in effect
//!   above it ([`Domain::effective_cpus`], [`Domain::effective_nodes`]);
//!   its threads run on the CPUs they asked for among them, or on all of
//!   them if they asked for none of them (`sched::place`), and take user
//!   pages from its nodes (`Frames::set_user_nodes`), where a change moves
//!   the pages they have already (`user::memory::migrate`). What is in
//!   effect is worked out from a domain's own chain whenever it is asked
//!   for, never kept, so that a domain gone from the table, whose threads
//!   live on, follows a change above it as any other does;
//! - the CPU time its threads and those of the domains below it have used,
//!   those that have ended included ([`Domain::add_ended`]);
//! - an out-of-memory class, [`OomClass`]: when the machine as a whole runs
//!   out of memory, `oom` stops whole domains, apps first and services
//!   next, and never `system` ones, which hold the trusted computing base;
//! - optionally a supervisor in the kernel, which restarts the domain
//!   after an out-of-memory stop on the `supervisor` thread (`oom`). The
//!   domains programs make through capabilities (radix-resource-domain(2),
//!   Phase 9) have none: Spark, which makes one for each service it
//!   starts, restarts the service itself once the domain's last thread has
//!   gone, which lets the domain take threads again.
//!
//! Domains are kernel objects that capabilities name
//! ([`radix_cap::ObjectKind::ResourceDomain`]); `caps::create_domain` makes
//! one with its first capability. Threads are charged for their stacks,
//! and the objects a program makes with `process.create` are charged to
//! its process's domain (`user::account`); Phase 20 builds containers on
//! domains.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use radix_block::share::Rate;
use radix_cap::ObjectId;
use radix_mm::{FRAMES, Flags, HEAP, Kmalloc, MAX_NODES, PAGE_SIZE};
use radix_sched::bandwidth::{
    Bandwidth, Counts, PERIOD_DEFAULT_NS, PERIOD_MAX_NS, PERIOD_MIN_NS, Quota, QuotaError,
};
use radix_sched::cpuset::{WORDS, narrow_mask};
use radix_sched::{CpuSet, DOMAIN_WEIGHT_DEFAULT, DOMAIN_WEIGHT_MAX, NICE_0_WEIGHT};
use radix_sync::{Once, SpinLock};

use crate::fs::procfs::{LINE_SPECIAL, write_escaped_str};
use crate::sched::Name;

/// A domain, shared.
pub type DomainRef = Arc<Domain, Kmalloc>;

/// Deepest domain below the root.
pub const MAX_DEPTH: u8 = 4;

/// Most domains at once.
pub const MAX_DOMAINS: usize = 4096;

/// How far below the root a service's or a person's own domain is:
/// `services/NAME`, `people/NAME`. What is deeper, whoever holds that
/// domain made by dividing it.
const OWN_DEPTH: u8 = 2;

/// How many of [`MAX_DOMAINS`] what is deeper than [`OWN_DEPTH`] never
/// takes, so that a service starts and a person signs in whatever others
/// have made.
const OWN_KEPT: usize = 512;

/// Most domains below one child of `people`, at every depth together: a
/// person makes them without asking anybody (ADR 0630).
const MAX_BELOW_PERSON: usize = radix_abi::resource_domain::PERSON_MAX as usize;

/// How many pages past its limit a domain's server may take it (ADR 0953):
/// 16 MiB, which Hull's linuxd keeps itself well within, so that a
/// container whose programs have used all its limit still has its `/proc`.
/// The rest of the domain is refused as at the limit, whatever the server
/// has of this.
pub(crate) const SERVER_RESERVE: u64 = (16 << 20) / PAGE_SIZE as u64;

/// The heaviest disk I/O weight.
pub const IO_WEIGHT_MAX: u32 = 10_000;

/// The disk I/O weight a domain has unless it is given another.
pub const IO_WEIGHT_DEFAULT: u32 = 100;

/// The rates a domain's requests keep to across all disks together, each
/// second ([`Domain::set_io`]); `u64::MAX` for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoRates {
    /// Bytes read.
    pub read_bps: u64,
    /// Bytes written, those a write leaves dirty in the page cache too.
    pub write_bps: u64,
    /// Read requests.
    pub read_iops: u64,
    /// Write requests.
    pub write_iops: u64,
}

impl IoRates {
    /// No rate at all.
    pub const NONE: IoRates = IoRates {
        read_bps: u64::MAX,
        write_bps: u64::MAX,
        read_iops: u64::MAX,
        write_iops: u64::MAX,
    };

    /// Whether any rate is set.
    pub fn any(&self) -> bool {
        *self != IoRates::NONE
    }
}

/// What the out-of-memory policy may do to a domain, least protected
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OomClass {
    /// A user app: stopped first.
    App,
    /// A system service: stopped once no app is left to stop, and
    /// restarted by its supervisor.
    Service,
    /// The kernel and the trusted computing base: never stopped. An
    /// allocation fails instead (spec 3.4 and 16.1).
    System,
}

impl OomClass {
    /// Lower-case name.
    pub const fn name(self) -> &'static str {
        match self {
            OomClass::App => "app",
            OomClass::Service => "service",
            OomClass::System => "system",
        }
    }
}

/// What a new domain should be.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// CPU weight, 1 to 10,000.
    pub weight: u32,
    /// Memory limit in pages; `None` for none beyond the parent's.
    pub limit_pages: Option<u64>,
    /// Out-of-memory class; no more protected than the parent's.
    pub class: OomClass,
    /// What restarts it after an out-of-memory stop, if anything.
    pub supervisor: Option<fn(&DomainRef)>,
    /// Thread limit; `None` for none beyond the parent's.
    pub thread_limit: Option<u32>,
}

impl Settings {
    /// Default weight, no limits, in `class`, unsupervised.
    pub const fn new(class: OomClass) -> Settings {
        Settings {
            weight: DOMAIN_WEIGHT_DEFAULT,
            limit_pages: None,
            class,
            supervisor: None,
            thread_limit: None,
        }
    }
}

/// What a domain's threads, and those of the domains below it, moved to
/// and from disks: the bytes and requests the devices finished, and the
/// time requests waited for the device's room and for the domain's rates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskUse {
    /// Bytes read.
    pub read_bytes: u64,
    /// Bytes written: those a write left dirty in the page cache, counted
    /// as it did, and those written to a disk directly.
    pub written_bytes: u64,
    /// Read requests.
    pub reads: u64,
    /// Write requests written directly.
    pub writes: u64,
    /// Nanoseconds requests waited for room on a device.
    pub wait_ns: u64,
    /// Nanoseconds requests and writers were held to the domain's rates.
    pub throttled_ns: u64,
}

impl DiskUse {
    fn add(&mut self, other: &DiskUse) {
        self.read_bytes += other.read_bytes;
        self.written_bytes += other.written_bytes;
        self.reads += other.reads;
        self.writes += other.writes;
        self.wait_ns += other.wait_ns;
        self.throttled_ns += other.throttled_ns;
    }
}

/// [`DiskUse`] as a domain counts it, its own and that of the domains
/// below it that have gone.
#[derive(Default)]
struct DiskCounts {
    read_bytes: AtomicU64,
    written_bytes: AtomicU64,
    reads: AtomicU64,
    writes: AtomicU64,
    wait_ns: AtomicU64,
    throttled_ns: AtomicU64,
}

impl DiskCounts {
    fn read(&self) -> DiskUse {
        DiskUse {
            read_bytes: self.read_bytes.load(Ordering::Relaxed),
            written_bytes: self.written_bytes.load(Ordering::Relaxed),
            reads: self.reads.load(Ordering::Relaxed),
            writes: self.writes.load(Ordering::Relaxed),
            wait_ns: self.wait_ns.load(Ordering::Relaxed),
            throttled_ns: self.throttled_ns.load(Ordering::Relaxed),
        }
    }

    fn add(&self, used: &DiskUse) {
        self.read_bytes.fetch_add(used.read_bytes, Ordering::Relaxed);
        self.written_bytes.fetch_add(used.written_bytes, Ordering::Relaxed);
        self.reads.fetch_add(used.reads, Ordering::Relaxed);
        self.writes.fetch_add(used.writes, Ordering::Relaxed);
        self.wait_ns.fetch_add(used.wait_ns, Ordering::Relaxed);
        self.throttled_ns.fetch_add(used.throttled_ns, Ordering::Relaxed);
    }
}

/// Why a thread could not join a domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// The domain is being stopped.
    Stopping,
    /// The domain, or one above it, has as many threads as its limit.
    TooManyThreads,
}

/// Why a domain operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DomainError {
    /// The charge would pass the limit of this domain or one above it.
    OverLimit,
    /// A weight out of range, a class more protected than the parent's,
    /// or a tree deeper than [`MAX_DEPTH`].
    InvalidArgument,
    /// No memory, or as many domains as there is room for ([`has_room`]).
    NoMemory,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DomainError::OverLimit => "the domain's memory limit is reached",
            DomainError::InvalidArgument => "invalid domain settings",
            DomainError::NoMemory => "out of memory for domains",
        })
    }
}

/// A resource domain.
pub struct Domain {
    id: u32,
    /// When it was made, in nanoseconds since boot.
    made_ns: u64,
    /// The id a Linux program in it sees as its cgroup namespace's (ADR
    /// 0634), from the count of the spaces' ids; 0 for the root, whose
    /// programs see Linux's fixed id of the machine's. It is another's
    /// once [`Domain::share_namespace`] has made the domain show it.
    namespace: AtomicU64,
    /// Whether the domain shows another's namespace
    /// ([`Domain::share_namespace`]): the domains made below it do too.
    shares: AtomicBool,
    /// Whether it is enclosed ([`Domain::enclose`]): once it is, for good.
    enclosed: AtomicBool,
    name: Name,
    parent: Option<DomainRef>,
    depth: u8,
    class: OomClass,
    supervisor: Option<fn(&DomainRef)>,
    weight: AtomicU32,
    limit: AtomicU64,
    /// Pages charged to it and its children.
    usage: AtomicU64,
    peak: AtomicU64,
    refused: AtomicU64,
    /// Its threads, in the low 32 bits, and [`STOPPING`]: one word, so
    /// that no thread joins a domain being stopped and the last thread to
    /// leave clears the mark, with no moment in between for the other
    /// side to come in.
    state: AtomicU64,
    oom_stops: AtomicU32,
    /// Its threads and those of the domains below it.
    within: AtomicU32,
    /// The most threads `within` may count; `u32::MAX` for no limit.
    thread_limit: AtomicU32,
    /// What its own threads moved to and from disks, and what the
    /// domains below it that have gone did.
    disk: DiskCounts,
    /// Its disk I/O weight, 1 to [`IO_WEIGHT_MAX`].
    io_weight: AtomicU32,
    /// Its rates, as [`IoRates`] lists them, `None` for none: what each
    /// allows and has been taken of it.
    io_rates: SpinLock<[Option<Rate>; 4]>,
    /// What holds its threads, and those of the domains below it, back
    /// from user mode (ADR 0941): [`FROZEN`], its own setting, and
    /// [`THROTTLED`], its quota spent. Threads held wait on its address
    /// ([`Domain::hold_key`]).
    hold: AtomicU8,
    /// The machine number of its server (ADR 0953), 0 for none: the one
    /// process of it that no freeze holds, as a container's linuxd, which
    /// answers the calls its other threads wait on. Numbers are unique
    /// since boot, so one that has ended matches no thread.
    server: AtomicU64,
    /// Its CPU settings, and its quota with what is left of it (ADR 0940).
    cpu: SpinLock<Cpu>,
    /// Whether it has a quota, as `cpu` says: read at every switch to one
    /// of its threads while any domain has one ([`QUOTAS`]).
    capped: AtomicBool,
    /// Whether it shares the CPUs as Linux's SCHED_IDLE does, as `cpu`
    /// says: read whenever a run queue works out its shares.
    idle: AtomicBool,
    /// The CPU time its threads used in user mode and in the kernel, of
    /// those that have ended, its own and those of the domains below it.
    ended_user_ns: AtomicU64,
    ended_system_ns: AtomicU64,
    /// The CPUs it asked for (ADR 0942), none for its parent's. Written
    /// with `cpu` locked, read without a lock: a read racing a change may
    /// find a mix of the two sets, and the threads placed by it are placed
    /// again once the change is whole (`sched::place_within`).
    cpus: [AtomicU64; WORDS],
    /// The memory nodes it asked for, a bit each; 0 for its parent's.
    nodes: AtomicU8,
}

/// How many domains have CPUs of their own: while none has, every
/// thread's domain allows every CPU, with no domain looked at.
static CPU_SETS: AtomicU32 = AtomicU32::new(0);

/// How many domains have memory nodes of their own: while none has, a user
/// page comes from any node, with no domain looked at.
static NODE_SETS: AtomicU32 = AtomicU32::new(0);

/// How many domains have a disk I/O weight other than the default: while
/// none has, the disks serve requests in the order they come.
static WEIGHTED: AtomicU32 = AtomicU32::new(0);

/// How many domains have a disk I/O rate: while none has, requests take
/// nothing from any.
static RATED: AtomicU32 = AtomicU32::new(0);

/// How many domains have a CPU quota: while none has, a switch takes no
/// grants and looks at no domain.
static QUOTAS: AtomicU32 = AtomicU32::new(0);

/// A domain's CPU settings, as radix-resource-domain(2)'s `set_cpu` last
/// gave them (ADR 0940).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuSettings {
    /// Its quota each period; `None` for none.
    pub quota_ns: Option<u64>,
    /// The period, kept while it has no quota, as Linux's `cpu.max` keeps
    /// the period of "max 50000".
    pub period_ns: u64,
    /// What of a period's unused quota carries over, kept likewise.
    pub burst_ns: u64,
    /// Whether it shares the CPUs as Linux's SCHED_IDLE does.
    pub idle: bool,
}

impl CpuSettings {
    /// No quota, the default period, not idle.
    const fn new() -> CpuSettings {
        CpuSettings { quota_ns: None, period_ns: PERIOD_DEFAULT_NS, burst_ns: 0, idle: false }
    }

    /// The quota they give, if any.
    ///
    /// # Errors
    ///
    /// [`QuotaError`] for a period, quota or burst outside Linux's limits.
    /// The period is checked with no quota too, as Linux's `cpu.max`
    /// checks it.
    pub fn quota(&self) -> Result<Option<Quota>, QuotaError> {
        match self.quota_ns {
            Some(quota_ns) => Quota::new(quota_ns, self.period_ns, self.burst_ns).map(Some),
            None if (PERIOD_MIN_NS..=PERIOD_MAX_NS).contains(&self.period_ns) => Ok(None),
            None => Err(QuotaError::Period),
        }
    }
}

/// A domain's CPU settings and its quota's pool, under one lock.
struct Cpu {
    settings: CpuSettings,
    bandwidth: Bandwidth,
}

/// Whether a domain has a disk I/O weight other than the default.
pub fn io_weighted() -> bool {
    WEIGHTED.load(Ordering::Relaxed) > 0
}

/// Whether a domain has a disk I/O rate.
pub fn io_rated() -> bool {
    RATED.load(Ordering::Relaxed) > 0
}

/// Counts in `counter` a domain that is now counted (`now`) or not, and
/// was (`was`) or not.
fn recount(counter: &AtomicU32, was: bool, now: bool) {
    match (was, now) {
        (false, true) => {
            counter.fetch_add(1, Ordering::Relaxed);
        }
        (true, false) => {
            counter.fetch_sub(1, Ordering::Relaxed);
        }
        _ => {}
    }
}

impl Drop for Domain {
    /// Hands what it moved to and from disks to its parent, so that the
    /// parent's counts never go back.
    fn drop(&mut self) {
        if let Some(parent) = &self.parent {
            parent.disk.add(&self.disk.read());
        }
        recount(&WEIGHTED, *self.io_weight.get_mut() != IO_WEIGHT_DEFAULT, false);
        recount(&RATED, self.io_rates.get_mut().iter().any(Option::is_some), false);
        recount(&QUOTAS, *self.capped.get_mut(), false);
        recount(&CPU_SETS, self.cpus.iter_mut().any(|word| *word.get_mut() != 0), false);
        recount(&NODE_SETS, *self.nodes.get_mut() != 0, false);
    }
}

/// The bit of [`Domain`]'s state that says it is being stopped.
const STOPPING: u64 = 1 << 32;

/// The bits of [`Domain`]'s state that count its threads.
const THREAD_COUNT: u64 = STOPPING - 1;

/// The bit of [`Domain`]'s hold that says it is frozen by its own setting
/// ([`Domain::set_frozen`]).
const FROZEN: u8 = 1;

/// The bit of [`Domain`]'s hold that says its CPU quota is spent for the
/// period ([`Domain::take_grant`]).
const THROTTLED: u8 = 2;

/// What a domain's CPU weight is multiplied by in its share
/// ([`Domain::share_weight`]), so that an idle domain's share can be a
/// small part of a default one's.
pub const SHARE_SCALE: u64 = NICE_0_WEIGHT;

/// The share of an idle domain: 3 against a default domain's 1024, as a
/// SCHED_IDLE thread weighs against a nice-0 one, and as Linux's
/// `cpu.idle` weighs a cgroup.
const IDLE_SHARE: u64 = DOMAIN_WEIGHT_DEFAULT as u64 * SHARE_SCALE * 3 / NICE_0_WEIGHT;

impl Domain {
    /// Its number, unique for as long as the kernel runs.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The id a Linux program in it sees as its cgroup namespace's (ADR
    /// 0634); none for the root.
    pub fn namespace_id(&self) -> Option<u64> {
        let id = self.namespace.load(Ordering::Acquire);
        (id != 0).then_some(id)
    }

    /// Makes it show the cgroup namespace `with` shows, as a container that
    /// has none of its own shows its maker's, and the domains made below it
    /// afterwards too (radix-resource-domain(2)'s `share_namespace`).
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidArgument`] unless `with` is its parent or one
    /// of the parent's ancestors.
    pub fn share_namespace(&self, with: &DomainRef) -> Result<(), DomainError> {
        let mut above = self.parent.as_ref();
        while let Some(domain) = above {
            if Arc::ptr_eq(domain, with) {
                self.namespace.store(with.namespace.load(Ordering::Acquire), Ordering::Release);
                self.shares.store(true, Ordering::Release);
                return Ok(());
            }
            above = domain.parent.as_ref();
        }
        Err(DomainError::InvalidArgument)
    }

    /// Its name.
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The domain above it; `None` for the root.
    pub fn parent(&self) -> Option<&DomainRef> {
        self.parent.as_ref()
    }

    /// How far below the root it is.
    pub fn depth(&self) -> u8 {
        self.depth
    }

    /// Writes its path from the root, whose own name is left out:
    /// `services/sshd`, `people/alice/linux-7`; `system` for the root
    /// itself. A leaf's name alone says little once people's domains hold
    /// domains of their own (ADR 0630). A name's newline or backslash is
    /// written escaped, as `/processes` escapes them.
    pub fn write_path(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        if self.depth == 0 {
            return out.write_str(self.name.as_str());
        }
        let mut chain: [Option<&Domain>; MAX_DEPTH as usize] = [None; MAX_DEPTH as usize];
        let mut at = Some(self);
        while let Some(domain) = at.filter(|d| d.depth > 0) {
            chain[usize::from(domain.depth) - 1] = Some(domain);
            at = domain.parent.as_deref();
        }
        for (i, domain) in chain.iter().flatten().enumerate() {
            if i > 0 {
                out.write_char('/')?;
            }
            write_escaped_str(out, domain.name.as_str(), LINE_SPECIAL)?;
        }
        Ok(())
    }

    /// Writes what tells it from every other domain, one of the same path
    /// and one of an earlier boot too: its number and when it was made.
    pub fn write_identity(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        write!(out, "{}-{}", self.id, self.made_ns)
    }

    /// Its out-of-memory class.
    pub fn class(&self) -> OomClass {
        self.class
    }

    /// What restarts it after an out-of-memory stop.
    pub fn supervisor(&self) -> Option<fn(&DomainRef)> {
        self.supervisor
    }

    /// Its CPU weight.
    pub fn weight(&self) -> u32 {
        self.weight.load(Ordering::Relaxed)
    }

    /// Changes its CPU weight; it applies when the run queues next
    /// recompute their shares.
    pub fn set_weight(&self, weight: u32) -> Result<(), DomainError> {
        if !(1..=DOMAIN_WEIGHT_MAX).contains(&weight) {
            return Err(DomainError::InvalidArgument);
        }
        self.weight.store(weight, Ordering::Relaxed);
        Ok(())
    }

    /// Its memory limit in pages (`u64::MAX` for none).
    pub fn limit_pages(&self) -> u64 {
        self.limit.load(Ordering::Relaxed)
    }

    /// Changes its memory limit. A limit below what is charged already
    /// refuses new charges until enough is given back.
    pub fn set_limit_pages(&self, pages: Option<u64>) {
        self.limit.store(pages.unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Pages charged to it and its children.
    pub fn usage_pages(&self) -> u64 {
        self.usage.load(Ordering::Relaxed)
    }

    /// The most pages it has had charged at once.
    pub fn peak_pages(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }

    /// Charges it refused for its limit (or a limit above it).
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// Threads in it now.
    pub fn threads(&self) -> u32 {
        (self.state.load(Ordering::Relaxed) & THREAD_COUNT) as u32
    }

    /// Threads in it and the domains below it now, which its thread limit
    /// counts.
    pub fn threads_within(&self) -> u32 {
        self.within.load(Ordering::Relaxed)
    }

    /// Its thread limit (`u32::MAX` for none).
    pub fn thread_limit(&self) -> u32 {
        self.thread_limit.load(Ordering::Relaxed)
    }

    /// Changes its thread limit. A limit below the threads it has already
    /// refuses new threads until enough have exited; none is stopped.
    pub fn set_thread_limit(&self, limit: Option<u32>) {
        self.thread_limit.store(limit.unwrap_or(u32::MAX), Ordering::Relaxed);
    }

    /// Its disk I/O weight.
    pub fn io_weight(&self) -> u32 {
        self.io_weight.load(Ordering::Relaxed)
    }

    /// The number and the disk I/O weight of each domain from the root down
    /// to it: what the disks share themselves out by, level by level
    /// ([`radix_block::share::Shares::arrive`]).
    pub fn io_path(&self) -> impl Iterator<Item = (u32, u64)> {
        self.chain_from_root().map(|domain| (domain.id, u64::from(domain.io_weight())))
    }

    /// The rates its requests keep to across all disks together.
    pub fn io_rates(&self) -> IoRates {
        let [read_bps, write_bps, read_iops, write_iops] =
            self.io_rates.lock_irq().map(|rate| rate.map_or(u64::MAX, |r| r.per_second()));
        IoRates { read_bps, write_bps, read_iops, write_iops }
    }

    /// Takes `bytes` in `requests` requests, read, or written (`written`),
    /// from its rates and those of each domain above it, at `now_ns` on
    /// the kernel's clock: how long the thread that is to make them waits
    /// first, in nanoseconds, to keep to the slowest of them.
    pub fn take_io(&self, written: bool, bytes: u64, requests: u64, now_ns: u64) -> u64 {
        // As IoRates lists them: bytes read, then written, then requests.
        let (by_bytes, by_requests) = if written { (1, 3) } else { (0, 2) };
        let mut wait = 0;
        let mut domain = Some(self);
        while let Some(this) = domain {
            let mut rates = this.io_rates.lock_irq();
            for (rate, units) in [(by_bytes, bytes), (by_requests, requests)] {
                if let Some(rate) = &mut rates[rate]
                    && units > 0
                {
                    wait = wait.max(rate.take(units, now_ns));
                }
            }
            drop(rates);
            domain = this.parent.as_deref();
        }
        wait
    }

    /// Changes its disk I/O weight and rates, for the requests made from
    /// now on: a weight out of range, or a rate of 0, is refused.
    pub fn set_io(&self, weight: u32, rates: IoRates) -> Result<(), DomainError> {
        let IoRates { read_bps, write_bps, read_iops, write_iops } = rates;
        if !(1..=IO_WEIGHT_MAX).contains(&weight)
            || [read_bps, write_bps, read_iops, write_iops].contains(&0)
        {
            return Err(DomainError::InvalidArgument);
        }
        // Under its rates' lock, so that two changes at once count it
        // once.
        let mut held = self.io_rates.lock_irq();
        let old = self.io_weight.swap(weight, Ordering::Relaxed);
        recount(&WEIGHTED, old != IO_WEIGHT_DEFAULT, weight != IO_WEIGHT_DEFAULT);
        let was_rated = held.iter().any(Option::is_some);
        for (rate, value) in held.iter_mut().zip([read_bps, write_bps, read_iops, write_iops]) {
            *rate = match (rate.take(), value) {
                (_, u64::MAX) => None,
                // What was taken stays taken at the new rate.
                (Some(mut kept), value) => {
                    kept.set(value);
                    Some(kept)
                }
                (None, value) => Some(Rate::new(value)),
            };
        }
        recount(&RATED, was_rated, rates.any());
        Ok(())
    }

    /// Counts `bytes` read from a disk, in `requests` requests, by one of
    /// its threads, or written (`written`) by one: to a disk directly, or
    /// left dirty in the page cache, with no requests then.
    pub fn count_disk(&self, written: bool, bytes: u64, requests: u64) {
        if written {
            self.disk.written_bytes.fetch_add(bytes, Ordering::Relaxed);
            self.disk.writes.fetch_add(requests, Ordering::Relaxed);
        } else {
            self.disk.read_bytes.fetch_add(bytes, Ordering::Relaxed);
            self.disk.reads.fetch_add(requests, Ordering::Relaxed);
        }
    }

    /// Counts time one of its threads' requests waited for a device's
    /// room, and time it was held to the domain's rates.
    pub fn count_disk_wait(&self, wait_ns: u64, throttled_ns: u64) {
        if wait_ns > 0 {
            self.disk.wait_ns.fetch_add(wait_ns, Ordering::Relaxed);
        }
        if throttled_ns > 0 {
            self.disk.throttled_ns.fetch_add(throttled_ns, Ordering::Relaxed);
        }
    }

    /// What it and the domains below it moved to and from disks: its own
    /// counts and those of each domain below it in the table. One that
    /// has left the table but is still held, as by a process without
    /// threads, is not counted until it goes.
    pub fn disk_use(&self) -> DiskUse {
        let mut used = self.disk.read();
        for_each(|domain| {
            if !core::ptr::eq(Arc::as_ptr(domain), self) && domain.is_within(self) {
                used.add(&domain.disk.read());
            }
        });
        used
    }

    /// How many times the out-of-memory policy has stopped it.
    pub fn oom_stops(&self) -> u32 {
        self.oom_stops.load(Ordering::Relaxed)
    }

    /// Whether it is being stopped by the out-of-memory policy.
    pub fn is_stopping(&self) -> bool {
        self.state.load(Ordering::Acquire) & STOPPING != 0
    }

    /// Whether it is `other` or below it.
    pub fn is_within(&self, other: &Domain) -> bool {
        let mut at = Some(self);
        while let Some(domain) = at {
            if core::ptr::eq(domain, other) {
                return true;
            }
            at = domain.parent.as_deref();
        }
        false
    }

    /// Encloses it for good (ADR 1481): no process in it, or in a domain
    /// below it, reaches one outside by `kill`'s rule from then on.
    pub(crate) fn enclose(&self) {
        self.enclosed.store(true, Ordering::Release);
    }

    fn is_enclosed(&self) -> bool {
        self.enclosed.load(Ordering::Acquire)
    }

    /// Whether what encloses its processes lets them reach those of
    /// `other`: nothing does, or `other` is in the innermost enclosed
    /// domain that it is in.
    pub(crate) fn lets_reach(&self, other: &Domain) -> bool {
        self.chain().find(|domain| domain.is_enclosed()).is_none_or(|near| other.is_within(near))
    }

    /// Whether the processes of `other` count as in it for `kill`'s rule
    /// (ADR 0526): `other` is it, or is in an enclosed domain made in it.
    pub(crate) fn has_as_own(&self, other: &Domain) -> bool {
        let made_in_it = |domain: &Domain| {
            domain.parent.as_deref().is_some_and(|above| core::ptr::eq(above, self))
        };
        core::ptr::eq(self, other)
            || other.chain().any(|domain| domain.is_enclosed() && made_in_it(domain))
    }

    /// The child of `people` that it is or is below.
    fn persons(&self) -> Option<&Domain> {
        self.chain().find(|domain| domain.parent.as_ref().is_some_and(is_people))
    }

    /// Charges `pages` to it and every domain above it, unless that would
    /// pass one of their limits; then nothing is charged.
    pub fn charge(&self, pages: u64) -> Result<(), DomainError> {
        self.charge_for(pages, false)
    }

    /// As [`Domain::charge`], for its server's own memory if `server`: that
    /// may take the domain [`SERVER_RESERVE`] past its own limit, though
    /// not past the limit of one above it.
    pub(crate) fn charge_for(&self, pages: u64, server: bool) -> Result<(), DomainError> {
        let mut past = if server { SERVER_RESERVE } else { 0 };
        let mut at = Some(self);
        while let Some(domain) = at {
            let before = domain.usage.fetch_add(pages, Ordering::AcqRel);
            let limit = domain.limit.load(Ordering::Relaxed).saturating_add(past);
            past = 0;
            if before.saturating_add(pages) > limit {
                domain.usage.fetch_sub(pages, Ordering::AcqRel);
                // Undo the domains below this one.
                let mut undo = Some(self);
                while let Some(below) = undo {
                    if core::ptr::eq(below, domain) {
                        break;
                    }
                    below.usage.fetch_sub(pages, Ordering::AcqRel);
                    undo = below.parent.as_deref();
                }
                self.refused.fetch_add(1, Ordering::Relaxed);
                return Err(DomainError::OverLimit);
            }
            domain.peak.fetch_max(before + pages, Ordering::Relaxed);
            at = domain.parent.as_deref();
        }
        Ok(())
    }

    /// Gives back `pages` charged with [`Domain::charge`].
    pub fn uncharge(&self, pages: u64) {
        let mut at = Some(self);
        while let Some(domain) = at {
            domain.usage.fetch_sub(pages, Ordering::AcqRel);
            at = domain.parent.as_deref();
        }
    }

    /// A thread joins it: refused while it is being stopped, or when it
    /// or a domain above it has as many threads as its limit allows, and
    /// then nothing is counted.
    pub(crate) fn thread_joined(&self) -> Result<(), JoinError> {
        self.count_within()?;
        if self.update(|state| (state & STOPPING == 0).then_some(state + 1)).is_none() {
            self.uncount_within(None);
            return Err(JoinError::Stopping);
        }
        Ok(())
    }

    /// Counts one more thread within it and every domain above it, unless
    /// that would pass one of their thread limits, as [`Domain::charge`]
    /// does for pages; then nothing is counted.
    fn count_within(&self) -> Result<(), JoinError> {
        let mut at = Some(self);
        while let Some(domain) = at {
            let before = domain.within.fetch_add(1, Ordering::AcqRel);
            if before >= domain.thread_limit.load(Ordering::Relaxed) {
                domain.within.fetch_sub(1, Ordering::AcqRel);
                self.uncount_within(Some(domain));
                return Err(JoinError::TooManyThreads);
            }
            at = domain.parent.as_deref();
        }
        Ok(())
    }

    /// Counts one thread fewer within it and the domains above it, up to
    /// `until` and not it, or all of them.
    fn uncount_within(&self, until: Option<&Domain>) {
        let mut at = Some(self);
        while let Some(domain) = at {
            if until.is_some_and(|until| core::ptr::eq(domain, until)) {
                break;
            }
            domain.within.fetch_sub(1, Ordering::AcqRel);
            at = domain.parent.as_deref();
        }
    }

    /// A thread in it exited (or was freed without running). Returns
    /// whether it was the domain's last. A stopped domain without a
    /// supervisor in the kernel takes new threads again once its last has
    /// gone: Spark, which made it, starts its service again (Phase 9).
    pub(crate) fn thread_left(&self) -> bool {
        let unsupervised = self.supervisor.is_none();
        let before = self
            .update(|state| {
                let left = state - 1;
                Some(if left & THREAD_COUNT == 0 && unsupervised { left & !STOPPING } else { left })
            })
            .unwrap_or(0);
        self.uncount_within(None);
        before & THREAD_COUNT == 1
    }

    /// Changes the state word with `change` (None: leave it), as one
    /// atomic step; returns the word as it was, if it changed.
    fn update(&self, change: impl FnMut(u64) -> Option<u64>) -> Option<u64> {
        self.state.try_update(Ordering::AcqRel, Ordering::Acquire, change).ok()
    }

    /// What to wait on (`sched::wait`) for its last thread to exit.
    pub fn key(&self) -> usize {
        core::ptr::from_ref::<Domain>(self) as usize
    }

    /// Whether its threads are held back from user mode now: it or a
    /// domain above it is frozen (ADR 0941), or throttled for its quota
    /// with the period not yet over (ADR 0940). A server's threads
    /// (`frozen_too` false, ADR 0953) are held by a throttle alone. At
    /// most [`MAX_DEPTH`] loads more than the domain's own, for each new
    /// thread and each way back to user mode that finds the thread held;
    /// a throttled domain whose period has ended is refilled here.
    pub fn holds_thread(&self, frozen_too: bool) -> bool {
        self.chain().any(|domain| {
            let hold = domain.hold.load(Ordering::Acquire);
            (frozen_too && hold & FROZEN != 0)
                || (hold & THROTTLED != 0 && domain.still_throttled())
        })
    }

    /// Whether it or a domain above it is marked frozen (unless
    /// `frozen_too` is false) or throttled: the marks alone, with no
    /// refill, for a parked thread's wait to look at
    /// (`user::hold::park`), which may only read.
    pub fn marks_hold(&self, frozen_too: bool) -> bool {
        let marks = if frozen_too { FROZEN | THROTTLED } else { THROTTLED };
        self.chain().any(|domain| domain.hold.load(Ordering::Acquire) & marks != 0)
    }

    /// When the hold of its threads may end by itself: the earliest end of
    /// a period of a throttled domain of its chain, or `None` while one is
    /// frozen (unless `frozen_too` is false), as only a thaw ends that.
    pub fn hold_deadline(&self, frozen_too: bool) -> Option<u64> {
        let mut deadline = None;
        for domain in self.chain() {
            let hold = domain.hold.load(Ordering::Acquire);
            if frozen_too && hold & FROZEN != 0 {
                return None;
            }
            if hold & THROTTLED != 0 {
                let end = domain.cpu.lock_irq().bandwidth.period_end_ns();
                deadline = Some(deadline.map_or(end, |at: u64| at.min(end)));
            }
        }
        deadline
    }

    /// Whether it is still throttled: refills it if its period has ended,
    /// and takes the mark away if that gave it time.
    fn still_throttled(&self) -> bool {
        let mut cpu = self.cpu.lock_irq();
        if cpu.bandwidth.refill(crate::sched::now_ns()) {
            self.hold.fetch_and(!THROTTLED, Ordering::AcqRel);
            return false;
        }
        true
    }

    /// Takes a grant of its quota for a CPU that ran `overrun_ns` past the
    /// last one (`sched::queue`). Returns the grant, 0 when the quota is
    /// spent, which throttles it, or `None` if it has no quota.
    pub fn take_grant(&self, now: u64, overrun_ns: u64) -> Option<u64> {
        let mut cpu = self.cpu.lock_irq();
        let grant = cpu.bandwidth.take(now, overrun_ns)?;
        if grant == 0 {
            // With the lock held, so that a quota taken away meanwhile
            // (`set_cpu`) takes the mark with it: left on a domain with no
            // period to end, it would hold its threads for good.
            self.hold.fetch_or(THROTTLED, Ordering::AcqRel);
        }
        Some(grant)
    }

    /// Gives back `left_ns` of a grant a CPU did not use.
    pub fn give_back(&self, left_ns: u64) {
        if left_ns > 0 {
            self.cpu.lock_irq().bandwidth.give_back(left_ns);
        }
    }

    /// Whether it or a domain above it has a CPU quota, so that a CPU
    /// running one of its fair threads takes grants. One load while no
    /// domain has a quota.
    pub fn limited(&self) -> bool {
        QUOTAS.load(Ordering::Relaxed) > 0
            && self.chain().any(|domain| domain.capped.load(Ordering::Relaxed))
    }

    /// Whether it has a CPU quota of its own.
    pub fn capped(&self) -> bool {
        self.capped.load(Ordering::Relaxed)
    }

    /// Gives it the CPU settings `settings` (radix-resource-domain(2)'s
    /// `set_cpu`): a quota or none, and idle or not. Returns whether its
    /// threads may run on, unthrottled: the caller then wakes those its
    /// throttle held (`user::hold::release`). It has the CPUs that run its
    /// threads take their grants anew too (`sched::renew_grants`).
    ///
    /// # Errors
    ///
    /// [`QuotaError`] for settings outside Linux's limits; nothing changes.
    pub fn set_cpu(&self, settings: CpuSettings) -> Result<bool, QuotaError> {
        let quota = settings.quota()?;
        let mut cpu = self.cpu.lock_irq();
        cpu.settings = settings;
        cpu.bandwidth.set(quota, crate::sched::now_ns());
        self.idle.store(settings.idle, Ordering::Relaxed);
        let was = self.capped.swap(quota.is_some(), Ordering::Relaxed);
        recount(&QUOTAS, was, quota.is_some());
        if cpu.bandwidth.throttled() {
            return Ok(false);
        }
        self.hold.fetch_and(!THROTTLED, Ordering::AcqRel);
        Ok(true)
    }

    /// Its CPU settings, as [`Domain::set_cpu`] last gave them.
    pub fn cpu_settings(&self) -> CpuSettings {
        self.cpu.lock_irq().settings
    }

    /// What its quota has done: the periods it ran in, those it was
    /// throttled in and for how long, and its bursts.
    pub fn quota_counts(&self) -> Counts {
        self.cpu.lock_irq().bandwidth.counts(crate::sched::now_ns())
    }

    /// Its weight in the shares of a run queue (`sched::queue`): its CPU
    /// weight times [`SHARE_SCALE`], or [`IDLE_SHARE`] while it is idle.
    pub fn share_weight(&self) -> u64 {
        if self.idle.load(Ordering::Relaxed) {
            IDLE_SHARE
        } else {
            u64::from(self.weight()) * SHARE_SCALE
        }
    }

    /// Adds the CPU time of a thread of it that has ended to it and every
    /// domain above it. `sched` calls it with the thread registry locked,
    /// in the same hold that marks the thread gone from the domain, so
    /// that [`crate::sched::domain_cpu_times`] counts each thread once.
    pub(crate) fn add_ended(&self, user_ns: u64, system_ns: u64) {
        for domain in self.chain() {
            domain.ended_user_ns.fetch_add(user_ns, Ordering::Relaxed);
            domain.ended_system_ns.fetch_add(system_ns, Ordering::Relaxed);
        }
    }

    /// The CPU time of its threads, and those of the domains below it,
    /// that have ended: in user mode and in the kernel.
    pub(crate) fn ended(&self) -> (u64, u64) {
        (self.ended_user_ns.load(Ordering::Relaxed), self.ended_system_ns.load(Ordering::Relaxed))
    }

    /// Whether it is frozen by its own setting (`asked`), and by its own
    /// or one above it (`effective`), as Linux's `cgroup.freeze` and
    /// `cgroup.events` show a cgroup's.
    pub fn frozen(&self) -> (bool, bool) {
        let frozen = |domain: &Domain| domain.hold.load(Ordering::Acquire) & FROZEN != 0;
        (frozen(self), self.chain().any(frozen))
    }

    /// Freezes it, or with `frozen` false thaws it: only the mark, which
    /// `user::hold` sets and takes away with the rest of a freeze. Returns
    /// whether it was frozen.
    pub(crate) fn set_frozen(&self, frozen: bool) -> bool {
        let before = if frozen {
            self.hold.fetch_or(FROZEN, Ordering::AcqRel)
        } else {
            self.hold.fetch_and(!FROZEN, Ordering::AcqRel)
        };
        before & FROZEN != 0
    }

    /// The machine number of its server (ADR 0953), 0 for none.
    pub fn server(&self) -> u64 {
        self.server.load(Ordering::Acquire)
    }

    /// Makes the process numbered `number` its server, which no freeze
    /// holds (ADR 0953). Returns whether it is: false if it has another,
    /// which stays until that one ends ([`Domain::end_server`]).
    pub(crate) fn set_server(&self, number: u64) -> bool {
        match self.server.compare_exchange(0, number, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(server) => server == number,
        }
    }

    /// Takes away the process numbered `number` as its server, if it is,
    /// as that process ends.
    pub(crate) fn end_server(&self, number: u64) {
        let _ = self.server.compare_exchange(number, 0, Ordering::AcqRel, Ordering::Relaxed);
    }

    /// What its held threads wait on (`sched::wait`): a thaw, or a quota
    /// that gives them time again, wakes those no freeze holds
    /// (`user::hold::release`).
    pub fn hold_key(&self) -> usize {
        core::ptr::from_ref(&self.hold) as usize
    }

    /// It and the domains above it, nearest first.
    fn chain(&self) -> impl Iterator<Item = &Domain> {
        core::iter::successors(Some(self), |domain| domain.parent.as_deref())
    }

    /// It and the domains above it, the root first.
    fn chain_from_root(&self) -> impl Iterator<Item = &Domain> {
        let mut chain = [None; MAX_DEPTH as usize + 1];
        for (slot, domain) in chain.iter_mut().zip(self.chain()) {
            *slot = Some(domain);
        }
        chain.into_iter().rev().flatten()
    }

    /// Gives it the CPUs `cpus` and the memory nodes `nodes`, a bit each,
    /// that its threads and those of the domains below it run on and take
    /// memory from (radix-resource-domain(2)'s `set_cpus`, ADR 0942): an
    /// empty set and 0 for its parent's. CPUs that are offline are taken,
    /// as Linux takes them, and count once they are online. The root keeps
    /// every CPU and node, as Linux's root cgroup has no `cpuset.cpus`, so
    /// the kernel's threads bound to a CPU stay there. Returns whether its
    /// nodes changed. The caller then places its threads again
    /// (`sched::place_within`), and has their pages moved if the nodes
    /// changed (`user::memory::migrate`).
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidArgument`] for the root, or for a node at or
    /// past [`MAX_NODES`] (a [`CpuSet`] holds no CPU the kernel cannot
    /// have); nothing changes.
    pub fn set_cpus(&self, cpus: &CpuSet, nodes: u64) -> Result<bool, DomainError> {
        let nodes = u8::try_from(nodes)
            .ok()
            .filter(|nodes| self.depth > 0 && u32::from(*nodes) >> MAX_NODES == 0)
            .ok_or(DomainError::InvalidArgument)?;
        // The lock keeps two changes from mixing their words.
        let _cpu = self.cpu.lock_irq();
        let had = self.own_cpus().0;
        for (word, value) in self.cpus.iter().zip(cpus.words()) {
            word.store(value, Ordering::Relaxed);
        }
        recount(&CPU_SETS, !had.is_empty(), !cpus.is_empty());
        let had = self.nodes.swap(nodes, Ordering::Relaxed);
        recount(&NODE_SETS, had != 0, nodes != 0);
        Ok(had != nodes)
    }

    /// The CPUs and memory nodes it asked for ([`Domain::set_cpus`]): none
    /// and 0 for its parent's.
    pub fn own_cpus(&self) -> (CpuSet, u8) {
        let cpus = CpuSet::from_words(self.cpus.each_ref().map(|w| w.load(Ordering::Relaxed)));
        (cpus, self.nodes.load(Ordering::Relaxed))
    }

    /// The CPUs its threads may run on, of those in `online` (ADR 0942):
    /// from all of `online` at the root, each domain's own CPUs down its
    /// chain narrow those above ([`CpuSet::narrow`]), as Linux works out
    /// `cpuset.cpus.effective`. Never empty while `online` is not. No lock
    /// is taken, and none of the domains is read while no domain has CPUs
    /// of its own.
    pub fn effective_cpus(&self, online: &CpuSet) -> CpuSet {
        if CPU_SETS.load(Ordering::Relaxed) == 0 {
            return *online;
        }
        self.chain_from_root().fold(*online, |above, domain| domain.own_cpus().0.narrow(&above))
    }

    /// The memory nodes its threads take user pages from, a bit each, of
    /// the machine's ([`present_nodes`]), worked out as
    /// [`Domain::effective_cpus`] works out CPUs. Never 0.
    pub fn effective_nodes(&self) -> u8 {
        let present = present_nodes();
        if NODE_SETS.load(Ordering::Relaxed) == 0 {
            return present;
        }
        self.chain_from_root().fold(present, |above, domain| {
            let own = domain.nodes.load(Ordering::Relaxed);
            narrow_mask(u64::from(own), u64::from(above)) as u8
        })
    }

    /// Marks it stopping (or not): from the out-of-memory policy, counted
    /// in [`Domain::oom_stops`], or from its holder's `stop`; and not, from
    /// its supervisor once it has restarted it. A domain without threads
    /// or a supervisor has nothing to wait for and is not marked.
    pub(crate) fn set_stopping(&self, stopping: bool, oom: bool) {
        if stopping && oom {
            self.oom_stops.fetch_add(1, Ordering::Relaxed);
        }
        let unsupervised = self.supervisor.is_none();
        self.update(|state| match stopping {
            true if unsupervised && state & THREAD_COUNT == 0 => None,
            true => Some(state | STOPPING),
            false => Some(state & !STOPPING),
        });
    }
}

/// A domain in the table, with what a search looks for beside it, so that
/// one of thousands reads no domain it passes.
struct Listed {
    domain: DomainRef,
    /// The capability object that names it, until the last capability goes.
    object: Option<ObjectId>,
    /// Whether it had a capability and has none now: it leaves the table
    /// with its last thread.
    unnamed: bool,
    /// Whether it is deeper than [`OWN_DEPTH`].
    deep: bool,
    /// The number of the person's domain that it is or is below.
    person: Option<u32>,
}

impl Listed {
    fn new(domain: DomainRef, object: Option<ObjectId>) -> Listed {
        let (deep, person) = (domain.depth > OWN_DEPTH, domain.persons().map(Domain::id));
        Listed { domain, object, unnamed: false, deep, person }
    }
}

/// Every domain, for the out-of-memory policy and the debugger. Nothing
/// else is locked while it is.
static DOMAINS: SpinLock<Option<Vec<Listed, Kmalloc>>> = SpinLock::new(None);
/// The root domain.
static ROOT: Once<DomainRef> = Once::new();
/// The domain people's sessions run below, which authd alone holds (ADR
/// 0630); its holder also names login sessions (ADR 1121).
static PEOPLE: Once<DomainRef> = Once::new();
static NEXT_ID: AtomicU32 = AtomicU32::new(0);

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// Makes the root domain, and has user pages come from the memory nodes
/// of their thread's domain. Call once, before the scheduler starts.
pub fn init() {
    FRAMES.set_user_nodes(user_nodes);
    let mut list = Vec::new_in(kmalloc());
    let root = Arc::try_new_in(
        new_domain(Name::new("system"), None, 0, Settings::new(OomClass::System)),
        kmalloc(),
    );
    match (list.try_reserve_exact(MAX_DOMAINS), root) {
        (Ok(()), Ok(root)) => {
            let _ = list.push_within_capacity(Listed::new(root.clone(), None));
            *DOMAINS.lock_irq() = Some(list);
            let _ = ROOT.set(root);
        }
        _ => panic!("Domains: no memory for the domain table at boot"),
    }
}

fn new_domain(name: Name, parent: Option<DomainRef>, depth: u8, settings: Settings) -> Domain {
    Domain {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        made_ns: crate::sched::now_ns(),
        namespace: AtomicU64::new(match &parent {
            None => 0,
            Some(above) if above.shares.load(Ordering::Acquire) => {
                above.namespace.load(Ordering::Acquire)
            }
            Some(_) => crate::user::memberships::next_id(),
        }),
        shares: AtomicBool::new(
            parent.as_ref().is_some_and(|above| above.shares.load(Ordering::Acquire)),
        ),
        enclosed: AtomicBool::new(false),
        name,
        parent,
        depth,
        class: settings.class,
        supervisor: settings.supervisor,
        weight: AtomicU32::new(settings.weight),
        limit: AtomicU64::new(settings.limit_pages.unwrap_or(u64::MAX)),
        usage: AtomicU64::new(0),
        peak: AtomicU64::new(0),
        refused: AtomicU64::new(0),
        state: AtomicU64::new(0),
        oom_stops: AtomicU32::new(0),
        within: AtomicU32::new(0),
        thread_limit: AtomicU32::new(settings.thread_limit.unwrap_or(u32::MAX)),
        disk: DiskCounts::default(),
        io_weight: AtomicU32::new(IO_WEIGHT_DEFAULT),
        io_rates: SpinLock::new([None; 4]),
        hold: AtomicU8::new(0),
        server: AtomicU64::new(0),
        cpu: SpinLock::new(Cpu { settings: CpuSettings::new(), bandwidth: Bandwidth::default() }),
        capped: AtomicBool::new(false),
        idle: AtomicBool::new(false),
        ended_user_ns: AtomicU64::new(0),
        ended_system_ns: AtomicU64::new(0),
        cpus: [const { AtomicU64::new(0) }; WORDS],
        nodes: AtomicU8::new(0),
    }
}

/// The machine's memory nodes, a bit each.
pub fn present_nodes() -> u8 {
    ((1u32 << FRAMES.nodes().min(MAX_NODES)) - 1) as u8
}

/// The memory nodes a user page allocated now may come from, a bit each
/// (`Frames::set_user_nodes`): those of the running thread's domain, or
/// all bits (any node) when those are all the machine's. A few loads, no
/// lock.
fn user_nodes() -> u8 {
    if !any_nodes_set() {
        return u8::MAX;
    }
    let Some(me) = crate::sched::running() else { return u8::MAX };
    match me.domain().effective_nodes() {
        nodes if nodes == present_nodes() => u8::MAX,
        nodes => nodes,
    }
}

/// Whether any domain has CPUs of its own: until one has, every thread
/// may run on every CPU it asked for.
pub fn any_cpus_set() -> bool {
    CPU_SETS.load(Ordering::Relaxed) > 0
}

/// Whether any domain has memory nodes of its own: until one has, every
/// user page may come from any node.
pub fn any_nodes_set() -> bool {
    NODE_SETS.load(Ordering::Relaxed) > 0
}

/// `domain` is `people`, the one people's sessions run below.
pub fn set_people(domain: DomainRef) {
    // Made once, at boot, for Spark.
    let _ = PEOPLE.set(domain);
}

/// Whether `domain` is `people`.
pub fn is_people(domain: &DomainRef) -> bool {
    PEOPLE.get().is_some_and(|people| Arc::ptr_eq(people, domain))
}

/// The root domain, `system`.
pub fn root() -> DomainRef {
    ROOT.get().expect("domains::init runs before anything asks for the root").clone()
}

/// Whether `list`, the domains there are, has room for one more below
/// `parent`.
fn has_room(list: &[Listed], parent: &Domain) -> bool {
    if parent.depth < OWN_DEPTH {
        return list.len() < MAX_DOMAINS;
    }
    let person = parent.persons().map(Domain::id);
    let (mut made, mut persons) = (0, 0);
    for listed in list.iter().filter(|listed| listed.deep) {
        made += 1;
        persons += usize::from(person.is_some() && listed.person == person);
    }
    made < MAX_DOMAINS - OWN_KEPT && persons < MAX_BELOW_PERSON
}

/// Makes a domain below `parent`, named by capability object `object` if
/// a capability is made for it.
pub(crate) fn create(
    name: &str,
    parent: &DomainRef,
    settings: Settings,
    object: Option<ObjectId>,
) -> Result<DomainRef, DomainError> {
    if !(1..=DOMAIN_WEIGHT_MAX).contains(&settings.weight)
        || settings.class > parent.class
        || parent.depth >= MAX_DEPTH
    {
        return Err(DomainError::InvalidArgument);
    }
    let domain = Arc::try_new_in(
        new_domain(Name::new(name), Some(parent.clone()), parent.depth + 1, settings),
        kmalloc(),
    )
    .map_err(|_| DomainError::NoMemory)?;
    let listed = Listed::new(domain.clone(), object);
    let mut list = DOMAINS.lock_irq();
    let list = list.as_mut().filter(|list| has_room(list, parent)).ok_or(DomainError::NoMemory)?;
    list.push_within_capacity(listed).map_err(|_| DomainError::NoMemory)?;
    Ok(domain)
}

/// The domain named by capability object `object`.
pub(crate) fn by_object(object: ObjectId) -> Option<DomainRef> {
    let list = DOMAINS.lock_irq();
    let listed = list.as_ref()?.iter().find(|listed| listed.object == Some(object))?;
    Some(listed.domain.clone())
}

/// The capability store let go of `object`: the domain leaves the table,
/// or stays until its last thread has left ([`emptied`]), so that a stop of
/// a domain above it marks it and the out-of-memory policy finds it. A
/// process without threads does not keep it there. It lives on while
/// anything else holds it.
pub(crate) fn released(object: ObjectId) {
    let removed = {
        let mut list = DOMAINS.lock_irq();
        let Some(list) = list.as_mut() else { return };
        let named = |listed: &Listed| listed.object == Some(object);
        let Some(index) = list.iter().position(named) else { return };
        let listed = &mut list[index];
        (listed.object, listed.unnamed) = (None, true);
        if listed.domain.threads() > 0 {
            return;
        }
        list.swap_remove(index)
    };
    drop(removed);
}

/// The last thread of `domain` has left: it leaves the table if no
/// capability names it any more. Whichever of this and [`released`] locks
/// the table second finds what the other did.
pub(crate) fn emptied(domain: &DomainRef) {
    let removed = {
        let mut list = DOMAINS.lock_irq();
        let Some(list) = list.as_mut() else { return };
        let gone = |listed: &Listed| listed.unnamed && DomainRef::ptr_eq(&listed.domain, domain);
        let Some(index) = list.iter().position(gone) else { return };
        if domain.threads() > 0 {
            return;
        }
        list.swap_remove(index)
    };
    drop(removed);
}

/// Takes `domain`, made without a capability, off the table, so it goes
/// once the last thread and reference let go of it.
pub(crate) fn remove(domain: &DomainRef) {
    let removed = {
        let mut list = DOMAINS.lock_irq();
        let Some(list) = list.as_mut() else { return };
        let found = list.iter().position(|listed| DomainRef::ptr_eq(&listed.domain, domain));
        found.map(|index| list.swap_remove(index))
    };
    drop(removed);
}

/// Runs `f` on every domain in the table, with its lock held: `f` must not
/// take locks or allocate.
pub fn for_each(mut f: impl FnMut(&DomainRef)) {
    let list = DOMAINS.lock_irq();
    for listed in list.iter().flatten() {
        f(&listed.domain);
    }
}

/// Like [`for_each`], but gives up if another CPU holds the table: for
/// `kdb`.
pub fn try_for_each(mut f: impl FnMut(&DomainRef)) -> bool {
    let Some(list) = DOMAINS.try_lock_irq() else { return false };
    for listed in list.iter().flatten() {
        f(&listed.domain);
    }
    true
}

/// Writes the domain table, for `kdb`.
pub fn write_table(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    line(format_args!(
        "Domains (class, CPU weight, pages used / limit, peak, refused charges, threads, \
         out-of-memory stops):"
    ));
    let shown = try_for_each(|d| {
        let mut limit = radix_klog::TextBuf::<24>::new();
        let _ = match d.limit_pages() {
            u64::MAX => fmt::Write::write_str(&mut limit, "none"),
            pages => fmt::Write::write_fmt(&mut limit, format_args!("{pages}")),
        };
        let mut name = radix_klog::TextBuf::<32>::new();
        for _ in 0..d.depth() {
            name.push_str("  ");
        }
        name.push_str(d.name().as_str());
        line(format_args!(
            "  {:>3} {:<24} {:<8} {:>5} {:>8} / {:<8} {:>8} {:>6} {:>4} {:>3}{}",
            d.id(),
            name,
            d.class().name(),
            d.weight(),
            d.usage_pages(),
            limit,
            d.peak_pages(),
            d.refused(),
            d.threads(),
            d.oom_stops(),
            if d.is_stopping() { " stopping" } else { "" }
        ));
    });
    if !shown {
        line(format_args!("  another CPU holds the domain table"));
    }
}
