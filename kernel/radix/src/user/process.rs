// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Processes (Phase 6, radix-process(2)): an address space, a capability
//! space and the threads that run in them, which end together.
//!
//! A process is built by whoever holds its capability with the control
//! right: the kernel for Spark and its test programs (`init`, `launch`),
//! a loader in user space for every other program. It has two capability
//! spaces: the one its threads name capabilities in, and a hidden one
//! that keeps its address space's original capability (slot 0) and up to
//! `KEEP_SLOTS` capabilities its maker keeps for it, such as the frames
//! of its image, which its threads cannot reach.
//!
//! A process ends ([`ProcessObject::end`]) when its last thread exits,
//! when a fault stops one of its threads, when a holder of the control
//! right calls `exit`, or when its last capability is deleted. Its threads
//! are asked to stop, and whoever sees the last of them go finishes it
//! ([`ProcessObject::finish`]): both its capability spaces are destroyed,
//! which frees everything it held, its address space is let go, and the
//! notification `notify_exit` named is signalled. What is left is its
//! number and exit code until its last capability is deleted.
//!
//! A process made with `process.create` belongs to the process it was made
//! for, and ends when that one does ([`ProcessObject::finish`] ends the
//! processes it made). So whatever a program makes goes when it ends, even
//! a process that holds the only capability to itself, which nothing could
//! reach or end otherwise.
//!
//! Finishing needs the capability store, so a process that ends because
//! the store released it (its last capability went, under the store's
//! locks) is finished once the change is done and the locks have gone
//! ([`finish_pending`], from `caps::finish`). Processes waiting to be
//! finished are linked through themselves, so ending one never needs
//! memory.
//!
//! Since Phase 8 a process also has a POSIX side (`posix`): its place in
//! the process tree, its signals and its timers. A process `fork` makes,
//! or one `exec` starts after `create`, does not end with its maker: its
//! parent waits for it instead. Telling the parent that a process has
//! finished may send signals, which may end more processes, so a process
//! [`finish_pending`] finished tells it after the rest of the store's
//! change is finished ([`report_finished`]).
//!
//! A process's credentials (`super::credentials`) and the spaces it is a
//! member of (`super::memberships`) are records on the heap, shared with
//! the processes that have the same and replaced whole when they change,
//! as Linux's `struct cred` and `nsproxy` are: the object itself is built
//! on the stack (ADR 0058), and holds one pointer to each.
//!
//! Lock order: the capability store's locks, then a process's POSIX
//! state, then its state, then a thread's signals, then a thread's
//! scheduler state (`sched::wake`, `sched::interrupt`). The lock over a
//! process's credentials is taken last of all, only to copy or replace
//! the pointer.

use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_abi::endpoint::NO_SLOT;
use radix_abi::startup;

use radix_abi::address_space::USER_TOP;
use radix_abi::capability::ObjectKind as AbiKind;
use radix_abi::errors::Kernel;
use radix_abi::process::{
    self, EXIT_FAULT, EXIT_STOPPED, IO_LEVELS, IoClass, KEEP_SLOTS, MAX_SLOTS, MIN_SLOTS, NAME_MAX,
    ProcessState, UNLIMITED,
};
use radix_cap::{Derivation, ObjectKind, Rights, SLOT_BYTES, SlotRef, SpaceId};
use radix_checkpoint::process::ProcessRecord;
use radix_checkpoint::{Writer, tags};
use radix_hal::UserMode;
use radix_klog::info;
use radix_mm::{Flags, HEAP, Kmalloc, PAGE_SIZE};
use radix_posix::clocks::ClockOffsets;
use radix_posix::confine::Confinement;
use radix_sched::Split;
use radix_sync::{Mutex, SpinLock};

use super::account::{Account, AccountRef, Charge};
use super::credentials::{Credentials, CredentialsRef};
use super::ipc::{self, Endpoint};
use super::logins::Login;
use super::memberships::{Memberships, MembershipsRef, MountSpace, Owner};
use super::memory::{SpaceObject, SpaceRef};
use super::methods::{Answer, answer};
use super::names::Identity;
use super::notify::{Notification, NotificationRef};
use super::numbers::NumbersRef;
use super::objects::{self, Found, Object};
use super::posix::poll::Polled;
use super::posix::{self, PosixState, ThreadSignals};
use super::queue::EventQueue;
use super::{
    Result, UserRef, UserThread, cap_error, default_window, error, set_ready, thread_main,
};
use crate::Arch;
use crate::caps;
use crate::domains::DomainRef;
use crate::fs::shm::ipc::IpcRef;
use crate::fs::trace::TraceRef;
use crate::net::space::SpaceRef as NetworkRef;
use crate::sched::{self, Name, Options, SpawnError, ThreadRef, wait};

/// A process, shared.
pub type ProcessRef = Arc<ProcessObject, Kmalloc>;

/// What `ProcessObject::exited` holds once the process has exited.
const EXITED: u8 = 1;
/// What it holds besides, once its parent has waited for it.
const REAPED: u8 = 2;

/// How a thread of a process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It exited (`thread.exit`), with a code.
    Exit,
    /// A fault ended it: the process ends with `EXIT_FAULT`.
    Fault,
    /// It was stopped.
    Stop,
}

/// Where a new thread starts in user mode.
#[derive(Clone, Copy)]
pub enum Start {
    /// At an entry point, with its stack pointer and an argument in its
    /// first argument register; every other register zero.
    Fresh([u64; 3]),
    /// With every register as given: a forked thread, which goes on where
    /// its parent called `fork`.
    Registers(<Arch as UserMode>::UserRegisters),
    /// With every register as given, at the number in its process's number
    /// space a checkpoint gave it, through the return path a system call
    /// takes (radix-process(2)'s `restore_thread`): it takes its pending
    /// signals and runs again the call a settle ended before it goes on.
    Restored(<Arch as UserMode>::UserRegisters, u32),
}

/// A process.
pub struct ProcessObject {
    /// Its number, unique among processes and threads since boot.
    number: u64,
    /// Whether a thread of it has had its number: its first thread does.
    numbered: AtomicBool,
    /// Its name, which its threads take when they start.
    name: SpinLock<Name>,
    /// Its credentials: the name it acts for (ADR 0214), which only
    /// changes before it starts (radix-names(2)), and its place in a user
    /// map, with its Linux credentials there (ADR 0632).
    credentials: SpinLock<CredentialsRef>,
    /// Whether its credentials put it in a user map whose ids are the
    /// machine's (`UserMap::of_machine`), set with them each time they are
    /// replaced: the calls that show and take real ids read it without the
    /// credentials' lock (`Caller::machine_map`), so that a process in no
    /// such map, as nearly all are, pays nothing more on each `stat`.
    in_machine_map: AtomicBool,
    /// The capability space its threads use.
    cspace: SpaceId,
    /// The hidden capability space: its address space's original
    /// capability in slot 0, and what its maker keeps for it after.
    keep: SpaceId,
    /// Its address space, until it has ended.
    space: SpinLock<Option<SpaceRef>>,
    /// What objects it makes are charged to, and its threads run in.
    account: AccountRef,
    state: SpinLock<State>,
    /// Set, with the state locked, once its phase has left created and
    /// running: what a signal's sender looks at without the lock.
    ending: AtomicBool,
    /// [`EXITED`], set with the state locked, once it has exited: what a
    /// waiter for its end looks at, with the wait table's lock held, which
    /// interrupt handlers take and the state's lock must not be taken
    /// under. With [`REAPED`] once its parent has waited for it (it is no
    /// zombie any more), set before `polled` is changed for that: a process
    /// file for it holds a weak reference, which keeps finding the process
    /// while anything else holds it. One byte for both: the object is built
    /// on the stack (ADR 0058), where each field costs its size twice.
    exited: AtomicU8,
    /// How many of its threads have not exited, set with the state locked
    /// whenever it changes, for the same reason: `exec` waits on it.
    live_threads: AtomicUsize,
    /// Called once it has exited: Spark's end stops the kernel.
    on_exit: Option<fn(&ProcessObject, u64)>,
    /// The next process waiting to be finished, while it waits.
    pending: SpinLock<Option<ProcessRef>>,
    /// The processes made for it, which end when it does; `None` once it
    /// has ended, when no more can be made for it.
    made: SpinLock<Option<Vec<Weak<ProcessObject, Kmalloc>, Kmalloc>>>,
    /// The slots `grow` added, charged to its account.
    grown: Mutex<Option<Charge>>,
    /// The network space it is in, `None` for the machine's: its sockets
    /// are made in it, and its SLOT_NETWORK holds a capability to it
    /// (ADR 0638). A process made by another and a child `fork` makes are
    /// in the maker's and the parent's.
    network: Mutex<Option<NetworkRef>>,
    /// The CPU time of its threads that have exited, in nanoseconds.
    exited_ns: AtomicU64,
    /// Theirs: the timer's samples of them in user mode and in the
    /// kernel, and their voluntary and involuntary switches.
    exited_ticks: [AtomicU64; 2],
    exited_switches: [AtomicU64; 2],
    /// Its CPU time as [`ProcessObject::cpu_times`] last split it.
    split: SpinLock<Split>,
    /// When it was made, in nanoseconds since boot.
    started_ns: u64,
    /// The bytes its threads have read and written with radix-file(2)'s
    /// methods, from files, pipes, sockets and terminals alike.
    read_bytes: AtomicU64,
    written_bytes: AtomicU64,
    /// The bytes its threads have read from disks and written to them
    /// (ADR 0476): reads the devices finished for them, and writes they
    /// left dirty in the page cache or made to a disk directly.
    disk_read_bytes: AtomicU64,
    disk_written_bytes: AtomicU64,
    /// RLIMIT_FSIZE's soft limit, as its POSIX state keeps it, for writes,
    /// which read it without that lock: whatever sets that limit sets this
    /// too.
    file_size_limit: AtomicU64,
    /// Its I/O class and level (radix-process(2)'s `io_priority`): the
    /// class in bits 8 to 15, the level in bits 0 to 7.
    io_priority: AtomicU32,
    /// Held while the scheduling of one of its threads is changed from
    /// outside, and by `exec` from when its new thread takes the old one's
    /// until it has the old one's place and number
    /// ([`posix::priority`]).
    pub(super) rescheduling: Mutex<()>,
    /// The arguments its program started with, each ending with a NUL, up
    /// to ARGS_KEPT bytes (`/processes/<n>/cmdline`): a forked child's are
    /// its parent's, as on Linux; none before `exec` otherwise.
    args: SpinLock<Option<Vec<u8, Kmalloc>>>,
    /// Its POSIX side (Phase 8).
    pub posix: SpinLock<PosixState>,
    /// Moves when one of its children changes, for `wait`.
    pub child_events: AtomicU64,
    /// Signalled when one of its children changes (`notify_children`): a
    /// notification and the bits to set.
    pub child_notify: SpinLock<Option<(NotificationRef, u64)>>,
    /// Moves when a signal is sent to it or one of its threads, for
    /// `signal_wait`.
    pub signal_events: AtomicU64,
    /// How many of its threads are in `signal_wait`: a signal sent while
    /// none is wakes no one.
    pub signal_waiters: AtomicU32,
    /// What polls of a signal file (`fs::signal_file`) made by this
    /// process's threads, and of a process file (`fs::process_file`) for
    /// it, look at: changed whenever a signal is queued for the process or
    /// one of its threads, once it has exited, and once its parent has
    /// waited for it. One for both, which costs a poll that looks again
    /// for nothing, and on the heap: the object is built on the stack (ADR
    /// 0058), where each field costs its size twice.
    pub polled: Box<Polled, Kmalloc>,
    /// Whether a signal has stopped it: what its stopped threads wait on.
    pub stopped: AtomicBool,
    /// Whether it is a POSIX child: `exec` started it after `create`, so
    /// it does not end with its maker.
    posix_child: AtomicBool,
    /// Whether it has taken a POSIX record lock (`fs::locks`), which go
    /// when it ends or deletes a capability of their file.
    record_locks: AtomicBool,
    /// Whether it keeps System V semaphore undo adjustments (ADR 0490),
    /// which its end makes.
    sem_undo: AtomicBool,
    /// The trace that follows it (`fs::trace`), if one does.
    trace: SpinLock<Option<TraceRef>>,
    /// Whether one does: what each of its system calls looks at first.
    traced: AtomicBool,
    /// Whether it may make its private anonymous memory writable and
    /// executable at once (memory.jit, ADR 0624): set by radix-jit(2)'s
    /// `allow`, copied by `fork`, kept by `exec`, and never cleared.
    jit: AtomicBool,
    /// Whether it asked for writable and executable memory without
    /// memory.jit and was refused, which `/processes/<n>/status` and
    /// radix-jit(2)'s `state` tell, so that a launcher can say why.
    jit_refused: AtomicBool,
    /// How it confined itself (`confine`, ADR 1400), as
    /// [`Confinement::bits`]: it is read at each call, and only ever gets
    /// stricter.
    confinement: AtomicU32,
    /// Its Linux side: whether its program is a Linux program, which each
    /// of its system calls looks at as it looks at `traced`, and that
    /// program's break (ADR 0611).
    pub linux: super::linux::LinuxProcess,
    /// Its number in its number space, 0 in the machine's, where its
    /// number is [`ProcessObject::number`]: what `getpid` gives a Linux
    /// program, read without a lock.
    local: AtomicU32,
    /// Its login session, packed (`Login::pack`, ADR 1121): set before it
    /// runs, by its maker's or its parent's, or by `new_login` or
    /// `join_login`, and never changed after, so read without a lock.
    login: AtomicU64,
}

struct State {
    phase: ProcessState,
    /// The exit code, from when it began to end.
    code: u64,
    /// Its threads that have not exited, without one that called `exec`
    /// and gave its place to the new program's.
    threads: Vec<ThreadRef, Kmalloc>,
    /// Signalled when it exits: a notification and the bits to set.
    notify: Option<(NotificationRef, u64)>,
    /// Someone has taken on finishing it.
    finishing: bool,
    /// The spaces it is a member of, `None` for the machine's of every
    /// kind, set before it runs: with its threads, each of which after the
    /// first is given numbers in its number space as it starts (ADR 0631).
    memberships: Option<MembershipsRef>,
}

/// The most bytes of a program's arguments a process keeps for
/// `/processes/<n>/cmdline`: a page, as Linux shows (from the program's memory)
/// up to a page of them to other processes.
pub const ARGS_KEPT: usize = 4096;

/// Whether the first process, numbered 1, has been made; the others take
/// their numbers from the count threads have theirs from
/// ([`sched::take_number`]).
static FIRST_MADE: AtomicBool = AtomicBool::new(false);

/// The first of the processes waiting to be finished, linked through
/// their `pending`.
static PENDING: SpinLock<Option<ProcessRef>> = SpinLock::new(None);
/// Whether any process waits to be finished, so that the store's changes
/// need not take [`PENDING`]'s lock to see that none does.
static ANY_PENDING: AtomicBool = AtomicBool::new(false);

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// The kernel memory a process with `slots` slots takes, which `create`
/// charges: the object, its two capability spaces, and its address space
/// with the top page table. The space charges the lower ones to its domain
/// as it makes them (`SpaceObject::charge`).
pub fn bytes_of(slots: u32) -> u64 {
    let spaces = (slots as usize + KEEP_SLOTS as usize + 1) * SLOT_BYTES;
    (size_of::<ProcessObject>() + size_of::<SpaceObject>() + spaces) as u64 + PAGE_SIZE as u64
}

/// Makes a process with a capability space of `slots` slots, named
/// `name`, whose objects and threads are charged to `account`, and puts
/// its original capability, with every right, in `at`, or with `None` in
/// its own SLOT_PROCESS (a forked process, which holds itself). `charge`
/// is what the process itself is charged to its maker; the store keeps
/// it with the process until the process goes. A process made for `maker` ends when
/// `maker` does, and acts for its name, or else for root; if `maker` has
/// ended already, this fails with `gone`.
pub fn create(
    at: Option<SlotRef>,
    name: &str,
    slots: u32,
    account: AccountRef,
    charge: Option<Charge>,
    maker: Option<&ProcessObject>,
    on_exit: Option<fn(&ProcessObject, u64)>,
) -> Result<ProcessRef> {
    if !(MIN_SLOTS..=MAX_SLOTS).contains(&slots) {
        return Err(Kernel::InvalidArgument.status(1));
    }
    crate::console::started_process();
    let space = SpaceObject::new(Some(account.domain().clone())).ok_or(error(Kernel::NoMemory))?;
    let mut threads = Vec::new_in(HEAP.with(Flags::ATOMIC));
    threads.try_reserve(1).map_err(|_| error(Kernel::NoMemory))?;
    let posix = PosixState::new().ok_or(error(Kernel::NoMemory))?;
    // Nobody can name the new spaces until the process's capability is
    // placed, last, so they are made one change after another.
    let store = caps::store().map_err(cap_error)?;
    let cspace = store.create_space(slots).map_err(cap_error)?;
    let keep = match store.create_space(KEEP_SLOTS + 1) {
        Ok(keep) => keep,
        Err(err) => {
            let _ = caps::destroy_space(cspace);
            return Err(cap_error(err));
        }
    };
    let made = (|| {
        let kind = ObjectKind::AddressSpace;
        let mut object = Some(Object::Space(space.clone()));
        objects::create(SlotRef::new(keep, 0), kind, kind.rights(), &mut object, None)?;
        // Its maker's place in a user map too, with the maker's credentials
        // there: a process in a map makes none outside it, as on Linux.
        let credentials = match maker {
            Some(maker) => maker.credentials(),
            None => Credentials::record(Identity::ROOT, None)?,
        };
        let process =
            allocate(name, cspace, keep, space, account, threads, on_exit, posix, credentials)?;
        // Before its capability exists, so that a failure leaves nothing
        // to undo but the spaces.
        if let Some(maker) = maker {
            maker.made_one(&process)?;
            // A process made for another is a member of its spaces too, as
            // a Linux process's children share its namespaces (ADR 0631).
            if let Some(memberships) = maker.memberships() {
                process.join_memberships(&memberships)?;
            }
            process.set_network(maker.network());
            // Nothing runs in it yet.
            let _ = process.set_login(maker.login());
        }
        let at = at.unwrap_or(SlotRef::new(cspace, startup::SLOT_PROCESS));
        let kind = ObjectKind::Process;
        let mut object = Some(Object::Process(process.clone()));
        objects::create(at, kind, kind.rights(), &mut object, charge)?;
        Ok(process)
    })();
    if made.is_err() {
        let _ = caps::destroy_space(cspace);
        let _ = caps::destroy_space(keep);
    }
    made
}

/// Makes the object of a process `create` is making, on the heap. Kept out
/// of `create`, whose frame would otherwise hold the object twice (ADR
/// 0058).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn allocate(
    name: &str,
    cspace: SpaceId,
    keep: SpaceId,
    space: SpaceRef,
    account: AccountRef,
    threads: Vec<ThreadRef, Kmalloc>,
    on_exit: Option<fn(&ProcessObject, u64)>,
    posix: PosixState,
    credentials: CredentialsRef,
) -> Result<ProcessRef> {
    let polled = Box::try_new_in(Polled::new(), kmalloc()).map_err(|_| error(Kernel::NoMemory))?;
    let process =
        object(name, cspace, keep, space, account, threads, on_exit, posix, credentials, polled);
    Arc::try_new_in(process, kmalloc()).map_err(|_| error(Kernel::NoMemory))
}

/// The object `allocate` puts on the heap. Built out of line, so that the
/// temporaries its fields are made in are not in `allocate`'s frame as well
/// as the object (ADR 0058).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn object(
    name: &str,
    cspace: SpaceId,
    keep: SpaceId,
    space: SpaceRef,
    account: AccountRef,
    threads: Vec<ThreadRef, Kmalloc>,
    on_exit: Option<fn(&ProcessObject, u64)>,
    posix: PosixState,
    credentials: CredentialsRef,
    polled: Box<Polled, Kmalloc>,
) -> ProcessObject {
    ProcessObject {
        // First: made after the other fields, it cost the frame that holds
        // the whole object 16 bytes more (ADR 0058).
        posix: SpinLock::new(posix),
        number: if FIRST_MADE.swap(true, Ordering::Relaxed) { sched::take_number() } else { 1 },
        numbered: AtomicBool::new(false),
        name: SpinLock::new(Name::new(name)),
        in_machine_map: AtomicBool::new(of_machine_map(&credentials)),
        credentials: SpinLock::new(credentials),
        cspace,
        keep,
        space: SpinLock::new(Some(space)),
        account,
        state: SpinLock::new(State {
            phase: ProcessState::Created,
            code: 0,
            threads,
            notify: None,
            finishing: false,
            memberships: None,
        }),
        ending: AtomicBool::new(false),
        exited: AtomicU8::new(0),
        live_threads: AtomicUsize::new(0),
        on_exit,
        pending: SpinLock::new(None),
        made: SpinLock::new(Some(Vec::new_in(HEAP.with(Flags::ATOMIC)))),
        grown: Mutex::new(None),
        network: Mutex::new(None),
        exited_ns: AtomicU64::new(0),
        exited_ticks: [const { AtomicU64::new(0) }; 2],
        exited_switches: [const { AtomicU64::new(0) }; 2],
        split: SpinLock::new(Split::new()),
        started_ns: sched::now_ns(),
        read_bytes: AtomicU64::new(0),
        written_bytes: AtomicU64::new(0),
        disk_read_bytes: AtomicU64::new(0),
        disk_written_bytes: AtomicU64::new(0),
        file_size_limit: AtomicU64::new(UNLIMITED),
        io_priority: AtomicU32::new(0),
        rescheduling: Mutex::new(()),
        args: SpinLock::new(None),
        child_events: AtomicU64::new(0),
        child_notify: SpinLock::new(None),
        signal_events: AtomicU64::new(0),
        signal_waiters: AtomicU32::new(0),
        polled,
        stopped: AtomicBool::new(false),
        posix_child: AtomicBool::new(false),
        record_locks: AtomicBool::new(false),
        sem_undo: AtomicBool::new(false),
        trace: SpinLock::new(None),
        traced: AtomicBool::new(false),
        jit: AtomicBool::new(false),
        jit_refused: AtomicBool::new(false),
        confinement: AtomicU32::new(Confinement::NONE.bits()),
        linux: super::linux::LinuxProcess::new(),
        local: AtomicU32::new(0),
        login: AtomicU64::new(0),
    }
}

/// Whether `credentials` put a process in a user map whose ids are the
/// machine's (`UserMap::of_machine`), which holds for the map's life.
fn of_machine_map(credentials: &Credentials) -> bool {
    credentials.inside.as_ref().is_some_and(|inside| inside.map.of_machine())
}

impl Drop for ProcessObject {
    /// Lets go of its numbers in its number space and those above it,
    /// once nothing holds it: a zombie keeps them until it is waited for.
    fn drop(&mut self) {
        let memberships = self.state.get_mut().memberships.take();
        if let Some(space) =
            memberships.as_ref().and_then(|memberships| memberships.numbers.as_ref())
        {
            space.release(self.number);
        }
    }
}

impl ProcessObject {
    /// Whether a trace follows it (radix-trace(2)).
    #[inline(always)]
    pub fn traced(&self) -> bool {
        self.traced.load(Ordering::Relaxed)
    }

    /// Runs `f` on the trace that follows it, which `f` may change, with
    /// that locked. A trace `f` takes out must go once the lock has.
    pub fn with_trace<R>(&self, f: impl FnOnce(&mut Option<TraceRef>) -> R) -> R {
        let mut trace = self.trace.lock();
        let result = f(&mut trace);
        self.traced.store(trace.is_some(), Ordering::Relaxed);
        result
    }

    /// The domain its threads run in.
    pub fn domain(&self) -> &DomainRef {
        self.account.domain()
    }

    /// Its number: its machine number, unique since boot, which the
    /// native methods take and give.
    pub fn number(&self) -> u64 {
        self.number
    }

    /// Its number in its own number space: [`ProcessObject::number`] in
    /// the machine's (ADR 0631).
    pub fn local_number(&self) -> u64 {
        match self.local.load(Ordering::Acquire) {
            0 => self.number,
            local => u64::from(local),
        }
    }

    /// Whether it is in a number space other than the machine's.
    pub fn in_space(&self) -> bool {
        self.local.load(Ordering::Acquire) != 0
    }

    /// The spaces it is a member of, `None` for the machine's of every
    /// kind. Takes its state's lock, which comes after the process tree's
    /// and its POSIX state's.
    pub fn memberships(&self) -> Option<MembershipsRef> {
        self.state.lock().memberships.clone()
    }

    /// Its number space, `None` for the machine's. Takes its state's lock,
    /// which comes after the process tree's and its POSIX state's.
    pub fn numbers(&self) -> Option<NumbersRef> {
        if !self.in_space() {
            return None;
        }
        self.state.lock().memberships.as_ref()?.numbers.clone()
    }

    /// How far the clocks it reads are from the machine's: its number
    /// space's offsets (ADR 0956), none in the machine's. Takes its state's
    /// lock, as [`Self::numbers`] does.
    pub fn clock_offsets(&self) -> ClockOffsets {
        self.numbers().map_or(ClockOffsets::NONE, |numbers| numbers.clock_offsets())
    }

    /// The number space its children are made in, when `unshare` made one
    /// (Linux's `pid_for_children`): `None` for its own.
    pub fn children_numbers(&self) -> Option<NumbersRef> {
        self.state.lock().memberships.as_ref()?.children.clone()
    }

    /// The place of the System V objects its calls reach, when `unshare` or
    /// `setns` gave it one of its own (ADR 0639): `None` for the memory
    /// filesystem of its root's `/dev/shm`.
    pub fn ipc(&self) -> Option<IpcRef> {
        self.state.lock().memberships.as_ref()?.ipc.clone()
    }

    /// Its mount namespace, when it is not the one its root is in.
    pub fn mount_space(&self) -> Option<MountSpace> {
        self.state.lock().memberships.as_ref()?.mount.clone()
    }

    /// Its cgroup namespace, when it is not its domain's own: the domain it
    /// is rooted at and its id.
    pub fn cgroup_space(&self) -> Option<(DomainRef, u64)> {
        self.state.lock().memberships.as_ref()?.cgroup.clone()
    }

    /// Puts in place of its memberships the record `change` makes of them,
    /// whole, as a running process's `unshare` and `setns` change what it
    /// is in but its number space, which `change` leaves as it finds it:
    /// the new record is made with no lock held, and put in place only if
    /// no other change came first, or `change` is called again with what
    /// that left.
    ///
    /// # Errors
    ///
    /// What `change` fails with.
    pub fn change_memberships(
        &self,
        change: impl Fn(&Memberships) -> Result<Memberships>,
    ) -> Result<()> {
        loop {
            let now = self.memberships();
            let new = match &now {
                Some(now) => change(now)?,
                None => change(&Memberships::none())?,
            };
            let new = if new.is_none() { None } else { Some(new.record()?) };
            let mut state = self.state.lock();
            let same = match (&state.memberships, &now) {
                (Some(held), Some(read)) => Arc::ptr_eq(held, read),
                (held, read) => held.is_none() && read.is_none(),
            };
            if same {
                let replaced = core::mem::replace(&mut state.memberships, new);
                drop(state);
                drop(replaced);
                return Ok(());
            }
        }
    }

    /// Puts `new` in place of its memberships if they are still `old`, as
    /// [`ProcessObject::memberships`] gave them, and says whether it did:
    /// `unshare` and `setns` make the new record first, so that nothing can
    /// fail once they change what the process is in.
    pub fn swap_memberships(
        &self,
        old: &Option<MembershipsRef>,
        new: Option<MembershipsRef>,
    ) -> bool {
        let mut state = self.state.lock();
        let same = match (&state.memberships, old) {
            (Some(held), Some(read)) => Arc::ptr_eq(held, read),
            (held, read) => held.is_none() && read.is_none(),
        };
        if !same {
            return false;
        }
        let replaced = core::mem::replace(&mut state.memberships, new);
        drop(state);
        drop(replaced);
        true
    }

    /// The network space it is in, `None` for the machine's (ADR 0638).
    pub fn network(&self) -> Option<NetworkRef> {
        self.network.lock().clone()
    }

    /// Puts it in the network space `space`, `None` for the machine's, in
    /// place of the one it was in: a process before it runs, which
    /// radix-process(2)'s `join` and `fork` and `create` do.
    pub fn set_network(&self, space: Option<NetworkRef>) {
        let old = core::mem::replace(&mut *self.network.lock(), space);
        drop(old);
    }

    /// Whether it is the process 1 of a number space other than the
    /// machine's, which takes signals as Linux's init of a PID namespace
    /// does (`posix::signal`).
    pub fn is_space_first(&self) -> bool {
        self.local.load(Ordering::Acquire) == 1
    }

    /// The machine number of its number space's process 1, 0 in the
    /// machine's space: what the process tree keeps of its space.
    pub fn space_first(&self) -> u64 {
        self.numbers().map_or(0, |space| space.first())
    }

    /// Makes it a member of the spaces `memberships` names before it has
    /// run, in place of those it was in, giving it its numbers in the
    /// number space and in those above it: `create` makes a process made
    /// for another a member of that one's spaces and `fork` a child of its
    /// parent's, as a Linux process's children share its namespaces, and
    /// radix-process(2)'s `join` puts a process its caller made in a space
    /// below the caller's (ADR 0631).
    ///
    /// # Errors
    ///
    /// invalid_argument if a thread of it has started; no_memory as
    /// `NumberSpace::give` fails.
    pub fn join_memberships(&self, memberships: &MembershipsRef) -> Result<()> {
        self.join_with(|_| Ok(memberships.clone()))
    }

    /// Puts it in number space `space` before it has run, as
    /// [`Self::join_memberships`] does, and keeps the rest of its
    /// memberships: radix-process(2)'s `join` of a number space changes
    /// that one alone, whichever kinds it was put in first.
    ///
    /// # Errors
    ///
    /// As [`Self::join_memberships`].
    pub fn join_numbers(&self, space: &NumbersRef) -> Result<()> {
        self.join_with(|old| {
            let mut record = old.map_or_else(Memberships::none, Clone::clone);
            record.numbers = Some(space.clone());
            // Its children are numbered in its own space, as a process
            // made in that space is.
            record.children = None;
            record.owners.numbers = Owner::Initial;
            record.owners.children = Owner::Initial;
            record.record()
        })
    }

    /// Makes it a member of number space `space` at number `number`, as
    /// [`Self::join_numbers`] does at the next free one: a process restored
    /// at the number it had (radix-process(2)'s `restore`).
    ///
    /// # Errors
    ///
    /// As [`Self::join_numbers`], and occupied if `number` is taken.
    pub fn join_numbers_at(&self, space: &NumbersRef, number: u32) -> Result<()> {
        self.join_at(Some(number), |old| {
            let mut record = old.map_or_else(Memberships::none, Clone::clone);
            record.numbers = Some(space.clone());
            record.children = None;
            record.owners.numbers = Owner::Initial;
            record.owners.children = Owner::Initial;
            record.record()
        })
    }

    /// The part of [`Self::join_memberships`] and [`Self::join_numbers`]
    /// they share: `make` gives the new record from the one it has now,
    /// which stays its own only if no other call changed it meanwhile.
    fn join_with(
        &self,
        make: impl FnOnce(Option<&Memberships>) -> Result<MembershipsRef>,
    ) -> Result<()> {
        self.join_at(None, make)
    }

    /// [`Self::join_with`], at `number` in the new number space if one is
    /// given, or the next free one.
    fn join_at(
        &self,
        number: Option<u32>,
        make: impl FnOnce(Option<&Memberships>) -> Result<MembershipsRef>,
    ) -> Result<()> {
        let unstarted = |state: &State| {
            state.phase == ProcessState::Created && !self.numbered.load(Ordering::Relaxed)
        };
        let old = {
            let state = self.state.lock();
            if !unstarted(&state) {
                return Err(error(Kernel::InvalidArgument));
            }
            state.memberships.clone()
        };
        let made = make(old.as_deref())?;
        let memberships = &made;
        let old_numbers = old.as_ref().and_then(|old| old.numbers.as_deref());
        // A space it is in already is not joined again (radix-process(2)).
        if let (Some(now), Some(new)) = (old_numbers, memberships.numbers.as_deref())
            && core::ptr::eq(now, new)
        {
            return Err(error(Kernel::InvalidArgument));
        }
        // The memory first, with no lock held; then the numbers with its
        // state locked, so that it cannot start meanwhile. In the spaces
        // the old one shares, its numbers stay.
        let room = match &memberships.numbers {
            Some(space) => Some((space, space.set_aside(old_numbers)?)),
            None => None,
        };
        let mut state = self.state.lock();
        let same = match (&state.memberships, &old) {
            (Some(now), Some(old)) => Arc::ptr_eq(now, old),
            (now, old) => now.is_none() && old.is_none(),
        };
        if !unstarted(&state) || !same {
            return Err(error(Kernel::InvalidArgument));
        }
        if let Some((space, room)) = room {
            let local = match number {
                Some(number) => space.claim_from(room, number, self.number, old_numbers)?,
                None => space.take_from(room, self.number, old_numbers)?,
            };
            self.local.store(local, Ordering::Release);
        }
        let replaced = state.memberships.replace(memberships.clone());
        drop(state);
        drop(replaced);
        // Its vDSO reads its new number space's clocks, if it was mapped
        // before it joined.
        match self.space() {
            Some(space) => super::vdso::set_offsets(&space, memberships.numbers.as_ref()),
            None => Ok(()),
        }
    }

    /// Whether the system cannot go on without it: Spark, whose end stops
    /// the kernel. As Linux's init, it takes only the signals it has a
    /// handler for (`posix::signal`).
    pub fn is_vital(&self) -> bool {
        self.on_exit.is_some()
    }

    /// Writes the parts of its checkpoint record it keeps itself: its
    /// name, its program's arguments, memory.jit and its I/O priority.
    /// `super::checkpoint` writes its numbers and its end from its state,
    /// and the rest from its POSIX state, its Linux side and its
    /// credentials.
    pub fn save(&self, writer: &mut Writer<'_>) {
        // Not in a record: its machine number, slots, memory, domain,
        // network and login, which the keeper restores it into; how far
        // it has gone (its state and the marks of its end, written from
        // `state`); what it has counted (CPU time, switches, bytes moved),
        // which starts again; what waits on it or watches it, which is
        // made again by those that wait; and what the POSIX layer and
        // the Linux side keep (`posix`, `linux`, the file size limit that
        // follows RLIMIT_FSIZE), written beside their state. A traced
        // process is refused before this, and record locks and semaphore
        // undo adjustments go with the files and System V objects.
        let ProcessObject {
            number: _,
            numbered: _,
            name,
            credentials: _,
            in_machine_map: _,
            cspace: _,
            keep: _,
            space: _,
            account: _,
            state: _,
            ending: _,
            exited: _,
            live_threads: _,
            on_exit: _,
            pending: _,
            made: _,
            grown: _,
            network: _,
            exited_ns: _,
            exited_ticks: _,
            exited_switches: _,
            split: _,
            started_ns: _,
            read_bytes: _,
            written_bytes: _,
            disk_read_bytes: _,
            disk_written_bytes: _,
            file_size_limit: _,
            io_priority: _,
            rescheduling: _,
            args,
            posix: _,
            child_events: _,
            child_notify: _,
            signal_events: _,
            signal_waiters: _,
            polled: _,
            stopped: _,
            posix_child: _,
            record_locks: _,
            sem_undo: _,
            trace: _,
            traced: _,
            jit,
            jit_refused,
            confinement,
            linux: _,
            local: _,
            login: _,
        } = self;
        writer.bytes(tags::process::NAME, name.lock().as_str().as_bytes());
        if let Some(args) = args.lock().as_ref() {
            writer.bytes(tags::process::ARGS, args);
        }
        let jit = [jit.load(Ordering::Acquire), jit_refused.load(Ordering::Acquire)];
        writer.words(tags::process::JIT, &jit.map(u64::from));
        let confinement = confinement.load(Ordering::Acquire);
        if confinement != Confinement::NONE.bits() {
            writer.u32(tags::process::CONFINEMENT, confinement);
        }
        let (class, level) = self.io_priority();
        writer.words(tags::process::IO_PRIORITY, &[u64::from(class), u64::from(level)]);
    }

    /// Takes the parts of a process record [`Self::save`] writes, which
    /// the record checked, as the calls that set them would: a name of
    /// UTF-8, an I/O class and level `set_io_priority` takes, and
    /// memory.jit only if the process has it, as only a holder of the jit
    /// capability gives it (radix-jit(2)'s `allow`): its keeper, before
    /// the restore.
    ///
    /// # Errors
    ///
    /// invalid_argument for a name or an I/O priority those refuse;
    /// not_permitted for memory.jit the process was not given.
    pub fn load(&self, record: &ProcessRecord<'_>) -> Result<()> {
        let name = core::str::from_utf8(record.name).map_err(|_| error(Kernel::InvalidArgument))?;
        let (class, level) = record.io_priority;
        if IoClass::from_raw(class).is_none() || level >= IO_LEVELS {
            return Err(error(Kernel::InvalidArgument));
        }
        if record.jit && !self.jit() {
            return Err(Kernel::NotPermitted.status(tags::process::JIT));
        }
        self.set_name(Name::new(name));
        if let Some(args) = record.args {
            self.set_args(args);
        }
        if record.jit_refused {
            self.refuse_jit();
        }
        self.set_io_priority(class, level);
        // Last, as what a confined process may do is less.
        self.tighten(record.confinement);
        Ok(())
    }

    /// Notes that it has taken a POSIX record lock.
    pub fn note_record_locks(&self) {
        self.record_locks.store(true, Ordering::Release);
    }

    /// Whether it may hold POSIX record locks.
    pub fn has_record_locks(&self) -> bool {
        self.record_locks.load(Ordering::Acquire)
    }

    /// Notes that it keeps System V semaphore undo adjustments, which
    /// [`crate::fs::shm::ipc::process_gone`] makes when it ends.
    pub fn note_sem_undo(&self) {
        self.sem_undo.store(true, Ordering::Release);
    }

    /// The next thread it starts has its number, as its first did: the
    /// thread that runs the program `exec` gave it (Phase 8).
    pub fn number_next_thread(&self) {
        self.numbered.store(false, Ordering::Relaxed);
    }

    /// The capability space its threads use.
    pub fn cspace(&self) -> SpaceId {
        self.cspace
    }

    /// Its hidden capability space.
    pub fn keep_space(&self) -> SpaceId {
        self.keep
    }

    /// Whether it is its domain's server (ADR 0953).
    pub fn is_server(&self) -> bool {
        self.domain().server() == self.number
    }

    /// The account the objects it makes are charged to.
    pub fn account(&self) -> &AccountRef {
        &self.account
    }

    /// The name it acts for (ADR 0214).
    pub fn identity(&self) -> Identity {
        self.credentials.lock().identity.clone()
    }

    /// The number of the user it acts for.
    pub fn user(&self) -> u32 {
        self.credentials.lock().identity.user
    }

    /// Its credentials as they are now: the name it acts for and its place
    /// in a user map, which a change replaces whole, so that the caller
    /// keeps these.
    pub fn credentials(&self) -> CredentialsRef {
        self.credentials.lock().clone()
    }

    /// Whether it has a place in a user map, which it keeps once it has
    /// started (ADR 0632).
    pub fn in_user_map(&self) -> bool {
        self.credentials.lock().inside.is_some()
    }

    /// Whether its credentials put it in a user map whose ids are the
    /// machine's, read without their lock: a change of the credentials may
    /// overtake it at once, as it may a copy of them.
    pub fn in_machine_map(&self) -> bool {
        // Relaxed: it is set under the credentials' lock, and a caller that
        // finds it set reads the credentials themselves under that lock.
        self.in_machine_map.load(Ordering::Relaxed)
    }

    /// Puts `new` in place of its credentials if they are still `old`, the
    /// ones `new` was made from; if another change came first, gives `new`
    /// back, for the caller to let go of with no lock held.
    pub fn replace_credentials(
        &self,
        old: &CredentialsRef,
        new: CredentialsRef,
    ) -> core::result::Result<(), CredentialsRef> {
        let mut held = self.credentials.lock();
        if !Arc::ptr_eq(&held, old) {
            return Err(new);
        }
        self.in_machine_map.store(of_machine_map(&new), Ordering::Relaxed);
        let before = core::mem::replace(&mut *held, new);
        drop(held);
        drop(before);
        Ok(())
    }

    /// Puts `new` in place of its credentials, whatever they are: `fork`
    /// gives a child its parent's, and `exec` the ones its program runs
    /// with.
    pub fn set_credentials(&self, new: CredentialsRef) {
        let mut held = self.credentials.lock();
        self.in_machine_map.store(of_machine_map(&new), Ordering::Relaxed);
        let before = core::mem::replace(&mut *held, new);
        drop(held);
        drop(before);
    }

    /// Has it act for `identity` if it has not started (radix-names(2)'s
    /// `name_process`), keeping its place in a user map; whether it had
    /// not.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub fn name_before_start(&self, identity: &Identity) -> Result<bool> {
        self.change_before_start(|now| Credentials::record(identity.clone(), now.inside.clone()))
    }

    /// Puts the credentials `make` makes of its own in their place if it
    /// has not started, made again if another change came first; whether
    /// it had not.
    ///
    /// # Errors
    ///
    /// What `make` fails with.
    pub fn change_before_start(
        &self,
        make: impl Fn(&Credentials) -> Result<CredentialsRef>,
    ) -> Result<bool> {
        loop {
            let now = self.credentials();
            let new = make(&now)?;
            // Its state's lock keeps it from starting meanwhile.
            let state = self.state.lock();
            if state.phase != ProcessState::Created {
                return Ok(false);
            }
            let replaced = self.replace_credentials(&now, new);
            drop(state);
            if replaced.is_ok() {
                return Ok(true);
            }
        }
    }

    /// Whether it has not started: made, with no thread of it run yet.
    pub fn not_started(&self) -> bool {
        self.state.lock().phase == ProcessState::Created
    }

    /// Its name.
    pub fn name(&self) -> Name {
        *self.name.lock()
    }

    /// Renames it.
    pub fn set_name(&self, name: Name) {
        *self.name.lock() = name;
    }

    /// Gives it `space` in place of its address space (`exec`), whose
    /// memory goes at once: the thread that called `exec` still holds the
    /// old space until it is reaped, but never runs in it again.
    pub fn set_space(&self, space: SpaceRef) {
        let old = self.space.lock().replace(space);
        if let Some(old) = old {
            old.empty();
        }
    }

    /// It is a POSIX child: it no longer ends with its maker.
    pub fn make_posix_child(&self) {
        self.posix_child.store(true, Ordering::Release);
    }

    /// Calls `f` with each of its threads, with its state locked: `f` may
    /// take a thread's signals and wake it, and nothing else.
    pub fn for_each_thread(&self, f: &mut dyn FnMut(&ThreadRef, &UserRef)) {
        let state = self.state.lock();
        for thread in &state.threads {
            if let Some(user) = thread.user() {
                f(thread, user);
            }
        }
    }

    /// Runs `f` on its threads, with their list locked: no thread starts
    /// or leaves the process meanwhile. A Linux thread's TSYNC (ADR 0623)
    /// checks and changes every thread's seccomp at once this way.
    pub fn with_threads(&self, f: &mut dyn FnMut(&[ThreadRef])) {
        f(&self.state.lock().threads);
    }

    /// How many of its threads have not exited, read without a lock: as
    /// of a moment ago.
    pub fn thread_count(&self) -> usize {
        self.live_threads.load(Ordering::Acquire)
    }

    /// What waiters for one of its threads to exit wait on.
    pub fn threads_key(&self) -> usize {
        self.key() + 4
    }

    /// The CPU time its threads have used, those that have exited too.
    pub fn cpu_ns(&self) -> u64 {
        let state = self.state.lock();
        let live: u64 = state.threads.iter().map(|thread| thread.runtime_ns()).sum();
        self.exited_ns.load(Ordering::Relaxed) + live
    }

    /// Its CPU time so far in user mode and in the kernel: its threads',
    /// live and exited, split as the timer's samples of them all share it,
    /// neither part ever less than it was ([`Split`]), as Linux splits a
    /// process's.
    pub fn cpu_times(&self) -> (u64, u64) {
        let state = self.state.lock();
        let mut runtime = self.exited_ns.load(Ordering::Relaxed);
        let mut user = self.exited_ticks[0].load(Ordering::Relaxed);
        let mut system = self.exited_ticks[1].load(Ordering::Relaxed);
        for thread in &state.threads {
            let (u, s) = thread.ticks();
            runtime += thread.runtime_ns();
            user += u;
            system += s;
        }
        self.split.lock().update(runtime, user, system)
    }

    /// The times its threads, live and exited, gave the CPU up to wait,
    /// and the times they were made to.
    pub fn switch_counts(&self) -> (u64, u64) {
        let state = self.state.lock();
        let mut voluntary = self.exited_switches[0].load(Ordering::Relaxed);
        let mut involuntary = self.exited_switches[1].load(Ordering::Relaxed);
        for thread in &state.threads {
            let (v, i) = thread.switch_counts();
            voluntary += v;
            involuntary += i;
        }
        (voluntary, involuntary)
    }

    /// When it was made, in nanoseconds since boot.
    pub fn started_ns(&self) -> u64 {
        self.started_ns
    }

    /// Counts `bytes` read by one of its threads.
    #[inline]
    pub fn note_read(&self, bytes: u64) {
        self.read_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Counts `bytes` written by one of its threads.
    #[inline]
    pub fn note_written(&self, bytes: u64) {
        self.written_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    /// RLIMIT_FSIZE's soft limit: the most a write may take a file to.
    #[inline]
    pub fn file_size_limit(&self) -> u64 {
        self.file_size_limit.load(Ordering::Relaxed)
    }

    /// Makes `limit` the soft limit [`ProcessObject::file_size_limit`]
    /// gives. Called with the POSIX state locked, as its limit changes.
    pub fn set_file_size_limit(&self, limit: u64) {
        self.file_size_limit.store(limit, Ordering::Relaxed);
    }

    /// The bytes its threads have read and written.
    pub fn io_bytes(&self) -> (u64, u64) {
        (self.read_bytes.load(Ordering::Relaxed), self.written_bytes.load(Ordering::Relaxed))
    }

    /// Counts `bytes` one of its threads read from a disk, or wrote
    /// (`written`) to one or left dirty in the page cache.
    #[inline]
    pub fn note_disk(&self, written: bool, bytes: u64) {
        let counter = if written { &self.disk_written_bytes } else { &self.disk_read_bytes };
        counter.fetch_add(bytes, Ordering::Relaxed);
    }

    /// The bytes its threads have read from disks and written to them.
    pub fn disk_bytes(&self) -> (u64, u64) {
        (
            self.disk_read_bytes.load(Ordering::Relaxed),
            self.disk_written_bytes.load(Ordering::Relaxed),
        )
    }

    /// Its I/O class and level as radix-process(2)'s `io_priority` sets
    /// them: the class's number and the level.
    pub fn io_priority(&self) -> (u32, u32) {
        let packed = self.io_priority.load(Ordering::Relaxed);
        (packed >> 8, packed & 0xff)
    }

    /// Sets its I/O class and level.
    pub fn set_io_priority(&self, class: u32, level: u32) {
        self.io_priority.store((class << 8) | (level & 0xff), Ordering::Relaxed);
    }

    /// Its login session (ADR 1121).
    pub fn login(&self) -> Login {
        Login::unpack(self.login.load(Ordering::Relaxed))
    }

    /// Puts it in login session `login` if it has not started and was not
    /// given a session of its own, which others may have joined since, and
    /// says whether it did. Its state's lock keeps it from starting
    /// meanwhile.
    pub fn set_login(&self, login: Login) -> bool {
        let state = self.state.lock();
        if state.phase != ProcessState::Created || self.login().number == self.number() {
            return false;
        }
        self.login.store(login.pack(), Ordering::Relaxed);
        drop(state);
        true
    }

    /// How it confined itself (ADR 1400).
    pub fn confinement(&self) -> Confinement {
        // Nothing sets bits that say no confinement.
        Confinement::from_bits(self.confinement.load(Ordering::Acquire))
            .unwrap_or(Confinement::new(false, false))
    }

    /// Adds `more` to how it is confined.
    pub fn tighten(&self, more: Confinement) {
        let mut was = self.confinement.load(Ordering::Acquire);
        loop {
            let old = Confinement::from_bits(was).unwrap_or(Confinement::new(false, false));
            match self.confinement.compare_exchange(
                was,
                old.and(more).bits(),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return,
                Err(now) => was = now,
            }
        }
    }

    /// Confines it for good (`confine`, ADR 1400), but for what the two
    /// flags keep.
    ///
    /// # Errors
    ///
    /// As [`SpaceObject::deny_new_code`]'s without `keep_code`, with
    /// nothing changed.
    pub fn confine(&self, keep_code: bool, keep_sockets: bool) -> Result<()> {
        if !keep_code && let Some(space) = self.space() {
            space.deny_new_code()?;
        }
        self.tighten(Confinement::new(keep_code, keep_sockets));
        Ok(())
    }

    /// Fails with not_permitted if it confined itself without `keep_code`,
    /// for a call that would make memory of its executable.
    pub fn check_makes_code(&self) -> Result<()> {
        if self.confinement().makes_code() { Ok(()) } else { Err(error(Kernel::NotPermitted)) }
    }

    /// Whether it has memory.jit (ADR 0624).
    #[inline]
    pub fn jit(&self) -> bool {
        self.jit.load(Ordering::Acquire)
    }

    /// Gives it memory.jit, which it keeps until it ends.
    pub fn allow_jit(&self) {
        self.jit.store(true, Ordering::Release);
    }

    /// Whether it was refused writable and executable memory for want of
    /// memory.jit.
    pub fn jit_refused(&self) -> bool {
        self.jit_refused.load(Ordering::Relaxed)
    }

    /// Notes that it asked for writable and executable memory without
    /// memory.jit, which the caller refuses; the first time, in the log.
    pub fn refuse_jit(&self) {
        if !self.jit_refused.swap(true, Ordering::Relaxed) {
            info!(
                "Jit: process {} asked for memory that is writable and executable, which it may \
                 not have without memory.jit",
                self.number()
            );
        }
    }

    /// Keeps `args`, the arguments its new program starts with, each
    /// ending with a NUL: the first ARGS_KEPT bytes. Without memory for
    /// them it keeps none.
    pub fn set_args(&self, args: &[u8]) {
        let kept = &args[..args.len().min(ARGS_KEPT)];
        let mut copy = Vec::new_in(kmalloc());
        let copy = radix_mm::bytes::extend(&mut copy, kept).ok().map(|()| copy);
        let old = core::mem::replace(&mut *self.args.lock(), copy);
        drop(old);
    }

    /// Keeps the arguments `parent`'s program started with, as a forked
    /// child's (`fork`), so that `/processes/<n>/cmdline` shows the same
    /// for both, as Linux's does. Without memory for them it keeps none.
    pub fn inherit_args(&self, parent: &ProcessObject) {
        let len = parent.args.lock().as_ref().map_or(0, Vec::len);
        if len == 0 {
            return;
        }
        let mut copy = Vec::new_in(kmalloc());
        if copy.try_reserve_exact(len).is_err() {
            return;
        }
        if let Some(args) = parent.args.lock().as_ref() {
            // Copied whole, not a byte at a time, and no more than the
            // room reserved above for as many as it had then, so this
            // never allocates with the lock held: it cannot fail.
            let _ = radix_mm::bytes::extend(&mut copy, &args[..len.min(args.len())]);
        }
        let old = self.args.lock().replace(copy);
        drop(old);
    }

    /// Writes the arguments its program started with to `out`, each
    /// ending with a NUL, as `/processes/<n>/cmdline` shows them.
    pub fn write_args(&self, out: &mut dyn FnMut(&[u8])) {
        if let Some(args) = self.args.lock().as_ref() {
            out(args);
        }
    }

    /// Asks every thread but `me` to stop (`exec`): each ends at its next
    /// return to user mode, or in the wait it is in.
    pub fn stop_other_threads(&self, me: &ThreadRef) {
        let state = self.state.lock();
        for thread in state.threads.iter().filter(|t| !ThreadRef::ptr_eq(t, me)) {
            thread.request_stop();
            sched::interrupt(thread);
        }
    }

    /// Grows its capability space to `slots` slots, charging the slots
    /// added to its account, and returns how many it has.
    pub fn grow(&self, slots: u32) -> Result<u32> {
        if !(MIN_SLOTS..=MAX_SLOTS).contains(&slots) {
            return Err(Kernel::InvalidArgument.status(0));
        }
        // Held throughout, so that two calls charge the slots once.
        let mut grown = self.grown.lock();
        let store = caps::store().map_err(cap_error)?;
        let now = store.slots(self.cspace).map_err(cap_error)?;
        if slots <= now {
            return Ok(now);
        }
        let charge = Account::charge(&self.account, u64::from(slots - now) * SLOT_BYTES as u64)?;
        let got = store.grow_space(self.cspace, slots).map_err(cap_error)?;
        match grown.as_mut() {
            Some(total) => total.absorb(charge),
            None => *grown = Some(charge),
        }
        Ok(got)
    }

    /// Writes its status as `/processes/<number>/status` shows it
    /// (radix-proc(5)): `key: value` lines.
    pub fn describe(&self, out: &mut dyn core::fmt::Write) -> core::fmt::Result {
        let name = *self.name.lock();
        let (phase, code, threads) = {
            let state = self.state.lock();
            (state.phase, state.code, state.threads.len())
        };
        writeln!(out, "number: {}", self.number)?;
        out.write_str("name: ")?;
        crate::fs::procfs::write_escaped_str(out, name.as_str(), crate::fs::procfs::LINE_SPECIAL)?;
        out.write_char('\n')?;
        writeln!(out, "state: {}", phase.name())?;
        if phase == ProcessState::Exited {
            writeln!(out, "code: {code:#x}")?;
        }
        writeln!(out, "threads: {threads}")?;
        if let Some(space) = self.space() {
            writeln!(out, "anonymous_memory: {} pages", space.anon_pages())?;
            writeln!(out, "page_tables: {} pages", space.page_tables())?;
        }
        out.write_str("domain: ")?;
        self.account.domain().write_path(out)?;
        out.write_str("\ndomain_id: ")?;
        self.account.domain().write_identity(out)?;
        out.write_char('\n')?;
        writeln!(out, "kernel_memory: {} bytes", self.account.bytes())
    }

    /// Records `process` as made for it, forgetting those that have gone.
    /// Fails with `gone` once it has ended.
    fn made_one(&self, process: &ProcessRef) -> Result<()> {
        let mut made = self.made.lock();
        let list = made.as_mut().ok_or(error(Kernel::Gone))?;
        // Only the record of one that has gone is let go of here: never the
        // last reference to a process, whose end may need to sleep.
        list.retain(|made| made.strong_count() > 0);
        list.try_reserve(1).map_err(|_| error(Kernel::NoMemory))?;
        // Room was reserved above.
        let _ = list.push_within_capacity(Arc::downgrade(process));
        Ok(())
    }

    /// Its address space, unless it has ended.
    pub fn space(&self) -> Option<SpaceRef> {
        self.space.lock().clone()
    }

    /// Whether it has begun to end (or has ended), read without a lock: as
    /// [`ProcessObject::state`] says, as of a moment ago.
    pub fn is_ending(&self) -> bool {
        self.ending.load(Ordering::Acquire)
    }

    /// Whether it has exited, read without a lock.
    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire) != 0
    }

    /// Whether its parent has waited for it, or it never had one to: a
    /// process file for it is hung up.
    pub fn is_reaped(&self) -> bool {
        self.exited.load(Ordering::Acquire) & REAPED != 0
    }

    /// Its parent has waited for it: the process files for it are hung up.
    pub fn reaped(&self) {
        self.exited.fetch_or(REAPED, Ordering::SeqCst);
        self.polled.changed();
    }

    /// Where it is in its life, and its exit code once it has exited.
    pub fn state(&self) -> (ProcessState, Option<u64>) {
        let state = self.state.lock();
        (state.phase, (state.phase == ProcessState::Exited).then_some(state.code))
    }

    /// What waiters for its end wait on.
    pub fn key(&self) -> usize {
        core::ptr::from_ref::<ProcessObject>(self) as usize
    }

    /// Waits until it has exited, or the kernel's clock reaches
    /// `deadline_ns`. Returns whether it exited.
    pub fn wait_until(&self, deadline_ns: u64) -> bool {
        wait::wait_until_or_timeout(self.key(), "process", deadline_ns, || {
            self.exited.load(Ordering::Acquire) != 0
        })
    }

    /// Starts a thread as `start` says, on CPU `cpu` only if there is
    /// one, with `mask` as its signal mask, and puts its capability in
    /// slot `to` of the process's capability space (nowhere with
    /// NO_SLOT). `prepare` sees the thread before it may run.
    pub fn start(
        process: &ProcessRef,
        start: Start,
        to: u32,
        cpu: Option<usize>,
        replacing: Option<&ThreadRef>,
        mask: u64,
        prepare: &mut dyn FnMut(&ThreadRef) -> Result<()>,
    ) -> Result<ThreadRef> {
        if let Start::Fresh([entry, stack, _]) = start
            && (entry >= USER_TOP || stack > USER_TOP)
        {
            return Err(Kernel::InvalidArgument.status(0));
        }
        if !matches!(process.state.lock().phase, ProcessState::Created | ProcessState::Running) {
            return Err(error(Kernel::Gone));
        }
        let space = process.space().ok_or(error(Kernel::Gone))?;
        // A process restored as confined, and a child of one that confined
        // itself while it forked, whose memory was mapped before.
        if !process.confinement().makes_code() && !space.denies_new_code() {
            space.deny_new_code()?;
        }
        let signals = ThreadSignals::new(mask).ok_or(error(Kernel::NoMemory))?;
        let scheduling = posix::priority::inherited();
        let policy = scheduling.policy();
        let user = UserThread {
            cspace: process.cspace,
            space,
            start,
            ready: AtomicBool::new(false),
            ipc: SpinLock::new(ipc::IpcState::Idle),
            reply: SpinLock::new(None),
            window: AtomicU64::new(default_window()),
            process: process.clone(),
            signals: SpinLock::new(signals),
            futex_bucket: AtomicUsize::new(0),
            poll_changed: AtomicBool::new(false),
            scheduling: Mutex::new(scheduling),
            stock: super::account::Stock::new(),
            linux: super::linux::LinuxThread::new(),
            local: AtomicU32::new(0),
        };
        let user: UserRef =
            Arc::try_new_in(user, kmalloc()).map_err(|_| error(Kernel::NoMemory))?;
        // Made as one that might become its domain's server, it runs as
        // one that did not (`create_in`).
        if process.account.serves() && !process.is_server() {
            process.account.set_serves(false);
        }
        // Held until it is set up, so that no CPU switches to it before
        // its thread pointer and extended state are in its context.
        let mut options = Options::new()
            .domain(process.account.domain().clone())
            .user(user.clone())
            .policy(policy)
            .stack_pages(sched::USER_STACK_PAGES)
            .held();
        if let Some(cpu) = cpu {
            options = options.pinned(cpu);
        } else if let Some(maker) = sched::current().filter(|maker| maker.user().is_some()) {
            // A program's thread makes threads that ask for the CPUs it
            // asked for (`sched_setaffinity`), through `fork`, `exec` and
            // `start`, narrowed to their own domain's (ADR 0942).
            options = options.inherit_affinity(maker.requested_cpus());
        }
        // Its machine number: the process's, for the first thread and the
        // one `exec` starts, or a new one, which in a number space is taken
        // here, so that its numbers there are given before it can run.
        // A restored thread has the number its record gives: the
        // process's for the thread that leads it, or that number claimed.
        let numbers = process.numbers();
        let mut given = None;
        // Whether this thread took the process's own number from those
        // started after it, which a spawn that fails gives back.
        let mut took_own = false;
        let restored = match start {
            Start::Restored(.., local) => Some(local),
            Start::Fresh(..) | Start::Registers(..) => None,
        };
        if let Some(local) = restored {
            let space = numbers.as_ref().ok_or(error(Kernel::InvalidArgument))?;
            if u64::from(local) == process.local_number() {
                if process.numbered.swap(true, Ordering::Relaxed) {
                    return Err(process.restored_leader_refusal());
                }
                took_own = true;
                options = options.number(process.number);
            } else {
                let machine = sched::take_number();
                space.set_aside(None)?.claim(local, machine, false, false)?;
                options = options.number(machine);
                given = Some(machine);
                // A process whose leading thread ended before the
                // checkpoint is restored without it, and no thread started
                // after has the process's number, as on Linux.
                took_own = !process.numbered.swap(true, Ordering::Relaxed);
            }
            user.local.store(local, Ordering::Release);
        } else if !process.numbered.swap(true, Ordering::Relaxed) {
            took_own = true;
            options = options.number(process.number);
            user.local.store(process.local.load(Ordering::Acquire), Ordering::Release);
        } else if let Some(space) = &numbers {
            let machine = sched::take_number();
            user.local.store(space.give(machine, false)?, Ordering::Release);
            options = options.number(machine);
            given = Some(machine);
        }
        if let Some(old) = replacing {
            options = options.replacing(old.clone());
        }
        let name = *process.name.lock();
        let thread = sched::spawn(name.as_str(), thread_main, 0, options).map_err(|err| {
            // Never made: its numbers go now.
            if let (Some(space), Some(machine)) = (&numbers, given) {
                space.release(machine);
            }
            if took_own {
                process.numbered.store(false, Ordering::Relaxed);
            }
            match err {
                SpawnError::Stopping => error(Kernel::Gone),
                SpawnError::TooManyThreads => error(Kernel::TooManyThreads),
                SpawnError::NoCpu | SpawnError::InvalidPolicy => Kernel::InvalidArgument.status(0),
                _ => error(Kernel::NoMemory),
            }
        })?;
        // From here on the thread is the process's: on a failure it is let
        // go to stop at once.
        let fail = |err| {
            thread.request_stop();
            set_ready(&user);
            sched::release(&thread);
            err
        };
        prepare(&thread).map_err(fail)?;
        // What waits for the first thread of the program the process has
        // just begun to run.
        let restores = restored.is_some();
        let exec_filter = super::linux::prepare_start(process, restores);
        if to != NO_SLOT {
            install(
                SlotRef::new(process.cspace, to),
                ObjectKind::Thread,
                Object::Thread(thread.clone()),
            )
            .map_err(fail)?;
        }
        let joins = {
            let mut state = process.state.lock();
            if !matches!(state.phase, ProcessState::Created | ProcessState::Running) {
                drop(state);
                return Err(fail(error(Kernel::Gone)));
            }
            if state.threads.try_reserve(1).is_err() {
                drop(state);
                return Err(fail(error(Kernel::NoMemory)));
            }
            let joins = !state.threads.is_empty();
            // A program's thread passes its seccomp on to the thread it
            // starts, as `clone`, `fork` and `execve` keep it on Linux:
            // under this lock, which a TSYNC holds too, so that the new
            // thread gets the chain the TSYNC gives or is in the list it
            // gives it to (ADR 0623).
            // A restored thread has its record's, which `prepare` gave it,
            // and nothing of the keeper that starts it.
            if let Some(starter) = sched::current().and_then(|me| me.user().cloned())
                && restored.is_none()
            {
                user.linux.seccomp.inherit(&starter.linux.seccomp);
            }
            super::linux::deny_in_user_map(process, &user.linux.seccomp);
            if let Some(filter) = &exec_filter {
                filter.install(&user.linux.seccomp);
            }
            // Room was reserved above. The thread that called `exec` leaves
            // in the same hold of the lock: it only ends from here on, on
            // its own CPU, while the new program may run already, which
            // must find itself the one thread that Linux's `exec` leaves.
            let _ = state.threads.push_within_capacity(thread.clone());
            if let Some(old) = replacing {
                let _ = process.take_thread(&mut state, old);
            }
            process.live_threads.store(state.threads.len(), Ordering::Release);
            state.phase = ProcessState::Running;
            joins
        };
        // A thread that was alone in the process may be in a call that
        // borrowed a file without counting a reference, from a slot only
        // it could empty (ADR 0414): one started from outside the process
        // runs once that call has counted it or ended. One of its own
        // threads starting another is not in such a call.
        let from_inside = sched::current()
            .and_then(|me| me.user().map(|starter| Arc::ptr_eq(&starter.process, process)))
            .unwrap_or(false);
        if joins && !from_inside {
            sched::rcu::synchronize();
        }
        set_ready(&user);
        sched::release(&thread);
        Ok(thread)
    }

    /// Why the thread that leads it, restored at its own number, cannot
    /// be started now: occupied if one has its number already, and
    /// invalid_argument, detail the record's number, if another thread was
    /// restored first, which made the process one whose leader had ended.
    #[cold]
    fn restored_leader_refusal(&self) -> radix_abi::Status {
        let mut led = false;
        self.with_threads(&mut |threads| led = threads.iter().any(|t| t.id() == self.number));
        if led {
            error(Kernel::Occupied)
        } else {
            Kernel::InvalidArgument.status(tags::thread::NUMBER)
        }
    }

    /// Ends it with exit code `code`, unless it is ending already, as
    /// `process.exit` does: its threads are asked to stop, and it is
    /// finished now if none is left to.
    pub fn exit(&self, code: u64) {
        if self.end(code) {
            self.finish(false, None);
        }
    }

    /// Ends it with exit code `code`, unless it is ending already: its
    /// threads are asked to stop. Returns whether the caller is to finish
    /// it ([`ProcessObject::finish`]), because no thread is left to.
    fn end(&self, code: u64) -> bool {
        let mut state = self.state.lock();
        if matches!(state.phase, ProcessState::Created | ProcessState::Running) {
            state.phase = ProcessState::Ending;
            self.ending.store(true, Ordering::Release);
            state.code = code;
            for thread in &state.threads {
                thread.request_stop();
                sched::interrupt(thread);
            }
        }
        Self::take_finish(&mut state)
    }

    /// Whether the caller is to finish it: it is ending, with no thread
    /// left, and nobody else has taken that on.
    fn take_finish(state: &mut State) -> bool {
        let finish =
            state.phase == ProcessState::Ending && state.threads.is_empty() && !state.finishing;
        if finish {
            state.finishing = true;
        }
        finish
    }

    /// Takes `thread` out of its threads, whose list `state` is, and keeps
    /// the thread's times so far as the process's, in one hold of the
    /// state's lock, so that a sum of them all never misses them. `None` if
    /// it is not in the list. The caller stores how many are left.
    fn take_thread(&self, state: &mut State, thread: &ThreadRef) -> Option<ThreadRef> {
        let index = state.threads.iter().position(|t| ThreadRef::ptr_eq(t, thread))?;
        let gone = state.threads.swap_remove(index);
        self.exited_ns.fetch_add(gone.runtime_ns(), Ordering::Relaxed);
        let (user, system) = gone.ticks();
        self.exited_ticks[0].fetch_add(user, Ordering::Relaxed);
        self.exited_ticks[1].fetch_add(system, Ordering::Relaxed);
        let (voluntary, involuntary) = gone.switch_counts();
        self.exited_switches[0].fetch_add(voluntary, Ordering::Relaxed);
        self.exited_switches[1].fetch_add(involuntary, Ordering::Relaxed);
        Some(gone)
    }

    /// Thread `me` of the process has ended, with exit status `status`.
    /// The last thread to go ends the process with its status, and a
    /// fault ends it at once; the last thread of an ending process then
    /// finishes it. Called on the thread itself, which may sleep.
    pub fn thread_exited(&self, me: &ThreadRef, status: u64, how: Ending) {
        // A thread after the first lets its numbers go; the process's own
        // stay while it is held (ADR 0631).
        if me.id() != self.number
            && let Some(space) = self.numbers()
        {
            space.release(me.id());
        }
        let (finish, gone) = {
            let mut state = self.state.lock();
            let Some(gone) = self.take_thread(&mut state, me) else {
                // It was never added, as its start failed, or `exec` gave
                // its place to the new program's thread.
                return;
            };
            self.live_threads.store(state.threads.len(), Ordering::Release);
            let running = state.phase == ProcessState::Running;
            if running && how == Ending::Fault {
                state.phase = ProcessState::Ending;
                self.ending.store(true, Ordering::Release);
                state.code = EXIT_FAULT;
                for thread in &state.threads {
                    thread.request_stop();
                    sched::interrupt(thread);
                }
            } else if running && state.threads.is_empty() {
                state.phase = ProcessState::Ending;
                self.ending.store(true, Ordering::Release);
                state.code = status;
            }
            (Self::take_finish(&mut state), gone)
        };
        drop(gone);
        wait::wake_all(self.threads_key());
        if finish {
            self.finish(false, Some(me));
        } else {
            sched::leave_domain(me);
        }
    }

    /// Finishes ending it: ends the processes made for it, empties both
    /// its capability spaces, lets go of its address space, and tells
    /// whoever asked. `pending` says [`finish_pending`] is the caller,
    /// which finishes what this releases and has the parent told
    /// afterwards. `last` is its last thread, ending, if that is the
    /// caller.
    fn finish(&self, pending: bool, last: Option<&ThreadRef>) {
        if self.has_record_locks() {
            crate::fs::locks::process_gone(self.number, None);
        }
        if self.sem_undo.load(Ordering::Acquire) {
            crate::fs::shm::ipc::process_gone(self.number);
        }
        // Filters no thread ever took go with it.
        self.linux.forget_filters();
        // The processes made for it end too. Those with no thread left are
        // finished through the pending list, as released ones are, so that
        // a long line of processes made for each other is finished one
        // after another and never in a deepening recursion: the store's
        // next change finishes them (here `caps::destroy_space` below, or
        // the rest of `finish_pending`'s loop).
        let made = self.made.lock().take();
        let made_here = made.iter().flatten().filter_map(Weak::upgrade);
        // A POSIX child is its parent's to wait for instead.
        for process in made_here.filter(|p| !p.posix_child.load(Ordering::Acquire)) {
            if process.end(EXIT_STOPPED) {
                push_pending(process);
            }
        }
        drop(made);
        if pending {
            // Without `caps::destroy_space`'s own finishing of what it
            // releases, which would recurse: `finish_pending`'s loop
            // finishes it.
            if let Ok(store) = caps::store() {
                let _ = store.destroy_space(self.cspace, &mut caps::release);
                let _ = store.destroy_space(self.keep, &mut caps::release);
            }
        } else {
            let _ = caps::destroy_space(self.cspace);
            let _ = caps::destroy_space(self.keep);
        }
        // Its memory goes now, before its parent hears of the end. Its
        // threads' own references keep the empty space while they finish
        // leaving it.
        let space = self.space.lock().take();
        if let Some(space) = space {
            space.empty();
        }
        // Its last thread leaves its domain before anyone hears of the end,
        // as on Linux a task leaves its cgroup after its memory has gone
        // and before its parent is told: a supervisor that counts what is
        // left in the domain then finds the thread gone.
        if let Some(last) = last {
            sched::leave_domain(last);
        }
        // As its domain's server, if it was (ADR 0953): the domain may
        // have another, as Hull starts linuxd again.
        self.account.domain().end_server(self.number);
        let (code, notify) = {
            let mut state = self.state.lock();
            state.phase = ProcessState::Exited;
            self.exited.fetch_or(EXITED, Ordering::Release);
            (state.code, state.notify.take())
        };
        if let Some((notification, badge)) = notify {
            notification.notify(badge);
        }
        // A POSIX process's parent hears how it ended from `wait`.
        if code != 0 && !self.posix.lock().in_tree {
            let name = *self.name.lock();
            info!("User: process {} ({name}) exited with code {code:#x}", self.number);
        }
        wait::wake_all(self.key());
        self.polled.changed();
        if let Some(on_exit) = self.on_exit {
            on_exit(self, code);
        }
        // `finish_pending`'s caller has its parent told afterwards
        // ([`report_finished`]).
        if !pending {
            posix::exited(self);
        }
    }
}

/// The store released a process: its last capability is gone, so it
/// ends, with `EXIT_STOPPED` unless it was ending already. Called with
/// the store's locks held: if it is to be finished now, [`finish_pending`]
/// does that once they have gone.
pub fn released(process: ProcessRef) {
    if process.end(EXIT_STOPPED) {
        push_pending(process);
    }
}

/// Puts `process`, which has ended with no thread left, on the list of
/// those [`finish_pending`] finishes.
fn push_pending(process: ProcessRef) {
    let mut first = PENDING.lock();
    *process.pending.lock() = first.take();
    *first = Some(process);
    ANY_PENDING.store(true, Ordering::Release);
    caps::queued();
}

/// Finishes the processes the store released: `caps::finish` calls it
/// after every change, once the store's locks have gone. Finishing one
/// may release more, which are finished too, in this same loop.
pub fn finish_pending() {
    if !ANY_PENDING.load(Ordering::Acquire) {
        return;
    }
    loop {
        let next = {
            let mut first = PENDING.lock();
            let next = first.take();
            match &next {
                Some(process) => *first = process.pending.lock().take(),
                None => ANY_PENDING.store(false, Ordering::Release),
            }
            next
        };
        match next {
            Some(process) => {
                process.finish(true, None);
                push_finished(process);
            }
            None => return,
        }
    }
}

/// The first of the processes [`finish_pending`] finished, whose parents
/// are still to hear of it, linked through their `pending`.
static FINISHED: SpinLock<Option<ProcessRef>> = SpinLock::new(None);
/// Whether any process waits in [`FINISHED`].
static ANY_FINISHED: AtomicBool = AtomicBool::new(false);

/// Puts `process`, which [`finish_pending`] finished, on the list
/// [`report_finished`] reports.
fn push_finished(process: ProcessRef) {
    let mut first = FINISHED.lock();
    *process.pending.lock() = first.take();
    *first = Some(process);
    ANY_FINISHED.store(true, Ordering::Release);
    caps::queued();
}

/// Tells the parents of the processes [`finish_pending`] finished
/// (`posix::exited`). Called by `caps::finish`, after the rest.
pub fn report_finished() {
    if !ANY_FINISHED.load(Ordering::Acquire) {
        return;
    }
    let mut list = {
        let mut first = FINISHED.lock();
        ANY_FINISHED.store(false, Ordering::Release);
        first.take()
    };
    // One after another, never recursively.
    while let Some(process) = list {
        list = process.pending.lock().take();
        posix::exited(&process);
    }
}

/// Makes an object of `kind` with its original capability in `at`, and
/// what it costs charged with `charge`.
pub fn install_charged(
    at: SlotRef,
    kind: ObjectKind,
    object: Object,
    charge: Option<Charge>,
) -> Result<()> {
    let mut object = Some(object);
    objects::create(at, kind, kind.rights(), &mut object, charge).map(|_| ())
}

/// Makes an object of `kind` with its original capability in `at`.
pub fn install(at: SlotRef, kind: ObjectKind, object: Object) -> Result<()> {
    install_charged(at, kind, object, None)
}

/// The process a method of the process interface acts on, `found` with a
/// capability that has `needs`.
fn target<'a>(user: &'a UserRef, found: &'a Found, needs: Rights) -> Result<&'a ProcessRef> {
    found.cap.check(ObjectKind::Process, needs).map_err(cap_error)?;
    match &found.object {
        Some(Object::Process(target)) => Ok(target),
        // Its own process, which the lookup did not take again.
        None if found.held => Ok(&user.process),
        _ => Err(error(Kernel::Gone)),
    }
}

/// The process interface, on the process `found` in slot `slot`, kept
/// out of line, as [`super::methods::call`] says.
#[inline(never)]
/// The caller's own process, if `found` is a capability to it with the
/// rights `needs`, as the process methods that act on their caller check
/// it: for the Linux table (ADR 0610), which does such a method's work
/// with its records in the kernel's memory.
pub(super) fn own_process<'a>(
    user: &'a UserRef,
    found: &Found,
    needs: Rights,
) -> Result<&'a ProcessRef> {
    found.cap.check(ObjectKind::Process, needs).map_err(cap_error)?;
    let own = match &found.object {
        Some(Object::Process(target)) => ProcessRef::ptr_eq(target, &user.process),
        None => found.held,
        _ => false,
    };
    if !own {
        return Err(error(Kernel::InvalidArgument));
    }
    Ok(&user.process)
}

pub fn method(
    user: &UserRef,
    slot: u32,
    found: &Found,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let reads = label == process::INFO || label == process::IDENTITY;
    let target = target(user, found, if reads { Rights::READ } else { Rights::CONTROL })?;
    let confinement = user.process.confinement();
    if confinement.confined()
        && !(confinement.allows(label) && ProcessRef::ptr_eq(target, &user.process))
    {
        return Err(error(Kernel::NotPermitted));
    }
    let at = |slot| SlotRef::new(user.cspace, slot);
    match label {
        process::CREATE => {
            let a = process::CreateArgs::decode(args)?;
            create_for(target, a.kind, a.size, at(a.to))?;
            answer(label, 0, [0; 8])
        }
        process::SET_NAME => {
            let a = process::SetNameArgs::decode(args)?;
            if a.name.len > NAME_MAX {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let len = a.name.len as usize;
            let mut bytes = [0u8; NAME_MAX as usize];
            if !radix_ipc::range::user_bytes(a.name.address, a.name.len)
                || !Arch::copy_from_user(&mut bytes[..len], a.name.address)
            {
                return Err(error(Kernel::BadAddress));
            }
            let name = core::str::from_utf8(&bytes[..len])
                .map_err(|_| Kernel::InvalidArgument.status(0))?;
            *target.name.lock() = Name::new(name);
            answer(label, 0, [0; 8])
        }
        process::ADDRESS_SPACE => {
            let a = process::AddressSpaceArgs::decode(args)?;
            let how =
                Derivation { rights: ObjectKind::AddressSpace.rights(), badge: None, range: None };
            caps::derive(SlotRef::new(target.keep, 0), at(a.to), how).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        process::GIVE => {
            let a = process::GiveArgs::decode(args)?;
            let to = SlotRef::new(target.cspace, a.to);
            caps::move_cap(at(a.from), to).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        process::SHARE => {
            let a = process::ShareArgs::decode(args)?;
            let how = Derivation {
                rights: super::memory::cap_rights(a.rights),
                badge: (a.badge != 0).then_some(a.badge),
                range: None,
            };
            let to = SlotRef::new(target.cspace, a.to);
            caps::derive(at(a.from), to, how).map_err(cap_error)?;
            answer(label, 0, [0; 8])
        }
        process::KEEP => {
            let a = process::KeepArgs::decode(args)?;
            // A program may put the capability to itself away, which it
            // could not hand to anyone. Another one that a thread puts in
            // that slot meanwhile goes to nobody either.
            let is_own = a.from == slot && ProcessRef::ptr_eq(target, &user.process);
            keep(target, at(a.from), is_own)?;
            answer(label, 0, [0; 8])
        }
        process::START => {
            let a = process::StartArgs::decode(args)?;
            // A thread of the caller's own process starts with its mask.
            let mask = if ProcessRef::ptr_eq(target, &user.process) {
                user.signals.lock().mask
            } else {
                0
            };
            let thread = ProcessObject::start(
                target,
                Start::Fresh([a.entry, a.stack, a.argument]),
                a.to,
                None,
                None,
                mask,
                &mut |_| Ok(()),
            )?;
            let results = process::StartResults { thread: thread.id() };
            answer(label, process::StartResults::WORDS, results.encode())
        }
        process::EXIT => {
            let a = process::ExitArgs::decode(args)?;
            target.exit(a.code);
            if ProcessRef::ptr_eq(target, &user.process) {
                return Ok(Answer::Exit(a.code));
            }
            answer(label, 0, [0; 8])
        }
        process::NOTIFY_EXIT => {
            let a = process::NotifyExitArgs::decode(args)?;
            let (cap, notification) =
                objects::notification(user.cspace, a.notification, Rights::SEND)?;
            let badge = cap.badge();
            let now = {
                let mut state = target.state.lock();
                if state.phase == ProcessState::Exited {
                    true
                } else {
                    state.notify = Some((notification.clone(), badge));
                    false
                }
            };
            if now {
                notification.notify(badge);
            }
            answer(label, 0, [0; 8])
        }
        process::INFO => {
            process::InfoArgs::decode(args)?;
            let state = target.state.lock();
            let results = process::InfoResults {
                state: state.phase,
                code: if state.phase == ProcessState::Exited { state.code } else { 0 },
                number: target.number,
                threads: state.threads.len() as u32,
            };
            drop(state);
            answer(label, process::InfoResults::WORDS, results.encode())
        }
        process::IDENTITY => {
            let a = process::IdentityArgs::decode(args)?;
            let identity = target.identity();
            let groups = identity.groups();
            let fit = groups.len().min(a.groups.len as usize / 4);
            let mut bytes = [0u8; radix_abi::names::GROUPS_MAX as usize * 4];
            for (n, group) in groups[..fit].iter().enumerate() {
                bytes[n * 4..n * 4 + 4].copy_from_slice(&group.to_le_bytes());
            }
            if fit > 0
                && (!radix_ipc::range::user_bytes(a.groups.address, fit as u64 * 4)
                    || !Arch::copy_to_user(a.groups.address, &bytes[..fit * 4]))
            {
                return Err(error(Kernel::BadAddress));
            }
            let results = process::IdentityResults {
                user: identity.user,
                group: identity.group,
                count: groups.len() as u32,
            };
            answer(label, process::IdentityResults::WORDS, results.encode())
        }
        process::SET_CREDENTIALS => super::users::set_credentials(user, label, args),
        process::JOIN if ProcessRef::ptr_eq(target, &user.process) => {
            super::memberships::join(user, label, args)
        }
        process::EXEC_FILTER if ProcessRef::ptr_eq(target, &user.process) => {
            Ok(super::linux::exec_filter(user, label, args)?)
        }
        process::MAKE_USER_MAP => super::users::make_user_map(user, label, args),
        process::USER_MAP_PENDING if ProcessRef::ptr_eq(target, &user.process) => {
            super::users::user_map_pending(user, label, args)
        }
        process::NAMESPACE_OF if ProcessRef::ptr_eq(target, &user.process) => {
            super::memberships::namespace_of(user, label, args)
        }
        process::NEW_LOGIN if ProcessRef::ptr_eq(target, &user.process) => {
            super::logins::new_login(user, label, args)
        }
        process::JOIN_LOGIN if ProcessRef::ptr_eq(target, &user.process) => {
            super::logins::join_login(user, label, args)
        }
        process::SIGNAL_LOGIN if ProcessRef::ptr_eq(target, &user.process) => {
            super::logins::signal_login(user, label, args)
        }
        process::START_BESIDE if ProcessRef::ptr_eq(target, &user.process) => {
            super::logins::start_beside(user, label, args)
        }
        process::TRACE_NEW if ProcessRef::ptr_eq(target, &user.process) => {
            let a = process::TraceNewArgs::decode(args)?;
            let made = super::logins::process_in(user, a.process)?;
            crate::fs::trace::start_new(user, &made, a.flags, a.to)?;
            answer(label, 0, [0; 8])
        }
        process::SAVE => super::checkpoint::save(target, label, args),
        process::SAVE_THREAD => super::checkpoint::save_thread(target, label, args),
        // A record gives a process any credentials within its bounding set,
        // and its threads no `no_new_privs`: a container's keeper's to give,
        // which is in no user map, and not a process's in one.
        process::RESTORE | process::RESTORE_THREAD if user.process.in_user_map() => {
            Err(error(Kernel::NotPermitted))
        }
        process::RESTORE => super::checkpoint::restore(user, target, label, args),
        process::RESTORE_THREAD => super::checkpoint::restore_thread(target, label, args),
        process::DESCRIBE => super::checkpoint::describe(user, target, label, args),
        process::COPY_OUT => super::checkpoint::copy_out(user, target, label, args),
        process::SLOTS_USED if !ProcessRef::ptr_eq(target, &user.process) => {
            super::checkpoint::slots_used(found, target, label, args)
        }
        _ if label >= process::FORK => posix::method(user, slot, target, label, args),
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// `poll` on the process `found`, which [`super::methods::call`] sends
/// here straight from the capability call: the most frequent of a POSIX
/// program's calls on its own process skips [`method`]'s match and
/// [`posix::method`]'s, and their frames (ADR 0804). It checks what both
/// do.
#[inline(never)]
pub fn poll(user: &UserRef, found: &Found, args: &[u64; 8]) -> Result<Answer> {
    posix::poll_method(user, target(user, found, Rights::CONTROL)?, args)
}

/// `process.create`: makes an object of `kind` charged to `target`, with
/// its capability in `to`.
fn create_for(target: &ProcessRef, kind: AbiKind, size: u32, to: SlotRef) -> Result<()> {
    if !matches!(target.state.lock().phase, ProcessState::Created | ProcessState::Running) {
        return Err(error(Kernel::Gone));
    }
    match kind {
        AbiKind::Process => {
            if !(MIN_SLOTS..=MAX_SLOTS).contains(&size) {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let charge = Account::charge(&target.account, bytes_of(size))?;
            let account =
                Account::new(target.account.domain().clone()).ok_or(error(Kernel::NoMemory))?;
            create(Some(to), "process", size, account, Some(charge), Some(&**target), None)
                .map(|_| ())
        }
        AbiKind::Endpoint => {
            if size != 0 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let charge = Account::charge(&target.account, size_of::<Endpoint>() as u64)?;
            let endpoint = Endpoint::new().ok_or(error(Kernel::NoMemory))?;
            install_charged(to, ObjectKind::Endpoint, Object::Endpoint(endpoint), Some(charge))
        }
        AbiKind::Notification => {
            if size != 0 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let charge = Account::charge(&target.account, size_of::<Notification>() as u64)?;
            let notification = Notification::new().ok_or(error(Kernel::NoMemory))?;
            let object = Object::Notification(notification);
            install_charged(to, ObjectKind::Notification, object, Some(charge))
        }
        AbiKind::EventQueue => {
            if size != 0 {
                return Err(Kernel::InvalidArgument.status(1));
            }
            let charge = Account::charge(&target.account, size_of::<EventQueue>() as u64)?;
            let queue = EventQueue::new().ok_or(error(Kernel::NoMemory))?;
            install_charged(to, ObjectKind::EventQueue, Object::EventQueue(queue), Some(charge))
        }
        _ => Err(Kernel::InvalidArgument.status(0)),
    }
}

/// radix-resource-domain(2)'s `create_process`: makes a process with
/// `slots` slots in `domain` for `maker`, the caller's process, with its
/// capability in `to`. The process itself is charged to `domain`, as
/// everything it makes is.
pub fn create_in(maker: &ProcessRef, domain: DomainRef, slots: u32, to: SlotRef) -> Result<()> {
    if !matches!(maker.state.lock().phase, ProcessState::Created | ProcessState::Running) {
        return Err(error(Kernel::Gone));
    }
    if !(MIN_SLOTS..=MAX_SLOTS).contains(&slots) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    // The process may be the domain's server to be, made because the last
    // one ended, in a domain whose others have used all its limit: it
    // charges as the server until it runs.
    let serves = domain.server() == 0;
    let account = Account::new(domain).ok_or(error(Kernel::NoMemory))?;
    account.set_serves(serves);
    let charge = Account::charge(&account, bytes_of(slots))?;
    create(Some(to), "process", slots, account, Some(charge), Some(&**maker), None).map(|_| ())
}

/// `process.keep`: moves the capability in `from` to the first free slot
/// among `target`'s kept ones, with both spaces locked, so that two keeps
/// at once find different slots. It needs the transfer right, unless
/// `is_own`: it is the one by which `target` controls itself.
///
/// A process that has put that one away has no control of itself left, and
/// goes on until its last thread ends. Deleting it would end the process.
pub fn keep(target: &ProcessObject, from: SlotRef, is_own: bool) -> Result<()> {
    caps::with_tree(&[from.space, target.keep], |store| -> Result<()> {
        for slot in 1..=KEEP_SLOTS {
            let to = SlotRef::new(target.keep, slot);
            match store.get(to) {
                Err(radix_cap::CapError::Empty) => {
                    let moved =
                        if is_own { store.put_away(from, to) } else { store.move_cap(from, to) };
                    return moved.map_err(cap_error);
                }
                Err(radix_cap::CapError::NoSuchSpace) => return Err(error(Kernel::Gone)),
                _ => {}
            }
        }
        // The capability to keep must still be there and movable before
        // the lack of room is the answer.
        store.get(from).map_err(cap_error)?;
        Err(error(Kernel::NoRoom))
    })
    .map_err(cap_error)
    .and_then(|done| done)
}
