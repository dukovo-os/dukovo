// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Threads and scheduling (Phase 4).
//!
//! Every CPU has a run queue (`queue`) of the threads that may run there:
//! real-time threads by priority, first in first out or round robin, ahead
//! of the EEVDF fair class, whose weights come from nice levels and the
//! CPU weights of resource domains (`crate::domains`). The scheduling
//! policy itself, the queues and the topology decisions, is `radix-sched`,
//! which runs and is tested on the host; this module is the mechanism.
//!
//! A CPU switches threads only in [`reschedule`]: when the running thread
//! blocks, yields or exits, and when something more urgent is waiting
//! (`resched`), which a timer interrupt or a wake-up sets. The switch
//! happens on the way out of the interrupt, when the last spin lock is let
//! go, or at once, whichever comes first: spin locks and RCU read sections
//! hold off preemption, nothing else does. No lock is held across the
//! switch itself: a thread's context has an `on_cpu` word that the switch
//! takes and lets go of (`radix-hal`'s `Threads`), so a thread woken onto
//! another CPU while its old CPU is still saving it is simply waited for.
//!
//! Blocking and waking meet under the thread's lock: [`block`] sleeps only
//! if no [`wake`] came since the caller decided to sleep, and a sleeper may
//! wake without cause, so every wait loops on its condition (`wait`).
//! Timers ([`sleep_until`]) are per CPU and end on time: the timer is
//! re-armed for the next sleeper, slice end or tick, whichever is first.
//!
//! Wake-ups place threads with the topology (`balance`): an idle CPU
//! sharing caches first, then one on the same node. A CPU balances its
//! load against the others, level by level, at every tick (less often for
//! farther levels) and whenever it is about to go idle. On a processor
//! whose cores differ, a waking thread goes to the fastest idle CPU, and
//! a thread running alone on a slower CPU moves to a faster one that is
//! idle (ADR 0740). A thread woken by one that hands its work on and then
//! waits stays on its waker's CPU instead, which it has a moment later
//! with no idle CPU brought out of its sleep: a driver's thread says that
//! it waits ([`lazily_handing_on`]), and of a thread that may, as a
//! socket's writer, the kernel guesses from what it did before
//! ([`maybe_handing_on`], ADR 0831). Idle CPUs wait with
//! MWAIT where it works (and wakers then need no interrupt), else HLT; every
//! idle CPU polls for a while first, for as long as recent idle periods
//! suggest (`radix_sched::haltpoll`): up to 200 µs in a virtual machine
//! without MWAIT, where halting and the interrupt that ends it are each an
//! exit to the hypervisor, and up to 8 µs elsewhere, where leaving MWAIT or
//! HLT takes a microsecond or two. It polls only while another CPU has
//! work, whose threads are what would wake it (ADR 0813).
//!
//! An idle CPU's tick is paused (ADR 0812): it does nothing for a CPU
//! that runs nothing, and wakes it a hundred times a second. As the CPU
//! halts, the tick stops at once where its recent halts say this one is
//! long (`radix_sched::tickless`), else after it has come once more, and
//! it comes again as the CPU leaves idle. A halted CPU *rests*: grace
//! periods do not wait for it (`rcu`), and a CPU with a thread waiting
//! wakes it to pull (`balance::offer`).
//!
//! Exited threads are freed by the reaper thread once their CPU has
//! switched away. The correctness argument, and the TLA+ model of blocking
//! and waking, are in `docs/design/scheduler.md`.
//!
//! Lock order: wait table, then registry or a thread's lock, then a run
//! queue's (two at once in CPU order, for balancing). Every scheduler lock
//! is taken with interrupts off, because the timer interrupt takes them.

mod balance;
mod hooks;
mod queue;
pub mod rcu;
mod thread;
pub mod wait;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{self, AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_hal::{
    Cpu, CpuLocal, InterruptController, Ipi, MAX_CPUS, PageTable, Smp, Standstill, Threads, Timer,
    UserMode,
};
use radix_klog::{error, info, warn};
use radix_mm::{FRAMES, Flags, HEAP, Kmalloc};
use radix_sched::{
    CpuLoad, CpuSet, HaltPoll, HandOn, LOAD_INTERVAL_NS, Level, LoadAverage, Loads, Place, Resched,
    Split, TickPause, Topology, haltpoll, handon, idle,
};
use radix_sync::{Mutex, Once, SpinLock, SpinLockGuard};

use crate::Arch;
use crate::domains::{self, Domain, DomainError, DomainRef, JoinError};
use crate::percpu::{PerCpu, Slot};
pub use balance::rank_cores;
pub use hooks::{lockdep_last_problem, lockdep_reports, set_lockdep_expecting, write_lockdep};
use queue::{Class, Rq, Weighing};
use thread::{Context, State};
pub use thread::{Name, Policy, Run, Thread, ThreadRef};

/// Pages of stack a kernel thread gets unless it asks otherwise: 16 KiB.
pub const STACK_PAGES: usize = 4;

/// Pages of kernel stack a program's thread gets: 32 KiB. Its system calls
/// run on it, and one that copies from the program's memory may fault
/// there and read the page in from its file on the spot, which through a
/// compressed Btrfs extent takes about 10 KiB on its own (ADR 0523).
pub const USER_STACK_PAGES: usize = 8;

/// The kernel stack a thread should still have when it sleeps: deep calls
/// end waiting for a disk, and what they call while they run must fit
/// below.
const STACK_MARGIN: usize = 4096;

/// The mutex owner token used before threads exist (as `radix_sync`'s).
const NO_TOKEN: usize = 2;

/// Room for threads that the scheduler's lists start with.
const INITIAL_ROOM: usize = 64;

/// Adds `n` to `counter`, which one CPU at a time writes, each write
/// ordered after the one before by a lock or a switch: a CPU's own
/// statistics, and a thread's, written where it runs or is queued. A load
/// and a store, rather than a locked add, a few of which every switch and
/// every idle period make; a reader elsewhere sees the count before or
/// after.
#[inline(always)]
fn bump(counter: &AtomicU64, n: u64) {
    counter.store(counter.load(Ordering::Relaxed).wrapping_add(n), Ordering::Relaxed);
}

/// Starts the field after it on a cache line of its own.
#[repr(C, align(64))]
struct LineBreak;

/// The scheduler's state for one CPU, laid out a cache line at a time
/// (ADR 0556).
#[repr(C, align(64))]
struct CpuSched {
    // Line 0: what another CPU writes and reads to wake this one, and to
    // choose it for a thread. A waker reads the published load, then
    // writes the request word, one line between them; and the idle CPU,
    // which spins on the word, writes the load only as it starts work.
    /// Set when the running thread should give way, cleared by
    /// [`reschedule`]; the idle thread polls it, or watches it in MWAIT
    /// (ADR 0555). Its inbox holds the threads handed to this CPU.
    resched: Resched,
    /// The published load: queued threads, and the running real-time
    /// priority.
    running: AtomicU32,
    rt_prio: AtomicU8,
    /// Whether `running` is 2 or more, as [`balance::waiting_changed`] was
    /// last told.
    waiting: AtomicBool,
    online: AtomicBool,
    /// Whether the CPU is in an idle period: its idle thread found
    /// nothing to run, and polls or halts. Another CPU's poll reads it
    /// ([`has_work`]). The idle thread writes it beside its writes of the
    /// request word, which have the line here already.
    idling: AtomicBool,
    /// How fast the CPU is beside the others, where its processor's cores
    /// differ ([`balance::rank_cores`]); 0 until then, and where they do
    /// not.
    rank: AtomicU8,
    _rq: LineBreak,
    // Lines 1 to 5: the run queue, which other CPUs lock only to queue a
    // thread on a busy CPU, or to balance.
    rq: SpinLock<Option<Rq>>,
    // Then what this CPU alone writes as it switches and takes ticks.
    /// The token of the running thread.
    current: AtomicUsize,
    /// When the running thread's slice or quantum ends.
    slice_end: AtomicU64,
    /// The earliest sleeper's deadline.
    timer_next: AtomicU64,
    ticks: AtomicU64,
    /// The ticks that found a thread running in user mode, and in the
    /// kernel (`radix_sched::account`); the rest found it idle.
    user_ticks: AtomicU64,
    system_ticks: AtomicU64,
    /// Switches away from a thread that could have gone on: not from the
    /// idle thread, which gives way whenever work comes.
    preemptions: AtomicU64,
    /// Threads this CPU moved to another CPU than the one they ran on
    /// last, as it woke them or balanced ([`count_migration`]).
    migrations: AtomicU64,
    /// Set by a switch away from a thread that has exited, for the thread
    /// switched to, which tells the reaper (`after_switch`).
    left_dead: AtomicBool,
    /// Set while [`lazily`] wakes threads from this CPU: a thread woken
    /// here that should run at once is owed the CPU ([`CpuSched::owed`])
    /// rather than given it.
    lazy: AtomicBool,
    /// A thread woken here by [`lazily`] should have run at once: the
    /// running thread gives way at [`pay_owed`], or at its next switch.
    owed: AtomicBool,
    /// Whether the thread that wakes others from this CPU now hands on
    /// what it has, and waits ([`HANDING_ON`]) or may wait
    /// ([`MAYBE_HANDING_ON`]) once it has: a thread woken for another
    /// CPU, idle, then stays here if the waker is all this CPU runs
    /// ([`kept_by_waker`]). [`NOT_HANDING_ON`] otherwise.
    handing_on: AtomicU8,
    /// Which threads this CPU guesses wait once they have handed on, as
    /// a word (`radix_sched::HandOn`, ADR 0831).
    hand_on: AtomicU64,
    /// When the running thread handed on as one that may wait, the first
    /// time since the guess last learnt of it; 0 if it has not.
    handed_at: AtomicU64,
    /// When the thread such a wake-up kept here goes to another CPU if
    /// its waker still runs ([`grace_over`]); `u64::MAX` for none.
    kept_until: AtomicU64,
    /// Threads their wakers kept here, and those of them that went to
    /// another CPU when their grace was over.
    kept: AtomicU64,
    let_go: AtomicU64,
    /// This CPU's sleepers.
    timers: SpinLock<Option<Vec<(u64, ThreadRef), Kmalloc>>>,
    /// Balancing attempts that found nothing to move, by level.
    balance_failures: [AtomicU32; Level::ALL.len()],
    /// What kind of core the CPU is, as it said when it started
    /// ([`radix_hal::CoreKind`], by [`balance::kind_code`]).
    kind: AtomicU8,
    /// One more than the faster idle CPU the running thread, alone here,
    /// should move to at the next switch ([`balance::move_up`]); 0 for
    /// none.
    move_to: AtomicUsize,
    /// Threads moved from this CPU to a faster idle one.
    moves_up: AtomicU64,
    _idle: LineBreak,
    // What this CPU writes as an idle period ends, in a line of its own.
    /// Nanoseconds idle, in periods that have ended; while one is under
    /// way, when it began (0 while busy). `idle_seq` is odd while an ended
    /// period moves into `idle_ns`, for readers on other CPUs.
    idle_ns: AtomicU64,
    idle_since: AtomicU64,
    idle_seq: AtomicU64,
    /// Idle periods that ended while polling, and that halted, and the
    /// nanoseconds polled in both.
    polls: AtomicU64,
    halts: AtomicU64,
    poll_ns: AtomicU64,
    /// Times each idle state was entered, and nanoseconds spent in it
    /// (ADR 0795).
    state_entries: [AtomicU64; idle::MAX_STATES],
    state_ns: [AtomicU64; idle::MAX_STATES],
    /// Its busy time as [`cpu_times`] last split it, and the idle time
    /// it gave then.
    given: SpinLock<(Split, u64)>,
}

const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(CpuSched, online) < 64, "a waker's reads share the word's line");
    assert!(offset_of!(CpuSched, rq) == 64, "the run queue starts the next line");
    assert!(offset_of!(CpuSched, idle_ns).is_multiple_of(64), "idle statistics start a line");
};

impl CpuSched {
    const fn new() -> CpuSched {
        CpuSched {
            resched: Resched::new(),
            _rq: LineBreak,
            _idle: LineBreak,
            rq: SpinLock::new(None),
            current: AtomicUsize::new(0),
            running: AtomicU32::new(0),
            rt_prio: AtomicU8::new(0),
            waiting: AtomicBool::new(false),
            online: AtomicBool::new(false),
            idling: AtomicBool::new(false),
            rank: AtomicU8::new(0),
            kind: AtomicU8::new(0),
            move_to: AtomicUsize::new(0),
            moves_up: AtomicU64::new(0),
            timers: SpinLock::new(None),
            timer_next: AtomicU64::new(u64::MAX),
            slice_end: AtomicU64::new(u64::MAX),
            ticks: AtomicU64::new(0),
            user_ticks: AtomicU64::new(0),
            system_ticks: AtomicU64::new(0),
            preemptions: AtomicU64::new(0),
            migrations: AtomicU64::new(0),
            idle_ns: AtomicU64::new(0),
            idle_since: AtomicU64::new(0),
            idle_seq: AtomicU64::new(0),
            given: SpinLock::new((Split::new(), 0)),
            polls: AtomicU64::new(0),
            halts: AtomicU64::new(0),
            poll_ns: AtomicU64::new(0),
            state_entries: [const { AtomicU64::new(0) }; idle::MAX_STATES],
            state_ns: [const { AtomicU64::new(0) }; idle::MAX_STATES],
            balance_failures: [const { AtomicU32::new(0) }; Level::ALL.len()],
            left_dead: AtomicBool::new(false),
            lazy: AtomicBool::new(false),
            owed: AtomicBool::new(false),
            handing_on: AtomicU8::new(NOT_HANDING_ON),
            hand_on: AtomicU64::new(HandOn::new().bits()),
            handed_at: AtomicU64::new(0),
            kept_until: AtomicU64::new(u64::MAX),
            kept: AtomicU64::new(0),
            let_go: AtomicU64::new(0),
        }
    }

    /// Publishes the load of `rq`, the CPU's run queue, locked.
    fn publish(&self, rq: &Rq) {
        let load = rq.load();
        self.running.store(load.running, Ordering::Relaxed);
        self.rt_prio.store(load.rt_prio, Ordering::Relaxed);
        // Under the run queue's lock, so the changes come one at a time.
        let waiting = load.running >= 2;
        if self.waiting.load(Ordering::Relaxed) != waiting {
            self.waiting.store(waiting, Ordering::Relaxed);
            balance::waiting_changed(waiting);
        }
    }
}

/// [`CpuSched::handing_on`]: the wake-ups a CPU makes now are not those
/// of a thread that hands on.
const NOT_HANDING_ON: u8 = 0;
/// They are those of a thread that waits once it has handed on
/// ([`lazily_handing_on`]).
const HANDING_ON: u8 = 1;
/// They are those of a thread that may wait once it has
/// ([`maybe_handing_on`]).
const MAYBE_HANDING_ON: u8 = 2;

static CPUS: PerCpu<CpuSched> = PerCpu::new([const { Slot::new(CpuSched::new()) }; MAX_CPUS]);
static TOPOLOGY: Once<Topology<Kmalloc>> = Once::new();
/// Every thread until the reaper frees it.
static REGISTRY: SpinLock<Option<Vec<ThreadRef, Kmalloc>>> = SpinLock::new(None);
/// Exited threads waiting for the reaper.
static ZOMBIES: SpinLock<Option<Vec<ThreadRef, Kmalloc>>> = SpinLock::new(None);
/// What the reaper waits on: how many switches away from exited threads
/// are done.
static REAPER: AtomicU64 = AtomicU64::new(0);
/// The reaper, once it runs.
static REAPER_THREAD: Once<ThreadRef> = Once::new();
/// Threads every list has room for.
static ROOM: AtomicUsize = AtomicUsize::new(0);
/// Held while the lists grow.
static GROWING: Mutex<()> = Mutex::new(());
static THREADS: AtomicUsize = AtomicUsize::new(0);
/// Numbers threads and processes from one count, as Linux numbers its
/// tasks, so that a process's first thread can have the process's number
/// and `gettid()` is `getpid()` in it (Phase 8). 1 is the first
/// process's.
static NEXT_ID: AtomicU64 = AtomicU64::new(2);
/// Set once the hooks are registered and the boot CPU runs threads.
static STARTED: AtomicBool = AtomicBool::new(false);
/// The CPUs that run threads.
static ONLINE: SpinLock<CpuSet> = SpinLock::new(CpuSet::EMPTY);
static TICK_NS: AtomicU64 = AtomicU64::new(10_000_000);
/// The load averages (`radix_sched::account`), and when they are next
/// sampled.
static LOAD: SpinLock<LoadAverage> = SpinLock::new(LoadAverage::new());
static NEXT_LOAD_NS: AtomicU64 = AtomicU64::new(LOAD_INTERVAL_NS);
/// Whether idle CPUs pause their ticks ([`pause_idle_ticks`]).
static TICKS_PAUSE: AtomicBool = AtomicBool::new(false);
/// Threads waiting for a disk to carry out their request, which the load
/// averages count as Linux counts them.
pub static DISK_WAITERS: AtomicU64 = AtomicU64::new(0);

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// The kernel's clock.
pub fn now_ns() -> u64 {
    Arch::now_ns()
}

/// Nanoseconds the running thread has run up to `now`, the time.
/// [`Thread::runtime_ns`] is behind that by the time since its run queue
/// last charged it: at a switch or a tick.
pub fn ran_ns(now: u64) -> u64 {
    let Some(me) = running() else { return 0 };
    let guard = CPUS.get(Arch::current_cpu()).rq.lock_irq();
    // The thread may run on another CPU since its number was read, where it
    // was charged as it came.
    let uncharged = guard.as_ref().map_or(0, |rq| rq.uncharged(&me, now));
    me.runtime_ns() + uncharged
}

/// A number no thread or process has had since boot.
pub fn take_number() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Why a thread could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// No memory for its stack or bookkeeping.
    NoMemory,
    /// Its domain's memory limit has no room for its stack.
    OverLimit,
    /// A nice level or priority out of range.
    InvalidPolicy,
    /// Its affinity names no CPU that runs threads.
    NoCpu,
    /// Its domain is being stopped for want of memory.
    Stopping,
    /// Its domain, or one above it, has as many threads as its limit.
    TooManyThreads,
    /// The scheduler is not running yet.
    NotStarted,
}

impl fmt::Display for SpawnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SpawnError::NoMemory => "out of memory",
            SpawnError::OverLimit => "the domain's memory limit has no room for the stack",
            SpawnError::InvalidPolicy => "the nice level or priority is out of range",
            SpawnError::NoCpu => "the affinity names no CPU that runs threads",
            SpawnError::Stopping => "the domain is being stopped for want of memory",
            SpawnError::TooManyThreads => "the domain has as many threads as its limit allows",
            SpawnError::NotStarted => "the scheduler is not running yet",
        })
    }
}

/// How to make a thread.
#[derive(Clone)]
pub struct Options {
    policy: Policy,
    affinity: Option<CpuSet>,
    /// Whether `affinity` is passed on from the maker, and so runs on the
    /// domain's CPUs if it names none of them, rather than failing.
    inherited: bool,
    domain: Option<DomainRef>,
    stack_pages: usize,
    user: Option<crate::user::UserRef>,
    held: bool,
    number: Option<u64>,
    replacing: Option<ThreadRef>,
}

impl Options {
    /// Fair at nice 0, on any CPU, in the root domain, with
    /// [`STACK_PAGES`] of stack.
    pub fn new() -> Options {
        Options {
            policy: Policy::DEFAULT,
            affinity: None,
            inherited: false,
            domain: None,
            stack_pages: STACK_PAGES,
            user: None,
            held: false,
            number: None,
            replacing: None,
        }
    }

    /// Numbered `number`, which [`take_number`] gave and no other thread
    /// has: a process's first thread has the process's number.
    pub fn number(mut self, number: u64) -> Options {
        self.number = Some(number);
        self
    }

    /// With `pages` pages of stack, not [`STACK_PAGES`]: for a thread that
    /// must call something with a frame too big for those (ADR 0058).
    pub fn stack_pages(mut self, pages: usize) -> Options {
        self.stack_pages = pages.max(STACK_PAGES);
        self
    }

    /// Made but not started until [`release`]d (Phase 8), so that its
    /// maker can finish setting it up (its thread pointer and registers)
    /// before it first runs on any CPU.
    pub fn held(mut self) -> Options {
        self.held = true;
        self
    }

    /// With this policy.
    pub fn policy(mut self, policy: Policy) -> Options {
        self.policy = policy;
        self
    }

    /// Only on these CPUs: [`spawn`] fails with [`SpawnError::NoCpu`] if
    /// none of them is an online CPU of its domain.
    pub fn affinity(mut self, cpus: CpuSet) -> Options {
        self.affinity = Some(cpus);
        self.inherited = false;
        self
    }

    /// Asking for these CPUs, as the thread making it asked for them
    /// ([`Thread::requested_cpus`]): it runs on those of them its domain
    /// has, or on all its domain's CPUs if it has none of them (ADR 0942),
    /// as a process forked into another cgroup does on Linux.
    pub fn inherit_affinity(mut self, cpus: CpuSet) -> Options {
        self.affinity = Some(cpus);
        self.inherited = true;
        self
    }

    /// Only on CPU `cpu`.
    pub fn pinned(self, cpu: usize) -> Options {
        self.affinity(CpuSet::single(cpu))
    }

    /// In this resource domain.
    pub fn domain(mut self, domain: DomainRef) -> Options {
        self.domain = Some(domain);
        self
    }

    /// A thread of a program: it runs in the program's address space.
    pub fn user(mut self, user: crate::user::UserRef) -> Options {
        self.user = Some(user);
        self
    }

    /// In the place of `thread`, which is about to exit (`exec`'s caller,
    /// for the new program's thread): in the same domain it takes over
    /// `thread`'s place there, so that the domain never counts both, as
    /// Linux's `exec` keeps one task.
    pub fn replacing(mut self, thread: ThreadRef) -> Options {
        self.replacing = Some(thread);
        self
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

// ---- Setting up ----

/// Turns the code running on the boot CPU into the first thread, `kmain`,
/// pinned to that CPU, gives the CPU its idle thread, and registers the
/// timer and preemption handlers and the lock hooks. Call once, after
/// `Arch::init` and `domains::init`, with interrupts off.
pub fn init(lockdep: Option<bool>) {
    let cpu = Arch::current_cpu();
    let mut topology = Topology::flat_in(Arch::cpu_count(), kmalloc());
    for index in 0..Arch::cpu_count() {
        if let Some(place) = Arch::cpu_place(index) {
            topology.set_place(
                index,
                Place {
                    package: place.package,
                    cache: place.cache,
                    core: place.core,
                    node: place.node,
                },
            );
        }
    }
    let nodes = FRAMES.nodes();
    for a in 0..nodes {
        for b in 0..nodes {
            topology.set_distance(a, b, FRAMES.distance(a, b));
        }
    }
    // Without memory for them, the spans are worked out at each look.
    let _ = topology.finish();
    let _ = TOPOLOGY.set(topology);
    if Arch::tick_hz() > 0 {
        TICK_NS.store(1_000_000_000 / u64::from(Arch::tick_hz()), Ordering::Relaxed);
    }
    // Room for every CPU's idle thread and worker, and some more.
    let room = INITIAL_ROOM.max(2 * Arch::cpu_count() + INITIAL_ROOM / 2);
    ROOM.store(room, Ordering::Relaxed);
    // `kmain` and this CPU's idle thread.
    THREADS.store(2, Ordering::Relaxed);
    let made = (|| {
        let mut registry = Vec::new_in(kmalloc());
        registry.try_reserve_exact(room).ok()?;
        let mut zombies = Vec::new_in(kmalloc());
        zombies.try_reserve_exact(room).ok()?;
        *REGISTRY.lock_irq() = Some(registry);
        *ZOMBIES.lock_irq() = Some(zombies);
        wait::init(room, kmalloc()).then_some(())?;
        let kmain = make_thread(
            take_number(),
            Name::new("kmain"),
            Arch::adopt_current()?,
            idle_main,
            0,
            Policy::DEFAULT,
            CpuSet::single(cpu),
            CpuSet::single(cpu),
            domains::root(),
            0,
            None,
        )
        .ok()?;
        let idle = idle_thread(cpu, Arch::new_context(thread_start, 0, STACK_PAGES)?)?;
        kmain.state.lock_irq().run = Run::Ready;
        start_cpu_with(cpu, &kmain, idle, true)?;
        Some(())
    })();
    if made.is_none() {
        panic!("Scheduler: no memory for the boot CPU's threads");
    }
    Arch::set_timer_handler(on_timer);
    <Arch as Threads>::set_preempt_handler(on_preempt);
    hooks::init(lockdep.unwrap_or(cfg!(debug_assertions)));
    STARTED.store(true, Ordering::Release);
    let (_, idle) = Arch::idle_mode();
    info!(
        "Scheduler: EEVDF fair class ({} ms slices) and FIFO and round-robin real-time classes; \
         timer {}, idle with {idle}; extended state {}",
        radix_sched::BASE_SLICE_NS / 1_000_000,
        Arch::timer_mode(),
        <Arch as Threads>::extended_state()
    );
    info!(
        "Lock checker: {}",
        if hooks::lockdep_enabled() {
            "on; every spin lock and mutex is checked for lock-order and interrupt-safety bugs"
        } else {
            "off (the lockdep flag turns it on)"
        }
    );
}

/// The CPU `cpu` becomes a scheduler CPU: the code running now, on its
/// start-up stack, becomes its idle thread. Called by each other CPU as it
/// starts, with interrupts off; never returns.
pub fn run_cpu(cpu: usize) -> ! {
    reserve_thread();
    let started = (|| {
        let idle = idle_thread(cpu, Arch::adopt_current()?)?;
        start_cpu_with(cpu, &idle.clone(), idle, false)
    })();
    if started.is_none() {
        error!("Scheduler: no memory to start CPU {cpu}; it stays idle");
        loop {
            Arch::wait_for_interrupt();
        }
    }
    idle_loop(cpu)
}

/// Starts the scheduler's own threads: the reaper, the workers of `work`,
/// and the out-of-memory supervisor. Call from `kmain` once the other CPUs
/// are up.
pub fn start_threads() {
    let made = spawn("reaper", reaper_main, 0, Options::new().policy(Policy::Fair { nice: -5 }));
    match made {
        Ok(reaper) => {
            let _ = REAPER_THREAD.set(reaper);
        }
        Err(err) => panic!("Scheduler: could not start the reaper: {err}"),
    }
    let nodes = FRAMES.nodes();
    info!(
        "Scheduler: {} CPUs run threads, on {nodes} NUMA node{}",
        online().len(),
        if nodes == 1 { "" } else { "s" }
    );
}

fn idle_thread(cpu: usize, context: Context) -> Option<ThreadRef> {
    let idle = make_thread(
        take_number(),
        Name::numbered("idle/", cpu),
        context,
        idle_main,
        cpu,
        Policy::Fair { nice: 19 },
        CpuSet::single(cpu),
        CpuSet::single(cpu),
        domains::root(),
        0,
        None,
    )
    .ok()?;
    // Never queued, always ready: it runs whenever nothing else is.
    idle.state.lock_irq().run = Run::Ready;
    Some(idle)
}

/// Makes a thread in `domain`, which `charged` pages were charged to for
/// it, and puts it in the registry; in the place of `replacing`, if that
/// is in the same domain ([`Options::replacing`]). On failure the charge
/// is given back: here if the domain refused the thread, or by the thread
/// itself, made and dropped, as it leaves the domain.
#[allow(clippy::too_many_arguments)]
fn make_thread(
    id: u64,
    name: Name,
    context: Context,
    entry: fn(usize),
    arg: usize,
    policy: Policy,
    requested: CpuSet,
    affinity: CpuSet,
    domain: DomainRef,
    charged: u64,
    replacing: Option<&ThreadRef>,
) -> Result<ThreadRef, SpawnError> {
    let joined = match replacing {
        Some(old) if Arc::ptr_eq(old.domain(), &domain) => old.hand_over_domain(),
        _ => domain.thread_joined(),
    };
    if let Err(refused) = joined {
        domain.uncharge(charged);
        return Err(match refused {
            JoinError::Stopping => SpawnError::Stopping,
            JoinError::TooManyThreads => SpawnError::TooManyThreads,
        });
    }
    let thread =
        Thread::new(id, name, context, entry, arg, policy, requested, affinity, domain, charged);
    let thread = Arc::try_new_in(thread, kmalloc()).map_err(|_| SpawnError::NoMemory)?;
    {
        let mut registry = REGISTRY.lock_irq();
        let registry = registry.as_mut().ok_or(SpawnError::NoMemory)?;
        registry.push_within_capacity(thread.clone()).map_err(|_| SpawnError::NoMemory)?;
    }
    // A stop that marked the domain after it joined may have looked
    // through the registry before it was there (`oom::stop_threads`
    // marks first, then looks): it stops all the same.
    if thread.domain().is_stopping() {
        thread.request_stop();
    }
    // As for a stop: a freeze marks its domain first, then walks the
    // registry (`user::hold::freeze`). The thread waits before its first
    // instruction in user mode.
    if thread.domain().holds_thread(true) {
        thread.set_held();
    }
    // As for a stop: a change of the domain's CPUs stores them first, then
    // walks the registry (`place_within`), which may have missed it.
    if domains::any_cpus_set() {
        let online = online();
        place(&thread, &mut thread.state.lock_irq(), &online);
    }
    Ok(thread)
}

/// Counts one more thread for the lists' room, before making it.
fn reserve_thread() -> usize {
    THREADS.fetch_add(1, Ordering::Relaxed) + 1
}

fn start_cpu_with(cpu: usize, current: &ThreadRef, idle: ThreadRef, boot: bool) -> Option<()> {
    let now = Arch::now_ns();
    let room = ROOM.load(Ordering::Relaxed);
    let tick = TICK_NS.load(Ordering::Relaxed);
    let mut rq = Rq::new(current.clone(), idle, now, room, kmalloc(), tick)?;
    let mut timers = Vec::new_in(kmalloc());
    timers.try_reserve_exact(room).ok()?;
    if boot {
        // `kmain` is a ready fair thread like any other.
        let state = current.state.lock_irq();
        rq.enqueue(current.clone(), Class::of(&state, true));
        drop(state);
        rq.pick();
    }
    current.cpu.store(cpu, Ordering::Relaxed);
    let slot = CPUS.get(cpu);
    slot.kind.store(balance::kind_code(Arch::core_kind()), Ordering::Relaxed);
    *slot.timers.lock_irq() = Some(timers);
    slot.current.store(current.token(), Ordering::Relaxed);
    // Each CPU starts its own scheduling, so this is that CPU's word.
    Arch::set_running_word(current.token());
    {
        let mut guard = slot.rq.lock_irq();
        slot.publish(&rq);
        *guard = Some(rq);
    }
    slot.online.store(true, Ordering::Release);
    ONLINE.lock_irq().insert(cpu);
    Some(())
}

/// The fair class's base slice: [`radix_sched::BASE_SLICE_NS`] at
/// start, and what the kernel setting `sched.slice_us` sets (ADR 0476).
static SLICE_NS: AtomicU64 = AtomicU64::new(radix_sched::BASE_SLICE_NS);

/// The fair class's base slice, in nanoseconds.
pub fn slice_ns() -> u64 {
    SLICE_NS.load(Ordering::Relaxed)
}

/// Sets the fair class's base slice on every CPU: each thread has it from
/// its next turn, and a CPU that comes online later from the start.
pub fn set_slice_ns(slice_ns: u64) {
    SLICE_NS.store(slice_ns, Ordering::Relaxed);
    for cpu in 0..MAX_CPUS {
        if let Some(rq) = CPUS.get(cpu).rq.lock_irq().as_mut() {
            rq.set_slice_ns(slice_ns);
        }
    }
}

/// The CPUs that run threads.
pub fn online() -> CpuSet {
    *ONLINE.lock_irq()
}

/// Lets idle CPUs pause their ticks from now on (ADR 0812). Boot calls it
/// once it has seen every CPU's timer tick, which it could not tell of a
/// CPU that stopped ticking as it went idle.
pub fn pause_idle_ticks() {
    TICKS_PAUSE.store(true, Ordering::Relaxed);
}

/// Whether the scheduler runs.
pub fn started() -> bool {
    STARTED.load(Ordering::Acquire)
}

// ---- Making room ----

/// Makes sure every queue, timer list and table has room for `threads`
/// threads, allocating outside their locks.
fn make_room(threads: usize) -> Result<(), SpawnError> {
    if threads <= ROOM.load(Ordering::Acquire) {
        return Ok(());
    }
    let _growing = GROWING.lock();
    let room = ROOM.load(Ordering::Acquire);
    if threads <= room {
        return Ok(());
    }
    let room = threads.max(room * 2);
    grow_list(&REGISTRY, room)?;
    grow_list(&ZOMBIES, room)?;
    if !wait::grow(room, kmalloc()) {
        return Err(SpawnError::NoMemory);
    }
    for cpu in online().iter() {
        let slot = CPUS.get(cpu);
        let (mut fair, mut rt) = (Vec::new_in(kmalloc()), Vec::new_in(kmalloc()));
        fair.try_reserve_exact(room).map_err(|_| SpawnError::NoMemory)?;
        rt.try_reserve_exact(room).map_err(|_| SpawnError::NoMemory)?;
        let old = slot.rq.lock_irq().as_mut().map(|rq| rq.grow(fair, rt));
        drop(old);
        let mut timers = Vec::new_in(kmalloc());
        timers.try_reserve_exact(room).map_err(|_| SpawnError::NoMemory)?;
        let old = {
            let mut list = slot.timers.lock_irq();
            match list.as_mut() {
                Some(list) => {
                    while let Some(entry) = list.pop() {
                        let _ = timers.push_within_capacity(entry);
                    }
                    Some(core::mem::replace(list, timers))
                }
                None => None,
            }
        };
        drop(old);
    }
    ROOM.store(room, Ordering::Release);
    Ok(())
}

fn grow_list(
    list: &SpinLock<Option<Vec<ThreadRef, Kmalloc>>>,
    room: usize,
) -> Result<(), SpawnError> {
    let mut fresh = Vec::new_in(kmalloc());
    fresh.try_reserve_exact(room).map_err(|_| SpawnError::NoMemory)?;
    let old = {
        let mut guard = list.lock_irq();
        let Some(list) = guard.as_mut() else { return Err(SpawnError::NotStarted) };
        while let Some(thread) = list.pop() {
            let _ = fresh.push_within_capacity(thread);
        }
        fresh.reverse();
        core::mem::replace(list, fresh)
    };
    drop(old);
    Ok(())
}

// ---- Threads ----

/// Makes a thread that runs `entry(arg)` and starts it. It exits when
/// `entry` returns, or by calling [`exit`].
pub fn spawn(
    name: &str,
    entry: fn(usize),
    arg: usize,
    options: Options,
) -> Result<ThreadRef, SpawnError> {
    if !started() {
        return Err(SpawnError::NotStarted);
    }
    if !options.policy.is_valid() {
        return Err(SpawnError::InvalidPolicy);
    }
    let domain = options.domain.unwrap_or_else(domains::root);
    let requested = options.affinity.unwrap_or(CpuSet::first(MAX_CPUS));
    let cpus = domain.effective_cpus(&online());
    if cpus.is_empty() || !options.inherited && requested.and(&cpus).is_empty() {
        return Err(SpawnError::NoCpu);
    }
    let allowed = requested.narrow(&cpus);
    if domain.is_stopping() {
        return Err(SpawnError::Stopping);
    }
    let charged = options.stack_pages as u64 + 1;
    let server = options.user.as_ref().is_some_and(|user| user.process.is_server());
    domain.charge_for(charged, server).map_err(|err| match err {
        DomainError::OverLimit => SpawnError::OverLimit,
        _ => SpawnError::NoMemory,
    })?;
    let made = (|| {
        make_room(reserve_thread())?;
        Arch::new_context(thread_start, 0, options.stack_pages).ok_or(SpawnError::NoMemory)
    })();
    let made = match made {
        Ok(context) => make_thread(
            options.number.unwrap_or_else(take_number),
            Name::new(name),
            context,
            entry,
            arg,
            options.policy,
            requested,
            allowed,
            domain.clone(),
            charged,
            options.replacing.as_ref(),
        ),
        Err(err) => {
            domain.uncharge(charged);
            Err(err)
        }
    };
    // make_thread gives the charge back itself when it fails: a thread it
    // made and dropped did, as it left.
    let thread = match made {
        Ok(thread) => thread,
        Err(err) => {
            THREADS.fetch_sub(1, Ordering::Relaxed);
            return Err(err);
        }
    };
    if let Some(user) = options.user {
        // Before its first switch, which loads the space.
        Arch::attach_space(&thread.context, user.space().arch());
        user.space().set_running();
        let _ = thread.user.set(user);
    }
    if !options.held {
        release(&thread);
    }
    Ok(thread)
}

/// Starts a thread that [`spawn`] made held; a thread already started is
/// left as it is.
pub fn release(thread: &ThreadRef) {
    let mut state = thread.state.lock_irq();
    if matches!(state.run, Run::New) {
        state.run = Run::Ready;
        enqueue_ready(thread, &mut state, true);
    }
}

/// The running thread, once the scheduler runs on this CPU.
pub fn current() -> Option<ThreadRef> {
    running().map(|me| ThreadRef::clone(&me))
}

/// The running thread, borrowed: finding it takes no lock and leaves its
/// reference count alone, which matters on the system call path.
///
/// A thread lives at least as long as it runs: the run queue holds it
/// while it is current, and the reaper frees it only once its CPU has
/// switched away for good. So the running code may look at itself through
/// a borrowed reference, wherever it moves meanwhile, as long as the
/// reference stays with it: [`Running`] can be neither sent to another
/// thread nor kept past the code that took it, and cloning the
/// [`ThreadRef`] it derefs to makes a counted reference as usual.
pub fn running() -> Option<Running> {
    borrow(current_token())
}

/// The running thread from its token, read from its CPU's `current` with
/// the thread unable to move ([`running`]).
fn borrow(token: usize) -> Option<Running> {
    if token == 0 {
        return None;
    }
    #[allow(unsafe_code)]
    // SAFETY: `token` is the address of the running thread's `Thread`
    // inside the allocation of its `ThreadRef` (`Thread::token`), alive as
    // said above. The reference made here is never dropped, so it never
    // gives back a count it did not take; the allocator handle it carries
    // frees through the same heap as any other (`Kmalloc`).
    let thread =
        unsafe { ThreadRef::from_raw_in(token as *const Thread, HEAP.with(Flags::ATOMIC)) };
    Some(Running { thread: core::mem::ManuallyDrop::new(thread), _here: core::marker::PhantomData })
}

/// The running thread, borrowed ([`running`]).
pub struct Running {
    thread: core::mem::ManuallyDrop<ThreadRef>,
    /// Neither `Send` nor `Sync`: it stays with the code that took it.
    _here: core::marker::PhantomData<*const ()>,
}

impl core::ops::Deref for Running {
    type Target = ThreadRef;

    fn deref(&self) -> &ThreadRef {
        &self.thread
    }
}

/// A counted reference to a thread in one word: a [`ThreadRef`] without
/// its allocator handle, for a list that keeps threads in a cache line
/// beside other things, as a futex's does its oldest waiter. Every
/// thread's handle frees through the same heap, so the reference made
/// back from it ([`ThinRef::into_ref`]) frees as the first would.
pub struct ThinRef(usize);

impl ThinRef {
    /// `thread`'s reference, in one word.
    pub fn new(thread: ThreadRef) -> ThinRef {
        ThinRef(ThreadRef::into_raw_with_allocator(thread).0.addr())
    }

    /// The reference again, as a [`ThreadRef`].
    pub fn into_ref(self) -> ThreadRef {
        let thin = core::mem::ManuallyDrop::new(self);
        core::mem::ManuallyDrop::into_inner(handed(thin.0))
    }
}

impl core::ops::Deref for ThinRef {
    type Target = Thread;

    #[allow(unsafe_code)]
    fn deref(&self) -> &Thread {
        // SAFETY: the word is the address of the thread, which the count
        // it holds keeps alive for as long as `self`.
        unsafe { &*(self.0 as *const Thread) }
    }
}

impl Drop for ThinRef {
    fn drop(&mut self) {
        drop(core::mem::ManuallyDrop::into_inner(handed(self.0)));
    }
}

/// The running thread's token (its address), or 0 before threads run.
pub fn current_token() -> usize {
    // One read of this CPU's word, which a migration cannot split, so no
    // need to hold preemption off between finding the CPU and reading it.
    Arch::running_word()
}

/// Whether the running code may sleep: it is a thread, with interrupts on
/// and preemption allowed.
pub fn can_sleep() -> bool {
    started()
        && current_token() != 0
        && Arch::interrupts_enabled()
        && Arch::preempt_count() == 0
        && Arch::interrupt_depth() == 0
}

/// Whether the running thread has been asked to stop (the out-of-memory
/// policy asks every thread of a domain it stops): long-running kernel
/// threads check it and return.
pub fn should_stop() -> bool {
    running().is_some_and(|me| me.should_stop())
}

/// Whether the running thread's wait should end early: it has been asked
/// to stop, or has a signal to take (Phase 8). Waits a signal may cut
/// short return `Interrupted` when it holds.
pub fn interrupted() -> bool {
    running().is_some_and(|me| me.interrupted())
}

/// Gives the CPU to another thread of the same class, if one waits.
pub fn yield_now() {
    reschedule(Switch::Yield);
}

/// Sleeps until [`wake`] is called for the running thread, unless it has
/// been already since the thread last woke. It may also return without
/// cause, so callers loop until what they wait for has happened.
pub fn block(reason: &'static str) {
    reschedule(Switch::Block(reason));
}

/// Wakes `thread` if it is blocked; otherwise its next [`block`] returns
/// at once. Returns whether it was blocked. Works from interrupt handlers.
pub fn wake(thread: &ThreadRef) -> bool {
    thread.wake_pending.store(true, Ordering::SeqCst);
    // Masked until the thread is queued or handed over: a waker moved to
    // another CPU meanwhile could find itself on the CPU it hands to.
    masked(|| wake_masked(thread, Count::Make))
}

/// Like [`wake`], for a caller done with its reference to `thread` once
/// it is woken, as a futex waker is with its waiter's: the reference goes
/// with the thread to the queue or inbox it joins. A wake-up otherwise
/// counts a reference for that queue or inbox, and the caller then drops
/// its own, two locked writes to a line the thread's own CPU wrote last,
/// each taking the line from that CPU.
pub fn wake_given(thread: ThreadRef) -> bool {
    thread.wake_pending.store(true, Ordering::SeqCst);
    let (entry, _) = ThreadRef::into_raw_with_allocator(thread);
    let thread = handed(entry.addr());
    let woke = masked(|| wake_masked(&thread, Count::Given));
    if !woke {
        // With interrupts on, as any reference that may be the last.
        drop(core::mem::ManuallyDrop::into_inner(thread));
    }
    woke
}

/// Where the counted reference that a woken thread's queue or inbox holds
/// comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Count {
    /// Counted as the thread is placed.
    Make,
    /// The waker's own, made into an inbox entry ([`handed`]): the
    /// reference the wake-up was given, or the one it counted before
    /// trying [`hand_over_to_idle`].
    Given,
}

/// The counted reference to `thread` that its queue or inbox takes, as
/// `count` says.
fn counted(thread: &ThreadRef, count: Count) -> ThreadRef {
    match count {
        Count::Make => thread.clone(),
        Count::Given => {
            core::mem::ManuallyDrop::into_inner(handed(ThreadRef::as_ptr(thread).addr()))
        }
    }
}

/// Runs `wake` with preemption held off and interrupts masked, and lets
/// them go in the order a lock taken with `lock_irq` does: interrupts
/// first, so that letting preemption go gives this CPU at once to a
/// thread just woken here that should have it. Let go the other way, the
/// switch would wait for the next lock let go with interrupts on, often
/// the waker's next system call, or for a tick.
#[inline(always)]
fn masked(wake: impl FnOnce() -> bool) -> bool {
    Arch::preempt_disable();
    let were = Arch::disable_interrupts();
    let woke = wake();
    Arch::restore_interrupts(were);
    preempt_enable();
    woke
}

/// [`wake`], with interrupts masked, and the queue's or inbox's reference
/// from where `count` says, taken only if the thread was blocked.
fn wake_masked(thread: &ThreadRef, mut count: Count) -> bool {
    let mut state = thread.state.lock();
    if !matches!(state.run, Run::Blocked(_)) {
        return false;
    }
    thread.wake_pending.store(false, Ordering::Relaxed);
    state.run = Run::Ready;
    let previous = thread.cpu.load(Ordering::Relaxed);
    // The CPU it ran on last, idle, is where `choose_cpu` would put it:
    // tried first, reading nothing of that CPU's (`hand_over_to_idle`).
    // Not for a thread its waker keeps by it, which is queued here
    // whichever CPU is idle (`place_woken`).
    if previous != Arch::current_cpu()
        && state.affinity.contains(previous)
        && balance::fastest(previous)
        && kept_by_waker(&state).is_none()
    {
        let entry = entry_of(thread, count);
        count = Count::Given;
        thread.handed_next.store(0, Ordering::Relaxed);
        if CPUS.get(previous).resched.hand_over_to_idle(entry) {
            // The thread's lock goes as the idle CPU starts its switch,
            // before that CPU takes it to queue the thread.
            return true;
        }
    }
    let target = choose_cpu(previous, &state);
    place_woken(thread, state, target, count);
    true
}

/// The address of `thread` as an inbox entry, on a counted reference
/// that the entry then holds: counted now, or the one `count` says the
/// waker has already made into an entry.
fn entry_of(thread: &ThreadRef, count: Count) -> usize {
    match count {
        Count::Make => ThreadRef::into_raw_with_allocator(thread.clone()).0.addr(),
        Count::Given => ThreadRef::as_ptr(thread).addr(),
    }
}

/// Puts `thread`, just made ready under its lock `state`, on CPU `target`:
/// handed to it ([`hand_over`]) once the lock is let go, if `target` is
/// another CPU and idle, or queued on this one if its waker keeps it
/// ([`kept_by_waker`]); otherwise queued on `target`. The queue's or
/// inbox's reference comes from where `count` says. With interrupts
/// masked, so that a waker moved meanwhile cannot find itself on the CPU
/// it hands to.
fn place_woken(
    thread: &ThreadRef,
    mut state: SpinLockGuard<'_, State>,
    target: usize,
    count: Count,
) {
    let here = Arch::current_cpu();
    if target == here || CPUS.get(target).running.load(Ordering::Relaxed) != 0 {
        bump(&thread.stats.wakeups, 1);
        enqueue_counted(thread, counted(thread, count), &mut state, false, target);
        return;
    }
    // Another CPU, idle, unless the waker keeps the thread by it.
    if let Some(kept) = kept_by_waker(&state) {
        let slot = CPUS.get(here);
        bump(&thread.stats.wakeups, 1);
        bump(&slot.kept, 1);
        if queue_counted(thread, counted(thread, count), &mut state, false, here) {
            // It runs when its waker waits, as a thread `lazily` woke.
            slot.owed.store(true, Ordering::Relaxed);
        }
        drop(state);
        if kept == Kept::WithGrace {
            let until = Arch::now_ns().saturating_add(handon::GRACE_NS);
            slot.kept_until.store(until, Ordering::Relaxed);
            arm(here);
        }
        return;
    }
    if target != thread.cpu.load(Ordering::Relaxed) {
        count_migration(thread);
    }
    thread.cpu.store(target, Ordering::Relaxed);
    drop(state);
    hand_over(thread, entry_of(thread, count), target);
}

/// How long a thread woken for another CPU, idle, stays on its waker's
/// instead ([`kept_by_waker`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// Until its waker waits, which the waker does next.
    Surely,
    /// Until its waker waits, or until its grace is over if the waker
    /// goes on ([`grace_over`]).
    WithGrace,
}

/// Whether the thread of `state`, woken for another CPU that is idle,
/// should stay on this one, and how: its waker is handing on what it has
/// and is all this CPU runs, the thread may run here, and where a
/// processor's cores differ this one is of the fastest. A real-time
/// thread goes where its priority sends it. A CPU with more to run keeps
/// nothing: behind the others the thread could wait a slice while a CPU
/// sat idle.
///
/// A waker that waits once it has handed on ([`lazily_handing_on`])
/// keeps the thread. Of one that may wait ([`maybe_handing_on`]) this
/// CPU's guess says whether it keeps it, with a grace, and the time is
/// noted for the guess to learn from what the waker does next (ADR
/// 0831). With interrupts masked.
fn kept_by_waker(state: &State) -> Option<Kept> {
    let here = Arch::current_cpu();
    let slot = CPUS.get(here);
    let handing_on = slot.handing_on.load(Ordering::Relaxed);
    if handing_on == NOT_HANDING_ON {
        return None;
    }
    let fastest = TOPOLOGY.get().is_none_or(|topology| {
        !topology.is_ranked() || slot.rank.load(Ordering::Relaxed) == balance::FASTEST
    });
    let may_stay = fastest
        && state.rt_prio() == 0
        && state.affinity.contains(here)
        && slot.running.load(Ordering::Relaxed) <= 1;
    if !may_stay {
        return None;
    }
    if handing_on == HANDING_ON {
        return Some(Kept::Surely);
    }
    if slot.handed_at.load(Ordering::Relaxed) == 0 {
        // Never 0, which says that the thread has not handed on.
        slot.handed_at.store(Arch::now_ns().max(1), Ordering::Relaxed);
    }
    let guess = HandOn::from_bits(slot.hand_on.load(Ordering::Relaxed));
    guess.keeps(slot.current.load(Ordering::Relaxed)).then_some(Kept::WithGrace)
}

/// Teaches this CPU's guess, kept in `slot`, that the thread at address
/// `waker` waited in time once it had handed on, or went on. Only this
/// CPU writes its guess, with interrupts masked.
fn learn(slot: &CpuSched, waker: usize, waited: bool) {
    let mut guess = HandOn::from_bits(slot.hand_on.load(Ordering::Relaxed));
    guess.record(waker, waited);
    slot.hand_on.store(guess.bits(), Ordering::Relaxed);
}

/// The running thread, at address `waker`, leaves this CPU at `now`, to
/// wait (`waits`) or because it is preempted or ends. If it handed on as
/// one that may wait, the guess learns whether it waits now, and in time;
/// preempted or ended, it has shown neither. A thread it kept runs or
/// waits like any other from here, so its grace ends. Returns whether the
/// timer may be armed for that grace, which the switch then takes back.
fn hand_on_ends(slot: &CpuSched, waker: usize, now: u64, waits: bool) -> bool {
    let handed_at = slot.handed_at.load(Ordering::Relaxed);
    if handed_at != 0 {
        slot.handed_at.store(0, Ordering::Relaxed);
        if waits {
            learn(slot, waker, HandOn::in_time(now.saturating_sub(handed_at)));
        }
    }
    if slot.kept_until.load(Ordering::Relaxed) == u64::MAX {
        return false;
    }
    slot.kept_until.store(u64::MAX, Ordering::Relaxed);
    true
}

/// The grace of a thread kept on this CPU, `cpu`, is over, and the thread
/// that kept it by handing on still runs: it went on, and the guess
/// learns so. The kept thread goes to an idle CPU, which runs it at once
/// ([`balance::send_on`]); if none can take it, it has this CPU as soon
/// as the queue gives it. From the timer interrupt.
fn grace_over(cpu: usize, slot: &CpuSched, now: u64) {
    slot.kept_until.store(u64::MAX, Ordering::Relaxed);
    if slot.handed_at.load(Ordering::Relaxed) != 0 {
        slot.handed_at.store(0, Ordering::Relaxed);
        learn(slot, slot.current.load(Ordering::Relaxed), false);
    }
    if balance::send_on(cpu, now) {
        bump(&slot.let_go, 1);
    } else if slot.owed.load(Ordering::Relaxed) {
        slot.owed.store(false, Ordering::Relaxed);
        slot.resched.request();
    }
}

/// Makes a thread that has been asked to stop, or marked as having a
/// signal to take, look on its way back to user mode soon: wakes it if it
/// is blocked, and if it is running on another CPU, interrupts that CPU,
/// as Linux's `kick_process` does. Call it after setting the stop or the
/// mark. A CPU that runs one thread alone arms no timer (`Rq::slice_end`),
/// so without the interrupt a thread spinning in user mode there would go
/// on until some unrelated interrupt came to that CPU. Works from
/// interrupt handlers.
pub fn interrupt(thread: &ThreadRef) {
    if !wake(thread) {
        interrupt_running(thread);
    }
}

/// The half of [`interrupt`] that leaves a blocked thread blocked: if
/// `thread` is running on another CPU, interrupts that CPU, so that the
/// thread looks at its flags on its way back to user mode. For a hold
/// (`user::hold`), which a thread in a call meets only once the call is
/// done. Takes no lock, so it may be called with the registry held.
pub fn interrupt_running(thread: &ThreadRef) {
    // The caller set the stop or the mark before this fence, and a CPU
    // switching to the thread stores `current` before the switch's locked
    // compare-and-exchange of the thread's `on_cpu` word, which comes
    // before the thread's last look on its way to user mode, made with
    // interrupts masked (`user::on_return`). So either the thread is seen
    // running here, or that look sees what the caller set. The thread
    // running here is the caller, which looks on its own way back.
    radix_sync::barrier::full();
    let token = thread.token();
    let cpu = thread.cpu.load(Ordering::Relaxed);
    if token != current_token() && CPUS.get(cpu).current.load(Ordering::Relaxed) == token {
        Arch::send_ipi(cpu, Ipi::Reschedule);
    }
}

/// Puts `thread`, ready now, in idle CPU `target`'s inbox and asks that
/// CPU to switch, which queues the thread on its own run queue as it does
/// ([`take_handed`], ADR 0556). Of `target`'s cache lines this writes only
/// its request word's: queuing the thread here would take `target`'s run
/// queue lock and write its queue, moving each of those lines here and
/// then back as `target` picks the thread, one move at a time. With
/// interrupts masked, and the thread's lock let go, so that `target` finds
/// it free. `entry` is the thread's address as an inbox entry
/// ([`entry_of`]), whose reference the inbox takes and `take_handed`
/// takes back.
fn hand_over(thread: &ThreadRef, entry: usize, target: usize) {
    const _: () = assert!(
        align_of::<Thread>() >= radix_sched::resched::ENTRY_ALIGN,
        "a thread's address leaves the request word's flags free"
    );
    let watched = CPUS.get(target).resched.hand_over(entry, |before| {
        thread.handed_next.store(before, Ordering::Relaxed);
    });
    if !watched {
        Arch::send_ipi(target, Ipi::Reschedule);
    }
}

/// The thread at inbox entry `entry` ([`entry_of`]), on the reference the
/// entry holds, which stays held until the handle is taken out of its
/// `ManuallyDrop`.
#[allow(unsafe_code)]
fn handed(entry: usize) -> core::mem::ManuallyDrop<ThreadRef> {
    // SAFETY: `entry` is the address taken from a counted `ThreadRef`
    // whose count the entry holds: in an inbox, until the CPU that takes
    // it gives the reference to its run queue; given to a wake-up
    // ([`wake_given`]), until the wake-up gives it to a queue or an inbox
    // or drops it; in a `ThinRef`, until that is dropped or made back
    // into a `ThreadRef`. The allocator handle frees through the heap, as
    // every `Kmalloc` handle does.
    let thread =
        unsafe { ThreadRef::from_raw_in(entry as *const Thread, HEAP.with(Flags::ATOMIC)) };
    core::mem::ManuallyDrop::new(thread)
}

/// Queues the threads other CPUs handed to this one ([`hand_over`]), in
/// the order they were handed over, and withdraws the request to switch,
/// as a switch begins. Returns whether a switch was asked for. With
/// interrupts masked and no spin lock held: each thread's lock comes
/// before the run queue's.
fn take_handed(cpu: usize, slot: &CpuSched) -> bool {
    // The inbox links each entry to the one handed over before it; turned
    // round, the threads join the queue in the order they were woken,
    // which the real-time FIFO class keeps.
    let Some(mut newest) = slot.resched.take() else { return false };
    let mut oldest = 0;
    while newest != 0 {
        let thread = handed(newest);
        let before = thread.handed_next.load(Ordering::Relaxed);
        thread.handed_next.store(oldest, Ordering::Relaxed);
        oldest = newest;
        newest = before;
    }
    while oldest != 0 {
        // Read first: once queued, the thread may run, block and be handed
        // over again elsewhere.
        let next = handed(oldest).handed_next.load(Ordering::Relaxed);
        queue_handed(cpu, slot, oldest);
        oldest = next;
    }
    true
}

/// Queues the thread at inbox entry `entry` on this CPU, `cpu`, with the
/// class its state says now: a change of policy or affinity while it was
/// in the inbox found it on no queue to move it in.
fn queue_handed(cpu: usize, slot: &CpuSched, entry: usize) {
    // A view to lock and read it by, while the inbox's reference moves to
    // the run queue; never dropped, so it gives back no count.
    let thread = handed(entry);
    // Counted here, where the thread's statistics are written as it runs:
    // the waker writes only the thread's first lines.
    bump(&thread.stats.wakeups, 1);
    let mut state = thread.state.lock();
    if !state.affinity.contains(cpu) {
        enqueue_ready(&thread, &mut state, false);
        drop(state);
        drop(core::mem::ManuallyDrop::into_inner(thread));
        return;
    }
    let class = Class::of(&state, false);
    let mut guard = slot.rq.lock();
    let Some(rq) = guard.as_mut() else {
        unreachable!("an online CPU's run queue is there for good")
    };
    rq.enqueue(core::mem::ManuallyDrop::into_inner(handed(entry)), class);
    slot.publish(rq);
}

/// Like [`wake`], for a waker that is about to block itself, as in IPC: a
/// thread that may run on this CPU is put on it, where it runs once the
/// waker blocks, instead of on another CPU that would have to be
/// interrupted (the IPC fast path, `docs/design/ipc.md`).
pub fn wake_sync(thread: &ThreadRef) -> bool {
    wake_here(thread)
}

/// Wakes `thread` on this CPU if it may run here (and is not real-time),
/// rather than on the CPU that suits it best: for [`wake_sync`], and for
/// the reaper, which frees a thread on the CPU it ended on.
fn wake_here(thread: &ThreadRef) -> bool {
    thread.wake_pending.store(true, Ordering::SeqCst);
    // Masked as in `wake`, for a thread that goes to another CPU.
    masked(|| wake_here_masked(thread))
}

/// [`wake_here`], with interrupts masked. A thread that may not run here
/// goes where [`wake`] would put it, handed over if that CPU is idle.
fn wake_here_masked(thread: &ThreadRef) -> bool {
    let mut state = thread.state.lock();
    if !matches!(state.run, Run::Blocked(_)) {
        return false;
    }
    thread.wake_pending.store(false, Ordering::Relaxed);
    state.run = Run::Ready;
    let here = Arch::current_cpu();
    let target = if state.rt_prio() == 0
        && state.affinity.contains(here)
        && CPUS.get(here).online.load(Ordering::Relaxed)
    {
        here
    } else {
        choose_cpu(thread.cpu.load(Ordering::Relaxed), &state)
    };
    place_woken(thread, state, target, Count::Make);
    true
}

/// Puts a thread that has just become ready on the run queue of the CPU
/// that suits it best, and asks that CPU to switch if the thread should
/// run at once. With the thread's lock held.
fn enqueue_ready(thread: &ThreadRef, state: &mut State, new: bool) {
    let previous = thread.cpu.load(Ordering::Relaxed);
    let target = choose_cpu(previous, state);
    enqueue_on(thread, state, new, target);
}

/// Puts a thread that has just become ready on CPU `target`'s run queue.
/// With the thread's lock held.
fn enqueue_on(thread: &ThreadRef, state: &mut State, new: bool, target: usize) {
    enqueue_counted(thread, thread.clone(), state, new, target);
}

/// [`enqueue_on`], with the counted reference the queue takes, `queued`.
fn enqueue_counted(
    thread: &ThreadRef,
    queued: ThreadRef,
    state: &mut State,
    new: bool,
    target: usize,
) {
    if queue_counted(thread, queued, state, new, target) {
        kick(target);
    }
}

/// Puts a thread that has just become ready on CPU `target`'s run queue,
/// which takes the counted reference `queued`, and returns whether the
/// thread should run there at once. With the thread's lock held.
fn queue_counted(
    thread: &ThreadRef,
    queued: ThreadRef,
    state: &mut State,
    new: bool,
    target: usize,
) -> bool {
    let previous = thread.cpu.load(Ordering::Relaxed);
    let slot = CPUS.get(target);
    let mut guard = slot.rq.lock();
    let Some(rq) = guard.as_mut() else {
        // `choose_cpu` only picks CPUs that run threads.
        panic!("Scheduler: CPU {target} has no run queue");
    };
    if target != previous && !new {
        count_migration(thread);
    }
    thread.cpu.store(target, Ordering::Relaxed);
    rq.enqueue(queued, Class::of(state, new));
    let preempt = rq.wants_preempt();
    slot.publish(rq);
    preempt
}

/// The CPU a ready thread should go to.
fn choose_cpu(previous: usize, state: &State) -> usize {
    // A thread allowed on one CPU can only go there: no loads to weigh,
    // and no need for the online set's lock.
    if state.affinity.len() == 1
        && let Some(only) = state.affinity.lowest()
    {
        return if CPUS.get(only).online.load(Ordering::Acquire) { only } else { previous };
    }
    let allowed = state.affinity.and(&online());
    let Some(first) = allowed.lowest() else { return previous };
    let Some(topology) = TOPOLOGY.get() else { return first };
    // The CPU it ran on last, if idle, is what the topology would choose
    // first anyway, unless a faster one is idle: no need to gather every
    // CPU's load for it.
    let slot = CPUS.get(previous);
    if allowed.contains(previous)
        && slot.online.load(Ordering::Relaxed)
        && slot.running.load(Ordering::Relaxed) == 0
        && (!topology.is_ranked() || slot.rank.load(Ordering::Relaxed) == balance::FASTEST)
    {
        return previous;
    }
    let cpu = match state.rt_prio() {
        0 => topology.select_cpu(previous, &allowed, &LiveLoads),
        prio => topology.select_rt_cpu(previous, prio, &allowed, &LiveLoads),
    };
    if allowed.contains(cpu) { cpu } else { first }
}

/// The CPUs' published loads, each read when it is asked for.
pub(super) struct LiveLoads;

impl Loads for LiveLoads {
    fn load(&self, cpu: usize) -> Option<CpuLoad> {
        if cpu >= Arch::cpu_count() {
            return None;
        }
        let slot = CPUS.get(cpu);
        Some(if slot.online.load(Ordering::Relaxed) {
            CpuLoad {
                running: slot.running.load(Ordering::Relaxed),
                rt_prio: slot.rt_prio.load(Ordering::Relaxed),
                rank: slot.rank.load(Ordering::Relaxed),
            }
        } else {
            // A CPU that runs no threads looks fully busy.
            CpuLoad { running: u32::MAX / 2, rt_prio: u8::MAX, rank: 0 }
        })
    }
}

/// Asks CPU `cpu` to look for a more urgent thread.
fn kick(cpu: usize) {
    let slot = CPUS.get(cpu);
    if cpu == Arch::current_cpu() {
        if slot.lazy.load(Ordering::Relaxed) {
            slot.owed.store(true, Ordering::Relaxed);
            return;
        }
        // The switch happens when this CPU lets go of its last spin lock or
        // leaves the interrupt it is in.
        slot.resched.request();
        return;
    }
    // One write to the word the CPU polls or watches, if it does, which
    // then needs no interrupt (ADR 0555).
    if !slot.resched.request_remote() {
        Arch::send_ipi(cpu, Ipi::Reschedule);
    }
}

/// The real-time priority `thread` runs at now (0 for fair).
pub(super) fn rt_prio_of(thread: &ThreadRef) -> u8 {
    thread.state.lock_irq().rt_prio()
}

/// Sets the priority lent to `thread` (priority inheritance), moving it
/// between classes if that changes where it runs. Returns whether the
/// priority it runs at changed.
pub(super) fn set_boost(thread: &ThreadRef, boost: u8) -> bool {
    let mut state = thread.state.lock_irq();
    let before = state.rt_prio();
    state.boost = boost;
    if state.rt_prio() == before {
        return false;
    }
    requeue(thread, &mut state);
    true
}

/// Puts a queued thread back with the class its state now says, keeping
/// its place in the fair class. With its lock held.
fn requeue(thread: &ThreadRef, state: &mut State) {
    if state.run != Run::Ready {
        return;
    }
    loop {
        let cpu = thread.cpu.load(Ordering::Relaxed);
        let slot = CPUS.get(cpu);
        let mut guard = slot.rq.lock();
        // The balancer moves queued threads without their lock.
        if thread.cpu.load(Ordering::Relaxed) != cpu {
            continue;
        }
        let Some(rq) = guard.as_mut() else { return };
        // A thread on no queue though ready was handed to this CPU and
        // waits in its inbox (`hand_over`): it joins the queue with this
        // weight and the class its state says then.
        thread.weight.store(state.policy.weight(), Ordering::Relaxed);
        let running = ThreadRef::ptr_eq(&rq.current, thread);
        if let Some(lag) = rq.dequeue(thread) {
            state.lag_ns = lag;
            rq.enqueue(thread.clone(), Class::of(state, false));
            if running {
                // Still the one on the CPU: mark it so, and let the CPU
                // choose again.
                rq.mark_current();
                rq.renew_grant(Arch::now_ns());
                slot.publish(rq);
                drop(guard);
                kick(cpu);
            } else {
                let preempt = rq.wants_preempt();
                slot.publish(rq);
                drop(guard);
                if preempt {
                    kick(cpu);
                }
            }
        }
        return;
    }
}

/// Changes how `thread` is scheduled.
pub fn set_policy(thread: &ThreadRef, policy: Policy) -> Result<(), SpawnError> {
    if !policy.is_valid() {
        return Err(SpawnError::InvalidPolicy);
    }
    {
        let mut state = thread.state.lock_irq();
        state.policy = policy;
        if state.run != Run::Ready {
            thread.weight.store(policy.weight(), Ordering::Relaxed);
        }
        requeue(thread, &mut state);
    }
    wait::priority_changed(thread);
    Ok(())
}

/// Has `thread` ask for the CPUs `cpus` (`sched_setaffinity`): it runs
/// on those of them its domain has ([`place`]). Fails with
/// [`SpawnError::NoCpu`] if its domain has none of them online, as Linux
/// fails a mask with no CPU of the task's cpuset.
pub fn set_affinity(thread: &ThreadRef, cpus: CpuSet) -> Result<(), SpawnError> {
    let online = online();
    if cpus.and(&thread.domain().effective_cpus(&online)).is_empty() {
        return Err(SpawnError::NoCpu);
    }
    let mut state = thread.state.lock_irq();
    thread.set_requested(&cpus);
    place(thread, &mut state, &online);
    Ok(())
}

/// Places every thread of `domain` and of the domains below it again,
/// after their CPUs changed (ADR 0942), as [`set_affinity`] places one:
/// a walk of the registry, so a domain gone from the domain table is
/// reached through its threads. A thread made meanwhile places itself
/// once it is in the registry (`make_thread`).
pub fn place_within(domain: &Domain) {
    let online = online();
    let registry = REGISTRY.lock_irq();
    for thread in registry.iter().flatten().filter(|t| t.domain().is_within(domain)) {
        place(thread, &mut thread.state.lock_irq(), &online);
    }
}

/// Has each CPU that runs a thread of `domain`, or of a domain below it,
/// take the thread's grants anew, after the domain's CPU quota changed (ADR
/// 0940): a thread alone on its CPU would run on under the quota before for
/// as long as nothing else runs there.
pub fn renew_grants(domain: &Domain) {
    for cpu in online().iter() {
        let slot = CPUS.get(cpu);
        let mut guard = slot.rq.lock_irq();
        let Some(rq) = guard.as_mut().filter(|rq| rq.current.domain().is_within(domain)) else {
            continue;
        };
        rq.renew_grant(Arch::now_ns());
        drop(guard);
        kick(cpu);
    }
}

/// Works out where `thread` may run, of the CPUs `online`: those it asked
/// for that its domain has, or all its domain's if it asked for none of
/// them ([`CpuSet::narrow`], ADR 0942). If it is queued on a CPU it may no
/// longer use, it moves; if it runs there, it moves at its next switch.
/// With its lock held (`state`).
fn place(thread: &ThreadRef, state: &mut State, online: &CpuSet) {
    let allowed = thread.requested_cpus().narrow(&thread.domain().effective_cpus(online));
    if allowed.is_empty() {
        // No CPU is online yet: it keeps what it has.
        return;
    }
    state.affinity = allowed;
    thread.set_allowed(&allowed);
    if state.run != Run::Ready {
        return;
    }
    loop {
        let cpu = thread.cpu.load(Ordering::Relaxed);
        if allowed.contains(cpu) {
            return;
        }
        let slot = CPUS.get(cpu);
        let mut guard = slot.rq.lock();
        if thread.cpu.load(Ordering::Relaxed) != cpu {
            continue;
        }
        let Some(rq) = guard.as_mut() else { return };
        if ThreadRef::ptr_eq(&rq.current, thread) {
            drop(guard);
            kick(cpu);
            return;
        }
        if let Some(lag) = rq.dequeue(thread) {
            state.lag_ns = lag;
            slot.publish(rq);
            drop(guard);
            enqueue_ready(thread, state, false);
        }
        return;
    }
}

/// Stops counting `thread`, which is ending, among its domain's threads,
/// if it is still counted; [`exit`] does it otherwise.
pub fn leave_domain(thread: &ThreadRef) {
    thread.leave_domain();
}

/// Ends the running thread. Its stack is freed by the reaper once the CPU
/// has switched away from it.
pub fn exit() -> ! {
    let Some(me) = current() else {
        panic!("sched::exit called before the scheduler runs");
    };
    // With interrupts off: a tick that preempted us while we held the lock
    // would switch us out, and switching out takes the same lock.
    let were = Arch::disable_interrupts();
    let holds_mutexes = !me.lockdep.lock().is_empty();
    Arch::restore_interrupts(were);
    if holds_mutexes {
        error!("Threads: `{}` exits holding mutexes", me.name());
    }
    me.leave_domain();
    {
        let mut zombies = ZOMBIES.lock_irq();
        if let Some(zombies) = zombies.as_mut() {
            let _ = zombies.push_within_capacity(me.clone());
        }
    }
    drop(me);
    // The thread the switch goes to tells the reaper, once this one's
    // context is saved.
    reschedule(Switch::Exit);
    unreachable!("a thread ran after it exited");
}

/// Waits until `thread` has exited and been reaped.
pub fn join(thread: &ThreadRef) {
    let key = thread.token();
    wait::wait_until(key, "join", || thread.is_reaped());
}

/// Sleeps until the kernel's clock reaches `deadline_ns`, or until the
/// thread is asked to stop ([`Thread::request_stop`]).
pub fn sleep_until(deadline_ns: u64) {
    let Some(me) = current() else {
        while Arch::now_ns() < deadline_ns {
            Arch::delay_us(10);
        }
        return;
    };
    while Arch::now_ns() < deadline_ns && !me.should_stop() {
        sleep_until_inner(&me, deadline_ns, "sleep");
    }
}

/// Sleeps until [`wake`] is called for the running thread or the kernel's
/// clock reaches `deadline_ns`, whichever is first; like [`block`], it may
/// also return without cause. Before the scheduler runs, waits briefly
/// instead.
pub fn block_until(deadline_ns: u64, reason: &'static str) {
    match current() {
        Some(me) => sleep_until_inner(&me, deadline_ns, reason),
        None => Arch::delay_us(10),
    }
}

/// Sleeps for `ns` nanoseconds.
pub fn sleep_ns(ns: u64) {
    sleep_until(Arch::now_ns().saturating_add(ns));
}

/// Blocks `me`, the running thread, until it is woken or the clock
/// reaches `deadline_ns`, whichever is first.
fn sleep_until_inner(me: &ThreadRef, deadline_ns: u64, reason: &'static str) {
    let were = Arch::disable_interrupts();
    let cpu = Arch::current_cpu();
    let slot = CPUS.get(cpu);
    {
        let mut timers = slot.timers.lock();
        if let Some(timers) = timers.as_mut() {
            if timers.push_within_capacity((deadline_ns, me.clone())).is_err() {
                panic!("Scheduler: a timer list had no room");
            }
            let next = slot.timer_next.load(Ordering::Relaxed).min(deadline_ns);
            slot.timer_next.store(next, Ordering::Relaxed);
        }
    }
    arm(cpu);
    Arch::restore_interrupts(were);
    block(reason);
    // Woken early, or by the timer: either way the entry goes.
    let slot = CPUS.get(cpu);
    let mut timers = slot.timers.lock_irq();
    if let Some(timers) = timers.as_mut()
        && let Some(index) =
            timers.iter().position(|(at, t)| *at == deadline_ns && ThreadRef::ptr_eq(t, me))
    {
        timers.swap_remove(index);
    }
}

/// Wakes this CPU's sleepers whose time has come.
fn expire_timers(cpu: usize, now: u64) {
    let slot = CPUS.get(cpu);
    let mut timers = slot.timers.lock();
    let Some(list) = timers.as_mut() else { return };
    let mut next = u64::MAX;
    let mut index = 0;
    while index < list.len() {
        let (at, _) = list[index];
        if at <= now {
            let (_, thread) = list.swap_remove(index);
            wake(&thread);
        } else {
            next = next.min(at);
            index += 1;
        }
    }
    slot.timer_next.store(next, Ordering::Relaxed);
}

/// Programs this CPU's timer for its next sleeper, slice end or end of
/// a kept thread's grace. With interrupts off, on CPU `cpu`.
fn arm(cpu: usize) {
    Arch::set_deadline(next_deadline(CPUS.get(cpu)));
}

/// When the CPU of `slot` next needs its timer, apart from its tick.
fn next_deadline(slot: &CpuSched) -> u64 {
    slot.timer_next
        .load(Ordering::Relaxed)
        .min(slot.slice_end.load(Ordering::Relaxed))
        .min(slot.kept_until.load(Ordering::Relaxed))
}

// ---- Switching ----

#[derive(Clone, Copy, PartialEq, Eq)]
enum Switch {
    /// Something more urgent may be waiting.
    Preempt,
    /// The thread gives way to others of its class.
    Yield,
    /// The thread sleeps.
    Block(&'static str),
    /// The thread ends.
    Exit,
}

/// A thread that slept with less than [`STACK_MARGIN`] of its kernel
/// stack left, as [`check_stack`] found it.
struct NearStackEnd {
    thread: Name,
    left: usize,
    size: usize,
    backtrace: crate::symbols::Backtrace,
}

/// The first thread found near the end of its stack. Printing the warning
/// takes more stack than such a thread has left (the log, the serial port
/// and the lock checker's own frames), so the next sleep with room for it
/// prints it.
static NEAR_STACK_END: Once<NearStackEnd> = Once::new();

/// Whether [`NEAR_STACK_END`] has been printed.
static NEAR_STACK_END_TOLD: AtomicBool = AtomicBool::new(false);

/// With the lock checker on, warns once, with a backtrace, when a thread
/// sleeps with less than [`STACK_MARGIN`] of its kernel stack left, so
/// that the tests that run with it find a call that comes near its
/// stack's guard page before one goes past it. `me` sleeps at `here`.
#[inline(never)]
fn check_stack(me: &Thread, here: usize) {
    let stack = Arch::stack(&me.context);
    if !stack.contains(&here) {
        return;
    }
    let left = here - stack.start;
    if left < STACK_MARGIN {
        // Only the first is told, so a later one's backtrace is not taken.
        if NEAR_STACK_END.get().is_none() {
            let _ = NEAR_STACK_END.set(NearStackEnd {
                thread: me.name(),
                left,
                size: stack.len(),
                backtrace: crate::symbols::Backtrace::here(),
            });
        }
    } else if let Some(found) = NEAR_STACK_END.get()
        && !NEAR_STACK_END_TOLD.swap(true, Ordering::Relaxed)
    {
        tell_near_stack_end(found);
    }
}

/// Prints what [`check_stack`] found, from a thread with room to.
#[inline(never)]
fn tell_near_stack_end(found: &NearStackEnd) {
    warn!(
        "Threads: `{}` slept with {} bytes of its {} KiB kernel stack left, at:",
        found.thread,
        found.left,
        found.size / 1024
    );
    found.backtrace.write(&mut |line| warn!("{line}"));
}

/// Lets this CPU run whatever should run now. See the module comment.
fn reschedule(mut why: Switch) {
    let were = Arch::disable_interrupts();
    let count = Arch::preempt_count();
    // Holding preemption off keeps the locks' preemption hook from
    // switching inside the switch.
    Arch::set_preempt_count(count + 1);
    let cpu = Arch::current_cpu();
    let slot = CPUS.get(cpu);
    // Once the CPU is online its run queue is there for good, and `current`
    // names the thread it runs: this one, borrowed, which saves a lock and
    // two atomic counts on every switch.
    let ready = slot.online.load(Ordering::Acquire) || slot.rq.lock().is_some();
    let Some(me) = ready.then(|| borrow(slot.current.load(Ordering::Relaxed))).flatten() else {
        Arch::set_preempt_count(count);
        Arch::restore_interrupts(were);
        return;
    };
    // Threads other CPUs woke for this one join its queue before it picks
    // (ADR 0556). Never under a spin lock: theirs come first.
    let asked = count == 0 && take_handed(cpu, slot);
    if count != 0 && why != Switch::Preempt {
        error!(
            "Threads: `{}` would sleep or yield with preemption held off ({count}); a spin lock or \
             an RCU read section is held",
            me.name()
        );
    }
    if matches!(why, Switch::Block(_)) && hooks::lockdep_enabled() {
        // The address of a local: where the sleeping call's frame is.
        check_stack(&me, (&raw const why).addr());
    }
    let mut state = matches!(why, Switch::Block(_) | Switch::Exit).then(|| me.state.lock());
    if matches!(why, Switch::Block(_)) && me.wake_pending.swap(false, Ordering::AcqRel) {
        // Woken since it decided to sleep: carry on.
        state = None;
        if !asked {
            Arch::set_preempt_count(count);
            Arch::restore_interrupts(were);
            return;
        }
        // A switch was asked for, which taking the inbox withdrew, maybe
        // for a thread just queued from it: choose as if preempted.
        why = Switch::Preempt;
    }
    let mut guard = slot.rq.lock();
    let Some(rq) = guard.as_mut() else { unreachable!("the run queue was there a moment ago") };
    let now = Arch::now_ns();
    rq.charge(now);
    slot.owed.store(false, Ordering::Relaxed);
    let mut moving = None;
    // Asked for at a tick; only a preemption carries it out, and only
    // while the move still makes sense.
    let move_to = match slot.move_to.load(Ordering::Relaxed) {
        0 => None,
        _ => slot.move_to.swap(0, Ordering::Relaxed).checked_sub(1),
    };
    let mut moving_to = None;
    match (why, state.as_mut()) {
        (Switch::Block(reason), Some(state)) => {
            state.run = Run::Blocked(reason);
            if let Some(lag) = rq.dequeue(&me) {
                state.lag_ns = lag;
            }
        }
        (Switch::Exit, Some(state)) => {
            state.run = Run::Dead;
            rq.dequeue(&me);
            slot.left_dead.store(true, Ordering::Relaxed);
        }
        (Switch::Yield, _) => rq.yield_current(),
        _ => {
            // A ready thread on a CPU it may no longer use moves on.
            if !rq.idling() && !me.allowed().contains(cpu) {
                moving = rq.dequeue(&me);
            } else if let Some(to) = move_to
                && !rq.idling()
                && rq.len() == 1
                && balance::may_move_up(&me, to)
            {
                moving = rq.dequeue(&me);
                moving_to = moving.is_some().then_some(to);
            }
        }
    }
    let idled = rq.idling();
    let next = rq.pick();
    let switching = !ThreadRef::ptr_eq(&next, &me);
    let mut grace_ended = false;
    if switching {
        let waits = matches!(why, Switch::Block(_));
        grace_ended = hand_on_ends(slot, ThreadRef::as_ptr(&me).addr(), now, waits);
        rq.switch_grant(&next, now);
        if why == Switch::Preempt && !idled {
            bump(&slot.preemptions, 1);
        }
        match why {
            Switch::Block(_) => bump(&me.stats.voluntary, 1),
            Switch::Preempt | Switch::Yield => bump(&me.stats.involuntary, 1),
            Switch::Exit => {}
        }
        rq.switches += 1;
        bump(&next.stats.switches, 1);
        next.stats.last_ran_ns.store(now, Ordering::Relaxed);
        me.stats.last_ran_ns.store(now, Ordering::Relaxed);
    }
    let prev_ptr = ThreadRef::as_ptr(&me);
    let next_ptr = ThreadRef::as_ptr(&next);
    rq.current = next;
    slot.current.store(next_ptr as usize, Ordering::Relaxed);
    Arch::set_running_word(next_ptr as usize);
    slot.slice_end.store(rq.slice_end(now), Ordering::Relaxed);
    slot.publish(rq);
    drop(guard);
    drop(state);
    if grace_ended {
        // Armed for the grace, maybe, and nothing is due then now: left
        // so, the timer would interrupt the thread that was kept, or
        // bring the CPU out of the halt that follows it.
        Arch::put_off_deadline(next_deadline(slot));
    } else {
        arm(cpu);
    }
    if count == 0 || switching {
        // A file the thread's call borrowed without counting a reference
        // is counted before the CPU passes a quiescent state or leaves the
        // thread (ADR 0414).
        crate::user::objects::count_borrowed(cpu);
    }
    if count == 0 {
        // Outside any RCU read section, switching or not.
        rcu::quiescent(cpu);
    }
    if let Some(lag) = moving {
        let mut state = me.state.lock();
        state.lag_ns = lag;
        match moving_to {
            Some(to) => {
                slot.moves_up.fetch_add(1, Ordering::Relaxed);
                enqueue_on(&me, &mut state, false, to);
            }
            None => enqueue_ready(&me, &mut state, false),
        }
    }
    if !switching {
        Arch::set_preempt_count(count);
        Arch::restore_interrupts(were);
        return;
    }
    hooks::switch_out(cpu, &me);
    switch(prev_ptr, next_ptr);
    // Back on this thread, maybe on another CPU.
    after_switch();
    Arch::set_preempt_count(count);
    Arch::restore_interrupts(were);
}

/// The switch itself.
#[allow(unsafe_code)]
fn switch(prev: *const Thread, next: *const Thread) {
    // SAFETY: both pointers come from `ThreadRef`s that outlive the switch,
    // although this frame no longer holds them. `prev` runs here, and the
    // registry (or, once it has exited, the zombie list) keeps it until
    // the reaper frees it, which waits until its context is off every CPU:
    // after the switch below has saved it. `next` is this CPU's
    // `rq.current`, which only this CPU changes, in `reschedule`, so not
    // before the switch has gone over to it; it may exit and be freed while
    // `prev` is switched out, but the switch does not touch `next` again
    // once it runs it.
    unsafe { Arch::switch(&(*prev).context, &(*next).context) }
}

/// What a thread does when a switch brings it back, or first starts it.
fn after_switch() {
    let slot = CPUS.this();
    if slot.left_dead.load(Ordering::Relaxed) {
        slot.left_dead.store(false, Ordering::Relaxed);
        // The thread this CPU switched away from has exited, and the switch
        // has saved its context: the reaper may free it now, rather than
        // look again later. It does so on this CPU, as Linux frees a task
        // on the CPU it ended on: waking it on another, idle, CPU would
        // interrupt that CPU for every thread that ends, an exit to the
        // host each way in a virtual machine.
        REAPER.fetch_add(1, Ordering::Release);
        match REAPER_THREAD.get() {
            // A reaper that is still queued (`wait_until`) takes itself out.
            Some(reaper) => {
                wake_here(reaper);
            }
            None => wait::wake_all(reaper_key()),
        }
    }
    if !hooks::lockdep_enabled() {
        return;
    }
    let cpu = Arch::current_cpu();
    if let Some(me) = CPUS.get(cpu).rq.lock().as_ref().map(|rq| rq.current.clone()) {
        hooks::switch_in(cpu, &me);
    }
}

/// Where every new thread starts, from its first switch.
fn thread_start(_: usize) -> ! {
    after_switch();
    let me = current().expect("a new thread runs on a scheduler CPU");
    let (entry, arg) = (me.entry, me.arg);
    drop(me);
    Arch::set_preempt_count(0);
    Arch::enable_interrupts();
    entry(arg);
    exit()
}

/// The locks' preemption hook: preemption was just allowed again.
#[inline]
pub(crate) fn preempt_enable() {
    if Arch::preempt_enable() == 0
        && CPUS.this().resched.pending()
        && Arch::interrupts_enabled()
        && started()
    {
        reschedule(Switch::Preempt);
    }
}

/// Runs `wake`, whose wake-ups do not take this CPU from the running
/// thread at once: one that should is owed it until [`pay_owed`], or the
/// thread's next switch. For a waker that holds a sleeping lock its wakee
/// will want, as a network stack's (ADR 0550): given the CPU at once, the
/// wakee would find the lock taken and sleep again, two switches for
/// nothing. A wake-up for another CPU goes there at once all the same.
pub fn lazily(wake: impl FnOnce()) {
    let were = Arch::disable_interrupts();
    let slot = CPUS.this();
    slot.lazy.store(true, Ordering::Relaxed);
    wake();
    slot.lazy.store(false, Ordering::Relaxed);
    Arch::restore_interrupts(were);
}

/// As [`lazily`], for a thread that waits for its next event once it
/// has handed this one on, as a driver's thread does with what an
/// interrupt brought. A thread it wakes that would go to another CPU,
/// idle, stays on this one if the waker is all this one runs, and runs
/// as soon as the waker waits. The idle CPU would have to be interrupted
/// and brought out of its sleep first: under a hypervisor an exit to the
/// host, which wakes a virtual CPU, and on a machine of its own the way
/// out of an idle state, each many times a switch here.
///
/// Not for an interrupt handler: the thread it interrupted goes on.
pub fn lazily_handing_on(wake: impl FnOnce()) {
    let were = Arch::disable_interrupts();
    let slot = CPUS.this();
    slot.handing_on.store(HANDING_ON, Ordering::Relaxed);
    lazily(wake);
    slot.handing_on.store(NOT_HANDING_ON, Ordering::Relaxed);
    Arch::restore_interrupts(were);
}

/// Runs `wake` for a thread that hands on what it has made and often,
/// but not always, waits for the answer: a socket's writer, or a program
/// that asks a driver's thread for something. Nothing says which it does
/// this time, so the CPU guesses from what the thread did the last times
/// (`radix_sched::HandOn`, ADR 0831). A thread it wakes that would go to
/// another CPU, idle, stays on this one if the waker has mostly waited
/// within the grace (`handon::GRACE_NS`) and is all this CPU runs, and
/// runs as soon as the waker waits, as with [`lazily_handing_on`]. If
/// the waker goes on instead, the kept thread goes to the idle CPU when
/// the grace is over, and the guess learns from it: a thread that goes on
/// keeps nothing from its third such wake-up, and its wake-ups are then
/// placed as any other.
///
/// Not for an interrupt handler: the thread it interrupted goes on.
pub fn maybe_handing_on(wake: impl FnOnce()) {
    let were = Arch::disable_interrupts();
    let slot = CPUS.this();
    // Within another's wake-ups, theirs holds again afterwards.
    let before = slot.handing_on.load(Ordering::Relaxed);
    slot.handing_on.store(MAYBE_HANDING_ON, Ordering::Relaxed);
    wake();
    slot.handing_on.store(before, Ordering::Relaxed);
    Arch::restore_interrupts(were);
}

/// Gives the CPU to a thread [`lazily`] woke here, if one is owed it:
/// for the waker, once it lets go of the lock. A thread that moved to
/// another CPU since only gives way there, if one is owed it too; the
/// CPU it left switched threads when it left.
pub fn pay_owed() {
    let slot = CPUS.this();
    if !slot.owed.load(Ordering::Relaxed) {
        return;
    }
    slot.owed.store(false, Ordering::Relaxed);
    slot.resched.request();
    if Arch::preempt_count() == 0 && Arch::interrupts_enabled() && started() {
        reschedule(Switch::Preempt);
    }
}

/// Called on the way out of an interrupt that came in with preemption
/// allowed.
fn on_preempt() {
    if CPUS.this().resched.pending() {
        reschedule(Switch::Preempt);
    }
}

/// The timer interrupt: sleepers, slices and quanta, RCU and balancing.
fn on_timer(tick: bool) {
    let cpu = Arch::current_cpu();
    let slot = CPUS.get(cpu);
    if !slot.online.load(Ordering::Acquire) {
        return;
    }
    let now = Arch::now_ns();
    expire_timers(cpu, now);
    if now >= slot.kept_until.load(Ordering::Relaxed) {
        grace_over(cpu, slot, now);
    }
    let mut idling = true;
    {
        let mut guard = slot.rq.lock();
        if let Some(rq) = guard.as_mut() {
            if rq.charge(now) {
                slot.resched.request();
            }
            slot.slice_end.store(rq.slice_end(now), Ordering::Relaxed);
            idling = rq.idling();
        }
    }
    if tick {
        slot.ticks.fetch_add(1, Ordering::Relaxed);
        if !idling {
            sample(slot);
        }
        // The interrupted code could have been preempted, so it was not in
        // an RCU read section; what its call borrowed is counted first
        // (ADR 0414).
        if Arch::preempt_count() == 0 && Arch::interrupt_depth() <= 1 {
            crate::user::objects::count_borrowed(cpu);
            rcu::quiescent(cpu);
        }
        balance::tick(cpu, now);
        if !idling {
            balance::move_up(cpu, now);
            balance::offer(cpu);
        }
        // Where the kernel picks the CPU's speed, from its load (ADR 0796).
        crate::pstate::tick(cpu, now, idle_time_here(slot, now));
        // The kernel log's readers hear of what was logged since the
        // last tick (ADR 0811).
        crate::fs::kmsg::look();
        if cpu == 0 && now >= NEXT_LOAD_NS.load(Ordering::Relaxed) {
            sample_load(now);
        }
    }
    arm(cpu);
}

/// Counts the tick for the running thread, which is not the idle one, and
/// its CPU: in user mode or in the kernel.
fn sample(slot: &CpuSched) {
    let Some(running) = borrow(slot.current.load(Ordering::Relaxed)) else { return };
    let (thread, cpu) = if Arch::interrupted_user() {
        (&running.stats.user_ticks, &slot.user_ticks)
    } else {
        (&running.stats.system_ticks, &slot.system_ticks)
    };
    thread.fetch_add(1, Ordering::Relaxed);
    cpu.fetch_add(1, Ordering::Relaxed);
}

/// Folds the threads ready or running on every CPU, and those waiting for
/// a disk, into the load averages. On the boot CPU's tick, every
/// LOAD_INTERVAL_NS.
fn sample_load(now: u64) {
    let mut active = DISK_WAITERS.load(Ordering::Relaxed);
    for cpu in 0..MAX_CPUS {
        let slot = CPUS.get(cpu);
        if slot.online.load(Ordering::Acquire) {
            active += u64::from(slot.running.load(Ordering::Relaxed));
        }
    }
    NEXT_LOAD_NS.store(now.saturating_add(LOAD_INTERVAL_NS), Ordering::Relaxed);
    LOAD.lock().sample(active);
}

/// The 1, 5 and 15 minute load averages.
pub fn load_average() -> LoadAverage {
    *LOAD.lock_irq()
}

/// What CPU `cpu` has done since it came online, for `/processes/stat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    /// Nanoseconds running threads in user mode, and in the kernel.
    pub user_ns: u64,
    pub system_ns: u64,
    /// Nanoseconds idle.
    pub idle_ns: u64,
    /// Threads ready to run there, or running.
    pub running: u32,
    /// Context switches.
    pub switches: u64,
}

/// What CPU `cpu` has done, if it is online.
pub fn cpu_times(cpu: usize) -> Option<CpuTimes> {
    if cpu >= MAX_CPUS {
        return None;
    }
    let slot = CPUS.get(cpu);
    if !slot.online.load(Ordering::Acquire) {
        return None;
    }
    let (now, idle_ns) = idle_time(slot);
    let ((user_ns, system_ns), idle_ns) = {
        let mut given = slot.given.lock();
        // A reader can count a few nanoseconds of an idle period the CPU
        // has just ended past its end: what it gave stands.
        let idle_ns = idle_ns.max(given.1);
        given.1 = idle_ns;
        let busy = now.saturating_sub(idle_ns);
        let split = given.0.update(
            busy,
            slot.user_ticks.load(Ordering::Relaxed),
            slot.system_ticks.load(Ordering::Relaxed),
        );
        (split, idle_ns)
    };
    let switches = slot.rq.lock_irq().as_ref().map_or(0, |rq| rq.switches);
    Some(CpuTimes {
        user_ns,
        system_ns,
        idle_ns,
        running: slot.running.load(Ordering::Relaxed),
        switches,
    })
}

/// Nanoseconds the online CPUs have not been idle, added up.
pub fn busy_ns() -> u64 {
    let busy = |cpu| {
        let (now, idle_ns) = idle_time(CPUS.get(cpu));
        now.saturating_sub(idle_ns)
    };
    online().iter().map(busy).sum()
}

/// A CPU that leaves a thread it was given alone, if there is one: asked to
/// switch, and still not come to it 10 ms later, as a virtual CPU that its
/// host does not run. Sleeps for those if any CPU is asked to switch now.
pub fn deaf_cpu() -> Option<usize> {
    const PROMPT_NS: u64 = 10_000_000;
    let asked = |cpu: &usize| CPUS.get(*cpu).resched.pending();
    let mut cpus = CpuSet::EMPTY;
    online().iter().filter(asked).for_each(|cpu| cpus.insert(cpu));
    if cpus.is_empty() {
        return None;
    }
    sleep_ns(PROMPT_NS);
    cpus.iter().find(asked)
}

/// The time now, and how long `slot`'s CPU has been idle by then: the
/// period under way counts as it goes, so the busy time never falls.
fn idle_time(slot: &CpuSched) -> (u64, u64) {
    loop {
        let seq = slot.idle_seq.load(Ordering::Acquire);
        let ended = slot.idle_ns.load(Ordering::Relaxed);
        let since = slot.idle_since.load(Ordering::Relaxed);
        let now = now_ns();
        // Pairs with the CPU's release as it moved a period into
        // `idle_ns`: an unchanged, even count means these were read whole.
        atomic::fence(Ordering::Acquire);
        if seq.is_multiple_of(2) && slot.idle_seq.load(Ordering::Relaxed) == seq {
            let current = if since == 0 { 0 } else { now.saturating_sub(since) };
            return (now, ended + current);
        }
        core::hint::spin_loop();
    }
}

/// This CPU's idle time at `now`, from an interrupt on it: the idle loop
/// moves a period into `idle_ns` with interrupts masked, so the two are
/// never caught halfway, as `idle_time` must allow for on other CPUs.
fn idle_time_here(slot: &CpuSched, now: u64) -> u64 {
    let since = slot.idle_since.load(Ordering::Relaxed);
    let current = if since == 0 { 0 } else { now.saturating_sub(since) };
    slot.idle_ns.load(Ordering::Relaxed) + current
}

/// Each CPU's idle thread, as a new thread (the boot CPU's).
fn idle_main(cpu: usize) {
    idle_loop(cpu)
}

/// What a CPU does when nothing else is ready: pulls work from busier
/// CPUs, else waits for an interrupt or a waker's write.
fn idle_loop(cpu: usize) -> ! {
    let slot = CPUS.get(cpu);
    let (mwait, _) = Arch::idle_mode();
    // Every idle CPU polls a while first, as long as its recent idle
    // periods say a wake-up from another CPU comes that soon: a virtual
    // CPU that halts for up to 200 µs, one that waits in hardware for a
    // few (ADR 0037, ADR 0551).
    let bounds = if Arch::virtualized() && !mwait { haltpoll::VIRTUAL } else { haltpoll::HARDWARE };
    let mut haltpoll = HaltPoll::within(bounds);
    let mut governor = idle::Governor::new();
    let mut tick_pause = TickPause::new();
    loop {
        Arch::disable_interrupts();
        rcu::quiescent(cpu);
        // What the tick does for a CPU that has one: this CPU's may be
        // paused when it next halts. The kernel log's readers hear of
        // what was logged (ADR 0811).
        crate::fs::kmsg::look();
        // Pulling work from other CPUs is for when none is on its way: a
        // thread handed over is not on the run queue yet.
        if !slot.resched.pending() && slot.running.load(Ordering::Relaxed) == 0 {
            balance::idle(cpu, Arch::now_ns());
        }
        // In the same step as the check: a wake-up from another CPU after
        // it is noted.
        if slot.resched.go_idle() || slot.running.load(Ordering::Relaxed) > 0 {
            leave_idle(cpu, slot);
            reschedule(Switch::Preempt);
            continue;
        }
        slot.idling.store(true, Ordering::Relaxed);
        let started = Arch::now_ns();
        slot.idle_since.store(started, Ordering::Relaxed);
        let limit_ns = haltpoll.limit_ns();
        // When the poll ended, if a wake-up did not end it.
        let mut polled_until = None;
        if poll(cpu, slot, started.saturating_add(limit_ns)) {
            bump(&slot.polls, 1);
        } else {
            // The tick does nothing for a CPU that runs nothing, and wakes
            // it: it pauses, at once where the CPU's recent halts say this
            // one is long, else when it has come once more (ADR 0812).
            // The boot CPU's comes back to sample the load.
            // While the machine goes to sleep, the CPU that leads the round
            // keeps its tick, to see when its time to gather is up.
            let gathers = Arch::standstill_gathers();
            if TICKS_PAUSE.load(Ordering::Relaxed) && !(gathers && Arch::leads_standstill()) {
                let until = if cpu == 0 { NEXT_LOAD_NS.load(Ordering::Relaxed) } else { u64::MAX };
                Arch::tick_pause(until, tick_pause.at_once());
            }
            // The deepest state that pays before the timer, unless recent
            // periods say something else ends it sooner (ADR 0795).
            let hal_states = Arch::idle_states(cpu);
            let (states, count) = governed(hal_states);
            let states = &states[..count];
            let halted = Arch::now_ns();
            polled_until = Some(halted);
            let sleep_ns = Arch::next_interrupt_ns().saturating_sub(halted);
            // A CPU of a machine that sleeps rests as deeply as it can,
            // however short its idle periods were: the clock is about to
            // stop, and stands when the rest ends (`crate::sleep`).
            let state = if gathers {
                states.len() - 1
            } else {
                governor.choose(states, |_| true, u64::MAX, sleep_ns)
            };
            // Only a state that watches the word (MWAIT's) ends on the
            // write alone; HLT and an I/O port's need the interrupt, so a
            // waker must send one.
            let watches = hal_states.get(state).is_some_and(|state| state.watches);
            let pending = if watches { slot.resched.watch() } else { slot.resched.pending() };
            if !pending {
                bump(&slot.halts, 1);
                // Preemption off, as in `poll`: the interrupt that ends the
                // halt leaves the switch to this loop, which ends the idle
                // period first. A switch on the interrupt's way out would
                // leave the period open while other threads ran, counting
                // their time as idle until this CPU next went idle.
                Arch::preempt_disable();
                // It rests until an interrupt comes or the halt ends, in
                // no read section: grace periods that start meanwhile do
                // not wait for it, and one under way hears from it now
                // (`rcu`). If that completes it, the CPU rests only once
                // it has woken who waited, which reads what grace periods
                // guard; the halt then ends at once if one of them is to
                // run here.
                Arch::rest(true);
                while rcu::pass(cpu) {
                    Arch::rest(false);
                    rcu::wake_waiters();
                    Arch::rest(true);
                }
                let joined = gathers && crate::sleep::join();
                // A round given up just now needs its sleeper woken, below.
                if joined || gathers == Arch::standstill_gathers() {
                    Arch::idle_until(slot.resched.word(), state);
                }
                Arch::rest(false);
                Arch::preempt_enable();
                let stayed = Arch::now_ns().saturating_sub(halted);
                bump(&slot.state_entries[state], 1);
                bump(&slot.state_ns[state], stayed);
                if gathers {
                    crate::sleep::look();
                } else {
                    governor.record(states, stayed, sleep_ns);
                    let tick_ns = TICK_NS.load(Ordering::Relaxed);
                    tick_pause.record(TickPause::is_long(stayed, tick_ns));
                }
            }
            if watches {
                slot.resched.unwatch();
            }
        }
        // Before the switch withdraws the request that ended the period:
        // another CPU's poll then sees the request, or this, at every
        // moment until the thread asked for is counted (`has_work`).
        slot.idling.store(false, Ordering::Relaxed);
        let idle = Arch::now_ns().saturating_sub(started);
        if limit_ns > 0 {
            let polled = polled_until.map_or(idle, |until| until.saturating_sub(started));
            bump(&slot.poll_ns, polled);
        }
        // A reader on another CPU sees the period under way, or ended,
        // never both or neither (`idle_time`).
        // Only this CPU writes them.
        let seq = slot.idle_seq.load(Ordering::Relaxed);
        slot.idle_seq.store(seq + 1, Ordering::Relaxed);
        atomic::fence(Ordering::Release);
        bump(&slot.idle_ns, idle);
        slot.idle_since.store(0, Ordering::Relaxed);
        slot.idle_seq.store(seq + 2, Ordering::Release);
        haltpoll.record(idle, slot.resched.remote());
        // A wake-up ended the period: straight to the switch it asks for,
        // where the loop's top would go, through checks it would pass and
        // a locked write to the word that the switch's own makes moot.
        if slot.resched.pending() {
            leave_idle(cpu, slot);
            reschedule(Switch::Preempt);
        }
    }
}

/// CPU `cpu`, whose state is `slot`, leaves its idle loop for a switch,
/// with interrupts masked: a tick it paused comes again. If the tick had
/// stopped, the CPU's speed is worked out from how busy it is from now
/// on, not since its last tick.
fn leave_idle(cpu: usize, slot: &CpuSched) {
    if Arch::tick_resume() {
        let now = Arch::now_ns();
        crate::pstate::restart(cpu, now, idle_time_here(slot, now));
    }
}

/// What the idle governor needs of `states`: the first
/// [`idle::MAX_STATES`] of them, and how many that is.
fn governed(states: &[radix_hal::IdleState]) -> ([idle::State; idle::MAX_STATES], usize) {
    let mut out = [idle::State { exit_ns: 0, residency_ns: 0 }; idle::MAX_STATES];
    let count = states.len().min(idle::MAX_STATES);
    for (out, state) in out.iter_mut().zip(&states[..count]) {
        *out = idle::State { exit_ns: state.exit_ns, residency_ns: state.residency_ns };
    }
    (out, count)
}

/// Whether the running thread has its CPU to itself: no other thread is
/// ready there and no switch is pending. A thread about to wait a moment
/// may then poll for what it waits for, taking time from no one (the
/// disks' queue does, in a virtual machine).
pub fn cpu_to_itself() -> bool {
    let slot = CPUS.this();
    slot.running.load(Ordering::Relaxed) <= 1 && !slot.resched.pending()
}

/// Whether CPU `cpu` has work: a thread to run, or one on its way to it.
/// Its threads are what wakes a thread of another CPU's.
///
/// A thread handed to an idle CPU is in its request word, then in
/// neither the word nor the count while the CPU queues it, then in the
/// count. A poll on another CPU looks many times in that gap, and one
/// look that found no work would end it: two threads that wake each other
/// across CPUs would halt at every turn. So a CPU has work from when its
/// idle period ends until the next begins, whatever it has counted. The
/// idle thread ends the period before it withdraws the request, and the
/// request is read here before the period, so no look falls between the
/// two.
fn has_work(cpu: usize) -> bool {
    let slot = CPUS.get(cpu);
    slot.online.load(Ordering::Relaxed)
        && (slot.resched.pending()
            || !slot.idling.load(Ordering::Relaxed)
            || slot.running.load(Ordering::Relaxed) > 0)
}

/// Polls on CPU `cpu`, whose state is `slot`, for a switch to be asked
/// for, until `until` or until no other CPU has work to wake it from
/// (ADR 0813), and returns whether one was. Wakers see the word watched
/// and skip the interrupt. Interrupts are on while it polls, so timers and
/// devices are served, but preemption is off: the idle loop switches, not
/// the interrupt's way out.
fn poll(cpu: usize, slot: &CpuSched, until: u64) -> bool {
    if until <= Arch::now_ns() {
        return false;
    }
    slot.resched.watch();
    Arch::preempt_disable();
    Arch::enable_interrupts();
    let mut others = haltpoll::Others::of(cpu, Arch::cpu_count().min(MAX_CPUS));
    while !slot.resched.pending() && others.may_wake(has_work) && Arch::now_ns() < until {
        core::hint::spin_loop();
    }
    Arch::disable_interrupts();
    Arch::preempt_enable();
    // Either a waker's request came before this, which sees it, or after,
    // and the waker sends the interrupt.
    slot.resched.unwatch()
}

// ---- The reaper ----

fn reaper_key() -> usize {
    &raw const REAPER as usize
}

/// Frees exited threads once their CPUs have switched away from them:
/// each such switch bumps `REAPER` and wakes it.
fn reaper_main(_: usize) {
    let mut seen = 0;
    loop {
        wait::wait_until(reaper_key(), "reap", || REAPER.load(Ordering::Acquire) != seen);
        seen = REAPER.load(Ordering::Acquire);
        loop {
            // Whether a thread off its CPU had its lock held, so that it
            // could not be told dead or alive.
            let mut busy = false;
            let ready = {
                let mut zombies = ZOMBIES.lock_irq();
                let Some(list) = zombies.as_mut() else { break };
                let found = list.iter().position(|t| {
                    if <Arch as Threads>::is_running(&t.context) {
                        return false;
                    }
                    let state = t.state.try_lock();
                    busy |= state.is_none();
                    state.is_some_and(|s| s.run == Run::Dead)
                });
                found.map(|index| list.swap_remove(index))
            };
            match ready {
                Some(thread) => reap(thread),
                // Its switch has bumped `REAPER` already: look again soon.
                None if busy => sleep_ns(1_000_000),
                None => break,
            }
        }
    }
}

fn reap(thread: ThreadRef) {
    let registered = {
        let mut registry = REGISTRY.lock_irq();
        registry.as_mut().and_then(|list| {
            let index = list.iter().position(|t| ThreadRef::ptr_eq(t, &thread))?;
            Some(list.swap_remove(index))
        })
    };
    THREADS.fetch_sub(1, Ordering::Relaxed);
    thread.reaped.store(true, Ordering::Release);
    wait::wake_all(thread.token());
    // The last references go here, in thread context, so the stack can be
    // unmapped (unless a joiner still holds one; it drops it likewise).
    drop(registered);
    drop(thread);
}

/// Whether the thread whose token is `token` is running on a CPU now: a
/// mutex waiter spins only while the owner does (`wait::mutex_wait`). It
/// reads each CPU's `current` word with no lock, so the answer may be out
/// of date by the time it is used, which costs a waiter at most a spin
/// too many or a sleep too soon.
pub(super) fn is_running(token: usize) -> bool {
    (0..Arch::cpu_count().min(MAX_CPUS))
        .any(|cpu| CPUS.get(cpu).current.load(Ordering::Relaxed) == token)
}

/// The thread whose token is `token`.
pub(super) fn registry_find(token: usize) -> Option<ThreadRef> {
    let registry = REGISTRY.lock_irq();
    registry.as_ref()?.iter().find(|t| t.token() == token).cloned()
}

/// The CPU time the threads of `domain`, and of the domains below it,
/// have used, in user mode and in the kernel, those that have ended
/// included (ADR 0940): never less than it was. Walks every thread, for
/// reports, not hot paths.
pub fn domain_cpu_times(domain: &Domain) -> (u64, u64) {
    let registry = REGISTRY.lock_irq();
    let (mut user_ns, mut system_ns) = domain.ended();
    for thread in registry.iter().flatten() {
        if !thread.has_left() && thread.domain().is_within(domain) {
            let (user, system) = thread.cpu_times();
            user_ns += user;
            system_ns += system;
        }
    }
    (user_ns, system_ns)
}

/// Calls `f` on every thread. `f` runs with the registry locked and
/// interrupts off, so it must not block or allocate; it may wake threads.
pub fn for_each_thread(mut f: impl FnMut(&ThreadRef)) {
    let registry = REGISTRY.lock_irq();
    for thread in registry.iter().flatten() {
        f(thread);
    }
}

/// How many threads exist (not yet reaped).
pub fn thread_count() -> usize {
    THREADS.load(Ordering::Relaxed)
}

// ---- Balancing support ----

/// Moves a thread that `take_for` took off `from` to `rq`, the queue of
/// `cpu`.
fn adopt(rq: &mut Rq, cpu: usize, thread: ThreadRef, class: Class) {
    thread.cpu.store(cpu, Ordering::Relaxed);
    count_migration(&thread);
    rq.enqueue(thread, class);
}

/// Counts a move of `thread` to another CPU than the one it ran on last:
/// in its own statistics, and in those of the CPU that moved it, which
/// alone writes them.
fn count_migration(thread: &ThreadRef) {
    thread.stats.migrations.fetch_add(1, Ordering::Relaxed);
    CPUS.get(Arch::current_cpu()).migrations.fetch_add(1, Ordering::Relaxed);
}

// ---- Reports ----

/// Threads that balancing pulled to CPU `cpu`, by level (core, cache,
/// package, node, machine), or `None` if it runs no threads.
pub fn pulled(cpu: usize) -> Option<[u64; Level::ALL.len()]> {
    if cpu >= MAX_CPUS {
        return None;
    }
    CPUS.get(cpu).rq.lock_irq().as_ref().map(|rq| rq.pulled)
}

/// Events that cost the most under a hypervisor, summed over the online
/// CPUs, for the benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Context switches, the ones that took the CPU from a thread that
    /// could have gone on, and moves of threads to another CPU than the
    /// one they ran on last, each of which leaves the thread's memory in
    /// the other CPU's caches.
    pub switches: u64,
    pub preemptions: u64,
    pub migrations: u64,
    /// Moves of a thread running alone on a CPU to a faster idle one, on
    /// a processor whose cores differ (ADR 0740).
    pub moves_up: u64,
    /// Threads kept on the CPU of a waker that handed on, where another
    /// CPU sat idle, and those of them that went to an idle CPU when
    /// their waker went on (ADR 0831).
    pub kept: u64,
    pub let_go: u64,
    /// Writes of the timer hardware.
    pub timer_writes: u64,
    /// Interprocessor interrupts sent.
    pub ipis: u64,
    /// Idle periods that halted, and that a wake-up ended while polling,
    /// and the nanoseconds idle CPUs polled.
    pub halts: u64,
    pub polls: u64,
    pub poll_ns: u64,
    /// Nanoseconds TLB shootdowns waited for other CPUs, and the CPUs
    /// they left to the hypervisor instead.
    pub shootdown_wait_ns: u64,
    pub shootdowns_left: u64,
}

impl Counters {
    /// What happened between `earlier` and this.
    pub fn since(&self, earlier: &Counters) -> Counters {
        Counters {
            switches: self.switches.wrapping_sub(earlier.switches),
            preemptions: self.preemptions.wrapping_sub(earlier.preemptions),
            migrations: self.migrations.wrapping_sub(earlier.migrations),
            moves_up: self.moves_up.wrapping_sub(earlier.moves_up),
            kept: self.kept.wrapping_sub(earlier.kept),
            let_go: self.let_go.wrapping_sub(earlier.let_go),
            timer_writes: self.timer_writes.wrapping_sub(earlier.timer_writes),
            ipis: self.ipis.wrapping_sub(earlier.ipis),
            halts: self.halts.wrapping_sub(earlier.halts),
            polls: self.polls.wrapping_sub(earlier.polls),
            poll_ns: self.poll_ns.wrapping_sub(earlier.poll_ns),
            shootdown_wait_ns: self.shootdown_wait_ns.wrapping_sub(earlier.shootdown_wait_ns),
            shootdowns_left: self.shootdowns_left.wrapping_sub(earlier.shootdowns_left),
        }
    }
}

/// How contended the kernel's mutexes have been since boot
/// ([`wait::mutex_counts`]).
pub fn mutex_counts() -> wait::MutexCounts {
    wait::mutex_counts()
}

/// The counters now.
pub fn counters() -> Counters {
    let mut total = Counters::default();
    for cpu in online().iter() {
        let slot = CPUS.get(cpu);
        total.switches += slot.rq.lock_irq().as_ref().map_or(0, |rq| rq.switches);
        total.preemptions += slot.preemptions.load(Ordering::Relaxed);
        total.migrations += slot.migrations.load(Ordering::Relaxed);
        total.moves_up += slot.moves_up.load(Ordering::Relaxed);
        total.kept += slot.kept.load(Ordering::Relaxed);
        total.let_go += slot.let_go.load(Ordering::Relaxed);
        total.timer_writes += Arch::timer_writes(cpu);
        total.ipis += Arch::ipis_sent(cpu);
        total.halts += slot.halts.load(Ordering::Relaxed);
        total.polls += slot.polls.load(Ordering::Relaxed);
        total.poll_ns += slot.poll_ns.load(Ordering::Relaxed);
        let shootdowns = Arch::shootdowns(cpu);
        total.shootdown_wait_ns += shootdowns.wait_ns;
        total.shootdowns_left += shootdowns.left;
    }
    total
}

/// How many times CPU `cpu` entered its idle state `state`, and the
/// nanoseconds it stayed there, in all.
pub fn idle_state_use(cpu: usize, state: usize) -> (u64, u64) {
    if cpu >= MAX_CPUS || state >= idle::MAX_STATES {
        return (0, 0);
    }
    let slot = CPUS.get(cpu);
    (
        slot.state_entries[state].load(Ordering::Relaxed),
        slot.state_ns[state].load(Ordering::Relaxed),
    )
}

/// Checks the fair queue of every CPU, for the self-tests.
pub fn check_queues() -> Result<(), &'static str> {
    for cpu in online().iter() {
        if let Some(rq) = CPUS.get(cpu).rq.lock_irq().as_ref() {
            rq.check()?;
        }
    }
    Ok(())
}

/// Writes the thread table, for `kdb`.
pub fn write_threads(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let Some(registry) = REGISTRY.try_lock_irq() else {
        line(format_args!("Threads: another CPU holds the thread table"));
        return;
    };
    let list = registry.as_deref().unwrap_or(&[]);
    line(format_args!(
        "{} threads (id, name, CPU, state, policy, lent priority, CPUs allowed, run time, \
         switches, migrations, domain):",
        list.len()
    ));
    let everywhere = online();
    for thread in list {
        let Some(info) = thread.info() else {
            line(format_args!("  {:>4} {:<16} (its lock is held)", thread.id(), thread.name()));
            continue;
        };
        let (run, policy, boost) = (info.run, info.policy, info.boost);
        let mut allowed = radix_klog::TextBuf::<12>::new();
        let _ = match (info.affinity.len(), info.affinity.lowest()) {
            (1, Some(cpu)) => fmt::Write::write_fmt(&mut allowed, format_args!("cpu{cpu}")),
            _ if everywhere.is_subset(&info.affinity) => fmt::Write::write_str(&mut allowed, "all"),
            (n, _) => fmt::Write::write_fmt(&mut allowed, format_args!("{n} CPUs")),
        };
        let mut state = radix_klog::TextBuf::<40>::new();
        let _ = fmt::Write::write_fmt(&mut state, format_args!("{run}"));
        let mut how = radix_klog::TextBuf::<24>::new();
        let _ = fmt::Write::write_fmt(&mut how, format_args!("{policy}"));
        line(format_args!(
            "  {:>4} {:<16} cpu{:<3} {:<22} {:<16} {:>2} {:<8} {:>7}.{:03} s {:>8} {:>5} {}",
            thread.id(),
            thread.name(),
            thread.cpu(),
            state,
            how,
            boost,
            allowed,
            thread.runtime_ns() / 1_000_000_000,
            thread.runtime_ns() / 1_000_000 % 1000,
            thread.switches(),
            thread.migrations(),
            thread.domain().name()
        ));
    }
}

/// Writes where each thread waits but `except`: its state, and the
/// functions down its stack unless it is on a CPU. For the report of a
/// machine that hangs (`user::power`). The thread table is unlocked between
/// threads, as a hundred stacks take a slow serial port seconds.
pub fn write_waits(except: Option<&Thread>, line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let mut last = 0;
    while let Some(thread) = thread_after(last) {
        last = thread.id();
        if except.is_none_or(|except| except.id() != last) {
            write_wait(&thread, line);
        }
    }
}

/// Writes where `thread` waits, as [`write_waits`] does.
pub fn write_wait(thread: &Thread, line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let mut state = radix_klog::TextBuf::<40>::new();
    let _ = match thread.info() {
        Some(info) => fmt::Write::write_fmt(&mut state, format_args!("{}", info.run)),
        None => fmt::Write::write_str(&mut state, "its lock is held"),
    };
    let (id, name, cpu) = (thread.id(), thread.name(), thread.cpu());
    line(format_args!("thread {id} `{name}`, cpu{cpu}, {state}"));
    if let Some(trace) = crate::symbols::Backtrace::of_context(&thread.context) {
        trace.write(line);
    }
}

/// The thread with the lowest number above `id`.
fn thread_after(id: u64) -> Option<ThreadRef> {
    let registry = REGISTRY.lock_irq();
    registry.as_ref()?.iter().filter(|thread| thread.id() > id).min_by_key(|t| t.id()).cloned()
}

/// Writes every CPU's run queue and the threads asleep on its timer, for
/// `kdb` and the self-tests' reports.
pub fn write_queues(line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let (wakeups, handoffs, boosts) = wait::stats();
    let mut waiting = radix_klog::TextBuf::<16>::new();
    let _ = match wait::waiting() {
        Some(n) => fmt::Write::write_fmt(&mut waiting, format_args!("{n}")),
        None => fmt::Write::write_str(&mut waiting, "(locked)"),
    };
    line(format_args!(
        "Scheduler: {} threads, {} waiting in the wait table; {} wake-ups through it, {} mutex \
         handoffs, {} priority loans; {} grace periods",
        thread_count(),
        waiting,
        wakeups,
        handoffs,
        boosts,
        rcu::completed()
    ));
    for cpu in 0..Arch::cpu_count().min(MAX_CPUS) {
        let slot = CPUS.get(cpu);
        if !slot.online.load(Ordering::Relaxed) {
            continue;
        }
        write_queue(cpu, slot, line);
        write_sleepers(slot, line);
    }
}

/// Writes CPU `cpu`'s run queue, copied out first: a line can take a slow
/// serial console tens of milliseconds, and with the queue's lock held the
/// CPU would take no interrupt meanwhile.
#[inline(never)]
fn write_queue(cpu: usize, slot: &CpuSched, line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let mut queued: [Option<(ThreadRef, bool, Weighing)>; REPORTED] = Default::default();
    let (count, current, switches, pulled) = {
        let Some(guard) = slot.rq.try_lock_irq() else {
            line(format_args!("  cpu{cpu}: another CPU holds its run queue"));
            return;
        };
        let Some(rq) = guard.as_ref() else { return };
        let mut copies = queued.iter_mut();
        rq.for_each(|thread, running, weighing| {
            if let Some(copy) = copies.next() {
                *copy = Some((thread.clone(), running, weighing));
            }
        });
        (rq.len(), rq.current.clone(), rq.switches, rq.pulled)
    };
    line(format_args!(
        "  cpu{cpu}: {count} queued, running `{}`; {switches} switches, {} preemptions, {} ms \
         idle; pulled {}/{}/{}/{}/{} (core/cache/package/node/machine){}",
        current.name(),
        slot.preemptions.load(Ordering::Relaxed),
        slot.idle_ns.load(Ordering::Relaxed) / 1_000_000,
        pulled[0],
        pulled[1],
        pulled[2],
        pulled[3],
        pulled[4],
        if slot.resched.pending() { "; switch pending" } else { "" }
    ));
    for (thread, running, weighing) in queued.iter().flatten() {
        let mut how = radix_klog::TextBuf::<24>::new();
        let _ = match weighing {
            Weighing::Weight(weight) => {
                fmt::Write::write_fmt(&mut how, format_args!("weight {weight}"))
            }
            Weighing::Prio(prio) => {
                fmt::Write::write_fmt(&mut how, format_args!("real-time {prio}"))
            }
        };
        line(format_args!(
            "    {} {:<16} {}",
            if *running { "*" } else { " " },
            thread.name(),
            how
        ));
    }
    if count > REPORTED {
        line(format_args!("    {} more", count - REPORTED));
    }
}

/// Writes the threads asleep on the timer of `slot`'s CPU, copied out first:
/// the CPU's timer interrupt takes the list.
#[inline(never)]
fn write_sleepers(slot: &CpuSched, line: &mut dyn FnMut(fmt::Arguments<'_>)) {
    let mut sleepers: [Option<(u64, ThreadRef)>; REPORTED] = Default::default();
    let more = {
        let Some(timers) = slot.timers.try_lock_irq() else {
            line(format_args!("    (another CPU holds its timer list)"));
            return;
        };
        let list = timers.as_deref().unwrap_or(&[]);
        for (copy, (at, thread)) in sleepers.iter_mut().zip(list) {
            *copy = Some((*at, thread.clone()));
        }
        list.len().saturating_sub(REPORTED)
    };
    let now = Arch::now_ns();
    for (at, thread) in sleepers.iter().flatten() {
        line(format_args!("    sleeping: {} {:<16} {}", thread.id(), thread.name(), At(*at, now)));
    }
    if more > 0 {
        line(format_args!("    sleeping: {more} more"));
    }
}

/// Threads a report lists per CPU, of those queued and of those asleep.
const REPORTED: usize = 16;

/// A timer's deadline, as the reports show it: how far ahead, or how late.
struct At(u64, u64);

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(at, now) = *self;
        match at.checked_sub(now) {
            _ if at == u64::MAX => f.write_str("until woken"),
            Some(ahead) => write!(f, "wakes in {} µs", ahead / 1_000),
            None => write!(f, "{} µs late", (now - at) / 1_000),
        }
    }
}
