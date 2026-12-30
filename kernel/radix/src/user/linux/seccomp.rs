// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Linux's seccomp (ADR 0623): the filters a Linux program installs with
//! `seccomp(2)` or `prctl(PR_SET_SECCOMP)`, which judge each of its own
//! system calls before the table runs it, and strict mode, which allows
//! four. radix-bpf checks and runs the filters.
//!
//! Each thread has its mode, its chain of filters (newest first, each
//! holding the one before it, so that threads and forked children share
//! the filters they have in common), the calls its whole chain allows
//! whatever their arguments (Linux's cache), and `no_new_privs`. A new
//! thread takes them from the program thread that starts it, so `clone`,
//! `fork` and `execve` keep them, as on Linux ([`Seccomp::inherit`], run
//! by `ProcessObject::start` under the process's thread list lock, which a
//! TSYNC holds too, so that no thread started meanwhile misses one).
//!
//! A thread with no filter pays one load and branch per call ([`check`]);
//! one whose chain allows the call by its number makes it after one more
//! load; any other call runs every filter of the chain, and the strictest
//! value wins, ties to the newest filter, as in Linux's
//! `seccomp_run_filters`. The check runs before the table's own calls and
//! before those it forwards to linuxd.
//!
//! A native program that starts a Linux one, a container runtime's
//! helper, sets the filter its first thread starts with through
//! radix-process(2)'s `exec_filter` ([`exec_filter`], ADR 0634): it waits
//! in the process ([`WaitingFilters`]) for the process's `exec`, which
//! checks it as seccomp(2) checks a filter, and whose first thread takes
//! it as it starts.
//!
//! A filter speaks Linux's call numbers, so a filtered thread may not
//! `execve` a Dukovo program (`posix::exec` answers EACCES): it would
//! leave its filter behind. A USER_NOTIF listener is not one Dukovo makes:
//! the flags that ask for one are refused as unknown, and a filter's
//! USER_NOTIF, like its TRACE with no tracer, fails the call with ENOSYS,
//! as on Linux.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::errors::Kernel;
use radix_abi::process::{ExecFilterArgs, ExecFilterFlags};
use radix_abi::signal::{SIGKILL, SIGSYS};
use radix_bpf::calls::{CALLS, WORDS};
use radix_bpf::seccomp::{AUDIT_ARCH_X86_64, Action, RET_ALLOW, RET_KILL_PROCESS, is_stricter};
use radix_bpf::{Calls, INSTRUCTION, Instruction, MAX_INSTRUCTIONS, Program, SeccompData};
use radix_cap::{ObjectKind, Rights};
use radix_checkpoint::process::{Filter as CheckpointFilter, ProcessRecord};
use radix_checkpoint::thread::{ChainPrint, Seccomp as CheckpointSeccomp};
use radix_checkpoint::{Writer, tags};
use radix_hal::{SyscallRegs, UserMode};
use radix_klog::info;
use radix_linux::credentials::CAP_SYS_ADMIN;
use radix_linux::errno::{EACCES, EINVAL, ENOMEM, ENOSYS, EOPNOTSUPP, ESRCH};
use radix_linux::seccomp::{
    FILTER_PENALTY, FilterFlags, MAX_INSTRUCTIONS_PER_PATH, SECCOMP_GET_ACTION_AVAIL,
    SECCOMP_MODE_DISABLED, SECCOMP_MODE_FILTER, SECCOMP_MODE_STRICT, SECCOMP_SET_MODE_FILTER,
    SECCOMP_SET_MODE_STRICT, SOCK_FPROG_SIZE, STRICT_CALLS, SYS_SECCOMP, SockFprog, filter_flags,
};
use radix_mm::Kmalloc;
use radix_posix::signal::Info;
use radix_sync::{SpinLock, nospec};

use super::state::LinuxProcess;
use super::{Args, Done, Error, Result, copy_in, fail, kmalloc};
use crate::Arch;
use crate::sched::{self, ThreadRef};
use crate::user::methods::{Answer, answer};
use crate::user::objects::{self, Object};
use crate::user::process::ProcessObject;
use crate::user::{UserRef, posix};

/// A filter, at the head of the chain it ends.
struct Filter {
    /// Its program, which radix-bpf checked.
    program: Program<Vec<Instruction, Kmalloc>>,
    /// The calls this filter and every one before it allow whatever their
    /// arguments.
    allows: Calls,
    /// SECCOMP_FILTER_FLAG_LOG: the calls it refuses are logged.
    log: bool,
    /// The instructions along the chain from this filter, as Linux counts
    /// them against [`MAX_INSTRUCTIONS_PER_PATH`]: those of each filter's
    /// conversion to eBPF ([`Program::converted_len`]), with
    /// [`FILTER_PENALTY`] more for each one before this.
    length: u32,
    /// The filters along the chain from this one.
    count: u32,
    /// The filter installed before it, which runs after it.
    parent: Option<Chain>,
}

/// A chain of filters, by its newest.
type Chain = Arc<Filter, Kmalloc>;

impl Drop for Filter {
    fn drop(&mut self) {
        // One at a time, not by recursion: a chain may hold thousands of
        // filters, more frames than the kernel's stack has room for.
        let mut next = self.parent.take();
        while let Some(filter) = next {
            next = Arc::into_inner(filter).and_then(|mut filter| filter.parent.take());
        }
    }
}

/// A thread's seccomp: its mode, its chain, the calls the chain allows by
/// number, and `no_new_privs`.
pub struct Seccomp {
    /// `SECCOMP_MODE_DISABLED`, `_STRICT` or `_FILTER`: read on every call.
    /// Written last, with Release, after the chain and `allowed`.
    mode: AtomicU8,
    /// Its chain, in filter mode.
    chain: SpinLock<Option<Chain>>,
    /// The chain's `allows`, a word at a time, which [`check`] reads
    /// without the lock. A TSYNC from another thread changes them only to
    /// fewer calls, so a word read while it does allows no call that the
    /// old chain did not.
    allowed: [AtomicU64; WORDS],
    /// PR_SET_NO_NEW_PRIVS, which no call clears.
    no_new_privs: AtomicBool,
}

impl Seccomp {
    /// A thread no filter limits.
    pub const fn new() -> Seccomp {
        Seccomp {
            mode: AtomicU8::new(SECCOMP_MODE_DISABLED),
            chain: SpinLock::new(None),
            allowed: [const { AtomicU64::new(u64::MAX) }; WORDS],
            no_new_privs: AtomicBool::new(false),
        }
    }

    /// Its mode.
    #[inline(always)]
    pub fn mode(&self) -> u8 {
        self.mode.load(Ordering::Acquire)
    }

    /// Whether strict mode or a filter limits its calls.
    pub fn is_on(&self) -> bool {
        self.mode() != SECCOMP_MODE_DISABLED
    }

    /// Whether it has `no_new_privs`.
    pub fn no_new_privs(&self) -> bool {
        self.no_new_privs.load(Ordering::Relaxed)
    }

    /// Gives it `no_new_privs`, for good.
    pub fn deny_new_privs(&self) {
        self.no_new_privs.store(true, Ordering::Relaxed);
    }

    /// How many filters its chain has.
    pub fn filters(&self) -> u32 {
        self.chain.lock().as_ref().map_or(0, |chain| chain.count)
    }

    /// Whether its chain allows call `number` whatever its arguments.
    #[inline(always)]
    fn allows(&self, number: u64) -> bool {
        let Ok(index) = usize::try_from(number) else { return false };
        if index >= CALLS {
            return false;
        }
        let index = nospec::index(index, CALLS);
        self.allowed[index / 64].load(Ordering::Relaxed) & (1 << (index % 64)) != 0
    }

    /// Takes `from`'s mode, chain and `no_new_privs`: for a thread that
    /// `from`'s thread starts, before it runs, as Linux's `copy_seccomp`.
    pub fn inherit(&self, from: &Seccomp) {
        let chain = from.chain.lock().clone();
        for (word, from) in self.allowed.iter().zip(&from.allowed) {
            word.store(from.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        *self.chain.lock() = chain;
        if from.no_new_privs() {
            self.deny_new_privs();
        }
        self.mode.store(from.mode(), Ordering::Release);
    }

    /// `chain` is its chain now, in filter mode.
    fn set_chain(&self, chain: &Chain) {
        let words = chain.allows.words();
        // The old chain is the new one's parent, or an ancestor of it for
        // a TSYNC: it is not freed here, under the lock.
        let _old = self.chain.lock().replace(chain.clone());
        for (word, bits) in self.allowed.iter().zip(words) {
            word.store(bits, Ordering::Relaxed);
        }
        self.mode.store(SECCOMP_MODE_FILTER, Ordering::Release);
    }

    /// Whether its chain is `chain` or one of the filters `chain` holds:
    /// what a TSYNC may replace with `chain`. No chain is one.
    fn is_ancestor_of(&self, chain: Option<&Chain>) -> bool {
        let Some(mine) = self.chain.lock().clone() else { return true };
        let mut walker = chain;
        while let Some(filter) = walker {
            if Arc::ptr_eq(filter, &mine) {
                return true;
            }
            walker = filter.parent.as_ref();
        }
        false
    }
}

/// The seccomp filters of a process's threads, each once and after the
/// one it was added to: the list its checkpoint record keeps, in which
/// each thread's record names its chain's newest filter by place.
pub struct Filters(Vec<Chain, Kmalloc>);

impl Filters {
    /// The filters of `process`'s threads, which a frozen domain keeps
    /// from changing; `None` without the memory for the list.
    pub fn of(process: &ProcessObject) -> Option<Filters> {
        // The chains' heads, gathered under the thread list's lock in
        // room found before it.
        let mut heads: Vec<Chain, Kmalloc> = Vec::new_in(kmalloc());
        heads.try_reserve(process.thread_count() + 1).ok()?;
        process.with_threads(&mut |threads| {
            for user in threads.iter().filter_map(|thread| thread.user()) {
                if let Some(head) = user.linux.seccomp.chain.lock().clone() {
                    // A thread made meanwhile, which a frozen domain has
                    // not, would miss its chain: its record then names
                    // none, and `save_thread` refuses it as busy.
                    let _ = heads.push_within_capacity(head);
                }
            }
        });
        let mut list: Vec<Chain, Kmalloc> = Vec::new_in(kmalloc());
        for head in &heads {
            // Its filters not listed yet, then each from the oldest.
            let missing = core::iter::successors(Some(head), |filter| filter.parent.as_ref())
                .take_while(|filter| !list.iter().any(|listed| Arc::ptr_eq(listed, filter)))
                .count();
            list.try_reserve(missing).ok()?;
            for depth in (0..missing).rev() {
                let filter = core::iter::successors(Some(head), |filter| filter.parent.as_ref())
                    .nth(depth)?;
                let _ = list.push_within_capacity(filter.clone());
            }
        }
        Some(Filters(list))
    }

    /// The place of `chain`'s newest filter in the list.
    fn place(&self, chain: &Chain) -> Option<usize> {
        self.0.iter().position(|listed| Arc::ptr_eq(listed, chain))
    }

    /// Writes the list as the process's checkpoint record's filters.
    pub fn save(&self, writer: &mut Writer<'_>) {
        for filter in &self.0 {
            let parent = filter.parent.as_ref().and_then(|parent| self.place(parent));
            let instructions = filter.program.instructions();
            let program = instructions.iter().copied().map(sock_filter);
            CheckpointFilter::write(writer, parent, filter.log, instructions.len(), program);
        }
    }
}

/// The 8 bytes of `instruction`, as a `struct sock_filter` holds it.
fn sock_filter(Instruction { code, jt, jf, k }: Instruction) -> [u8; INSTRUCTION] {
    let mut bytes = [0u8; INSTRUCTION];
    bytes[..2].copy_from_slice(&code.to_le_bytes());
    bytes[2] = jt;
    bytes[3] = jf;
    bytes[4..].copy_from_slice(&k.to_le_bytes());
    bytes
}

/// The print of the chain `chain` ends, which a thread's checkpoint record
/// keeps beside the chain's place in its process's list ([`ChainPrint`]).
fn print_of(chain: &Chain) -> u64 {
    let mut print = ChainPrint::EMPTY;
    for filter in core::iter::successors(Some(chain), |filter| filter.parent.as_ref()) {
        let instructions = filter.program.instructions();
        print.add(filter.log, instructions.len(), instructions.iter().copied().map(sock_filter));
    }
    print.value()
}

/// The filters `restore` rebuilt from a process's checkpoint record, in
/// its order, for its threads' records to name, and whether the first of
/// each chain is the container's own.
pub struct RestoredFilters {
    chains: Vec<Chain, Kmalloc>,
    base: bool,
    /// Whether a process made from the container's spec could have set the
    /// others without `no_new_privs`: it could have had CAP_SYS_ADMIN.
    admin: bool,
}

/// Rebuilds the filters of a process's checkpoint record, each checked as
/// `seccomp` checks one a thread installs: the filter checker, and the
/// most instructions along a chain. With `base` not empty, the first
/// filter of every chain is the container's own, `base`; `admin` says that
/// the bounding set its keeper gave the process has CAP_SYS_ADMIN.
///
/// # Errors
///
/// invalid_argument for a program the checker refuses, or a chain that
/// does not start with `base`; no_memory, also for a chain too long.
pub fn restore_filters(
    record: &ProcessRecord<'_>,
    base: &[u8],
    admin: bool,
) -> core::result::Result<RestoredFilters, Status> {
    let mut list: Vec<Chain, Kmalloc> = Vec::new_in(kmalloc());
    for saved in record.filters() {
        if saved.parent.is_none() && !base.is_empty() && saved.program != base {
            return Err(Kernel::InvalidArgument.status(0));
        }
        let len = saved.program.len() / INSTRUCTION;
        if len == 0 || len > MAX_INSTRUCTIONS {
            return Err(Kernel::InvalidArgument.status(0));
        }
        let no_memory = |_| Kernel::NoMemory.status(0);
        let mut instructions = Vec::new_in(kmalloc());
        instructions.try_reserve_exact(len).map_err(no_memory)?;
        for word in saved.program.as_chunks::<INSTRUCTION>().0 {
            // Room was reserved above.
            let _ = instructions.push_within_capacity(Instruction::from_bytes(*word));
        }
        let mut masks = Vec::new_in(kmalloc());
        masks.try_reserve_exact(len).map_err(no_memory)?;
        for _ in 0..len {
            // Room was reserved above.
            let _ = masks.push_within_capacity(0u16);
        }
        let program = Program::check(instructions, &mut masks)
            .map_err(|_| Kernel::InvalidArgument.status(0))?;
        // The record names an earlier filter as the parent (checked).
        let parent = saved.parent.and_then(|at| list.get(at)).cloned();
        let length = program.converted_len()
            + parent.as_ref().map_or(0, |parent| parent.length + FILTER_PENALTY);
        if length > MAX_INSTRUCTIONS_PER_PATH {
            return Err(Kernel::NoMemory.status(0));
        }
        let allows = program.always_allows(AUDIT_ARCH_X86_64);
        let filter = Filter {
            program,
            allows: parent.as_ref().map_or(allows, |parent| parent.allows.meet(&allows)),
            log: saved.log,
            length,
            count: parent.as_ref().map_or(1, |parent| parent.count + 1),
            parent,
        };
        list.try_reserve(1).map_err(no_memory)?;
        let chain = Arc::try_new_in(filter, kmalloc()).map_err(|_| Kernel::NoMemory.status(0))?;
        let _ = list.push_within_capacity(chain);
    }
    Ok(RestoredFilters { chains: list, base: !base.is_empty(), admin })
}

impl Seccomp {
    /// Writes a thread's seccomp as its checkpoint record's, naming its
    /// chain's newest filter by its place in `filters`, with the chain's
    /// print. Returns `false` for a chain the list misses.
    pub fn save(&self, filters: &Filters, writer: &mut Writer<'_>) -> bool {
        // The calls allowed whatever their arguments follow from the
        // chain, and are worked out again from it.
        let Seccomp { mode, chain, allowed: _, no_new_privs } = self;
        let chain = chain.lock().clone();
        let head = match &chain {
            Some(chain) => match filters.place(chain) {
                Some(place) => Some(place),
                None => return false,
            },
            None => None,
        };
        let saved = CheckpointSeccomp {
            mode: mode.load(Ordering::Acquire),
            no_new_privs: no_new_privs.load(Ordering::Relaxed),
            head,
            chain: chain.as_ref().map_or(0, print_of),
        };
        saved.write(writer);
        true
    }

    /// Gives a thread that has not run yet the seccomp of its checkpoint
    /// record, from its process's `filters`, as a create from the
    /// container's spec could have it: under the container's own filter,
    /// if it has one, every thread is in filter mode with a chain that
    /// starts with it (`restore_filters` checks each chain's first), as
    /// strict mode is never set over a filter; and a filter needs
    /// `no_new_privs`, but for the container's own alone and in a container
    /// whose programs may have CAP_SYS_ADMIN. A record may give the thread
    /// `no_new_privs`, and never takes it away.
    ///
    /// # Errors
    ///
    /// invalid_argument for a filter the list does not have, a chain whose
    /// filters are not those the record was saved with, or a thread no
    /// filter limits under the container's own; not_permitted for filters
    /// without `no_new_privs`.
    pub fn load(
        &self,
        saved: &CheckpointSeccomp,
        filters: &RestoredFilters,
    ) -> core::result::Result<(), Status> {
        let &CheckpointSeccomp { mode, no_new_privs, head, chain: print } = saved;
        if no_new_privs {
            self.deny_new_privs();
        }
        let invalid = Kernel::InvalidArgument.status(tags::thread::SECCOMP);
        match (mode, head) {
            (SECCOMP_MODE_DISABLED | SECCOMP_MODE_STRICT, None) if filters.base => Err(invalid),
            (SECCOMP_MODE_DISABLED, None) => Ok(()),
            (SECCOMP_MODE_STRICT, None) => {
                self.mode.store(SECCOMP_MODE_STRICT, Ordering::Release);
                Ok(())
            }
            (SECCOMP_MODE_FILTER, Some(at)) => {
                let chain = filters.chains.get(at).ok_or(invalid)?;
                if print_of(chain) != print {
                    return Err(invalid);
                }
                let own = filters.base && chain.count == 1;
                if !self.no_new_privs() && !own && !filters.admin {
                    return Err(Kernel::NotPermitted.status(0));
                }
                self.set_chain(chain);
                Ok(())
            }
            _ => Err(invalid),
        }
    }
}

/// What seccomp makes of the call in `regs`, made by `me`, `user`'s
/// thread: `None` to run it, or its result. The fast path, inlined into
/// the table's `call`.
#[inline(always)]
pub fn check(me: &ThreadRef, user: &UserRef, regs: &SyscallRegs) -> Option<Result<Done>> {
    let seccomp = &user.linux.seccomp;
    match seccomp.mode() {
        SECCOMP_MODE_DISABLED => None,
        SECCOMP_MODE_FILTER if seccomp.allows(regs.number) => None,
        mode => judge(me, user, regs, mode),
    }
}

/// [`check`], for a call strict mode or a filter must judge.
#[cold]
#[inline(never)]
fn judge(me: &ThreadRef, user: &UserRef, regs: &SyscallRegs, mode: u8) -> Option<Result<Done>> {
    let number = regs.number;
    let at = instruction_pointer();
    if mode == SECCOMP_MODE_STRICT {
        if STRICT_CALLS.contains(&number) {
            return None;
        }
        // Linux ends the thread with SIGKILL, and logs it.
        log(me, user, number, at, "kill_thread (strict mode)");
        return Some(end_thread(me, user, SIGKILL, Info::default()));
    }
    let chain = user.linux.seccomp.chain.lock().clone();
    // The number as Linux's `int` holds it.
    let nr = number as i32;
    let data = SeccompData {
        nr,
        arch: AUDIT_ARCH_X86_64,
        instruction_pointer: at,
        args: core::array::from_fn(|i| regs.args[i]),
    };
    // A filter mode with no chain is a fault of the kernel's: fail closed,
    // as Linux does.
    let (value, requested) =
        chain.as_ref().map_or((RET_KILL_PROCESS, false), |chain| run(chain, &data));
    let action = Action::of(value);
    if action.is_logged(requested) {
        log(me, user, number, at, action.name());
    }
    let info = Info {
        code: SYS_SECCOMP,
        errno: i32::from(value as u16),
        pid: at,
        status: (u64::from(AUDIT_ARCH_X86_64) << 32) | u64::from(nr.cast_unsigned()),
    };
    match action {
        Action::Allow | Action::Log => None,
        Action::Errno(0) => Some(Ok(Done::Return(0))),
        Action::Errno(errno) => Some(Err(Error::Errno(i32::from(errno)))),
        // The call is not made, and rax keeps its number, as Linux rolls it
        // back to: the handler's frame shows it.
        Action::Trap(_) => {
            if !posix::signal::force(me, user, SIGSYS, info) {
                posix::signal::kill_current(me, user, SIGSYS, info);
            }
            Some(Ok(Done::Return(number)))
        }
        // No listener and no tracer.
        Action::UserNotif | Action::Trace(_) => Some(Err(Error::Errno(ENOSYS))),
        Action::KillThread => Some(end_thread(me, user, SIGSYS, info)),
        Action::KillProcess => posix::signal::kill_current(me, user, SIGSYS, info),
    }
}

/// The value of the chain from `chain` for `data`, and whether the filter
/// that gave it asked for its refusals to be logged.
fn run(chain: &Chain, data: &SeccompData) -> (u32, bool) {
    let (mut value, mut log) = (RET_ALLOW, false);
    let mut filter = Some(chain);
    while let Some(next) = filter {
        let got = next.program.run(data);
        if is_stricter(got, value) {
            (value, log) = (got, next.log);
        }
        filter = next.parent.as_ref();
    }
    (value, log)
}

/// Ends the calling thread for `signal`, as Linux's `do_exit` does, or its
/// whole process, killed by the signal, when it is the last thread.
fn end_thread(me: &ThreadRef, user: &UserRef, signal: u32, info: Info) -> Result<Done> {
    if user.process.thread_count() > 1 {
        return Ok(Done::ExitThread(u64::from(signal)));
    }
    posix::signal::kill_current(me, user, signal, info)
}

/// Where the call returns to: the address after its `syscall`.
fn instruction_pointer() -> u64 {
    Arch::user_registers().map_or(0, |registers| Arch::frame_registers(&registers)[0])
}

/// The lines [`log`] may write in each [`LOG_WINDOW_NS`], as Linux's
/// `printk` rate limit allows ten in five seconds.
const LOG_BURST: u64 = 10;
const LOG_WINDOW_NS: u64 = 5_000_000_000;

/// The window [`log`] last wrote in, shifted left by 8, and how many lines
/// it wrote there.
static LOGGED: AtomicU64 = AtomicU64::new(0);

/// Logs a call a filter or strict mode judged, as Linux's audit record of
/// it, at most [`LOG_BURST`] lines in a window.
fn log(me: &ThreadRef, user: &UserRef, number: u64, at: u64, action: &str) {
    let window = sched::now_ns() / LOG_WINDOW_NS;
    let taken = LOGGED.try_update(Ordering::Relaxed, Ordering::Relaxed, |word| {
        if word >> 8 != window {
            Some((window << 8) | 1)
        } else if word & 0xff < LOG_BURST {
            Some(word + 1)
        } else {
            None
        }
    });
    if taken.is_ok() {
        info!(
            "seccomp: process {} ({}) thread {}: call {number} at {at:#x}: {action}",
            user.process.number(),
            user.process.name().as_str(),
            super::state::tid(me),
        );
    }
}

/// `seccomp(operation, flags, args)`. The operation and the flags are
/// `unsigned int`s, as Linux reads them.
pub fn seccomp(
    me: &ThreadRef,
    user: &UserRef,
    operation: u64,
    flags: u64,
    args: u64,
) -> Result<u64> {
    let flags = flags as u32;
    match operation as u32 {
        SECCOMP_SET_MODE_STRICT if flags == 0 && args == 0 => set_strict(user),
        SECCOMP_SET_MODE_FILTER => {
            set_filter(me, user, filter_flags(flags).map_err(Error::Errno)?, args)
        }
        SECCOMP_GET_ACTION_AVAIL if flags == 0 => {
            let mut action = [0u8; 4];
            copy_in(args, &mut action)?;
            if Action::is_known(u32::from_le_bytes(action)) { Ok(0) } else { fail(EOPNOTSUPP) }
        }
        // And SECCOMP_GET_NOTIF_SIZES: no listener is one Dukovo makes.
        _ => fail(EINVAL),
    }
}

/// `prctl(PR_SET_SECCOMP, mode, filter)`: `seccomp` with no flags. Strict
/// mode takes no filter, whatever `filter` is.
pub fn prctl_set(me: &ThreadRef, user: &UserRef, mode: u64, filter: u64) -> Result<u64> {
    match mode {
        m if m == u64::from(SECCOMP_MODE_STRICT) => set_strict(user),
        m if m == u64::from(SECCOMP_MODE_FILTER) => {
            set_filter(me, user, FilterFlags::default(), filter)
        }
        _ => fail(EINVAL),
    }
}

/// `prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)`.
pub fn set_no_new_privs(user: &UserRef, a: &Args) -> Result<u64> {
    if a[1] != 1 || a[2..5].iter().any(|&arg| arg != 0) {
        return fail(EINVAL);
    }
    user.linux.seccomp.deny_new_privs();
    Ok(0)
}

/// `prctl(PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0)`.
pub fn no_new_privs(user: &UserRef, a: &Args) -> Result<u64> {
    if a[1..5].iter().any(|&arg| arg != 0) {
        return fail(EINVAL);
    }
    Ok(u64::from(user.linux.seccomp.no_new_privs()))
}

/// `prctl(PR_GET_SECCOMP)`: the calling thread's mode.
pub fn mode(user: &UserRef) -> u64 {
    u64::from(user.linux.seccomp.mode())
}

/// SECCOMP_SET_MODE_STRICT: the calling thread may make only `read`,
/// `write`, `exit` and `rt_sigreturn` from now on. EINVAL once it has a
/// filter.
fn set_strict(user: &UserRef) -> Result<u64> {
    let seccomp = &user.linux.seccomp;
    let _installing = user.process.linux.installing.lock();
    match seccomp.mode() {
        SECCOMP_MODE_FILTER => fail(EINVAL),
        _ => {
            seccomp.mode.store(SECCOMP_MODE_STRICT, Ordering::Release);
            Ok(0)
        }
    }
}

/// Whether `process` has CAP_SYS_ADMIN in the user map it is in, which a
/// process in none never has.
fn is_admin(process: &ProcessObject) -> bool {
    let credentials = process.credentials();
    credentials.inside.as_ref().is_some_and(|inside| inside.credentials.capable(CAP_SYS_ADMIN))
}

/// SECCOMP_SET_MODE_FILTER: adds the filter `args` describes to the
/// calling thread's chain, and with TSYNC makes that chain every thread's.
/// The checks are made in Linux's order, so that a program probing what
/// the kernel has (a TSYNC with no filter answers EFAULT) learns what it
/// would on Linux.
fn set_filter(me: &ThreadRef, user: &UserRef, flags: FilterFlags, args: u64) -> Result<u64> {
    let mut record = [0u8; SOCK_FPROG_SIZE];
    copy_in(args, &mut record)?;
    let fprog = SockFprog::read(&record);
    let len = usize::from(fprog.len);
    if len == 0 || len > MAX_INSTRUCTIONS {
        return fail(EINVAL);
    }
    // Without `no_new_privs`, CAP_SYS_ADMIN in the map the process is in: a
    // container's root may set a filter under which it runs a set-ID
    // program of its own.
    let seccomp = &user.linux.seccomp;
    if !seccomp.no_new_privs() && !is_admin(&user.process) {
        return fail(EACCES);
    }
    let program = read_program(fprog.filter, len)?;
    let allows = program.always_allows(AUDIT_ARCH_X86_64);

    let _installing = user.process.linux.installing.lock();
    if seccomp.mode() == SECCOMP_MODE_STRICT {
        return fail(EINVAL);
    }
    let parent = seccomp.chain.lock().clone();
    let length = program.converted_len()
        + parent.as_ref().map_or(0, |parent| parent.length + FILTER_PENALTY);
    if length > MAX_INSTRUCTIONS_PER_PATH {
        return fail(ENOMEM);
    }
    let filter = Filter {
        program,
        allows: parent.as_ref().map_or(allows, |parent| parent.allows.meet(&allows)),
        log: flags.log,
        length,
        count: parent.as_ref().map_or(1, |parent| parent.count + 1),
        parent,
    };
    let chain: Chain = Arc::try_new_in(filter, kmalloc()).map_err(|_| Error::Errno(ENOMEM))?;
    if !flags.tsync {
        seccomp.set_chain(&chain);
        return Ok(0);
    }
    sync_threads(me, user, &chain, flags)
}

/// TSYNC: every thread of the process takes `chain`, the caller's new one,
/// and the caller's `no_new_privs`, under the lock of the process's list of
/// threads. A thread in strict mode, or whose chain is not one `chain`
/// grew from, stops it: nothing changes, and the answer is that thread's
/// number (ESRCH with TSYNC_ESRCH).
fn sync_threads(me: &ThreadRef, user: &UserRef, chain: &Chain, flags: FilterFlags) -> Result<u64> {
    let mut blocking = None;
    user.process.with_threads(&mut |threads| {
        // The caller's chain before this filter, which the others' may be.
        let before = chain.parent.as_ref();
        blocking = threads.iter().filter(|thread| !Arc::ptr_eq(thread, me)).find_map(|thread| {
            let other = &thread.user()?.linux.seccomp;
            let synced = match other.mode() {
                SECCOMP_MODE_DISABLED => true,
                SECCOMP_MODE_FILTER => other.is_ancestor_of(before),
                _ => false,
            };
            (!synced).then(|| super::state::tid(thread))
        });
        if blocking.is_some() {
            return;
        }
        let no_new_privs = user.linux.seccomp.no_new_privs();
        for thread in threads {
            let Some(other) = thread.user() else { continue };
            if no_new_privs {
                other.linux.seccomp.deny_new_privs();
            }
            other.linux.seccomp.set_chain(chain);
        }
    });
    match blocking {
        None => Ok(0),
        Some(_) if flags.tsync_esrch => fail(ESRCH),
        Some(tid) => Ok(u64::from(tid)),
    }
}

/// The filters a process's first threads take, which wait in its Linux
/// side ([`super::state::LinuxProcess`]) and go with it if none ever does.
pub enum WaitingFilters {
    /// None: the program's own threads set their filters.
    None,
    /// The one radix-process(2)'s `exec_filter` set, for the first thread
    /// of the Linux program its `exec` runs.
    Exec(ExecFilter),
    /// Those `restore` rebuilt from its checkpoint record, for
    /// `restore_thread` to give its threads.
    Restored(RestoredFilters),
}

/// A filter radix-process(2)'s `exec_filter` set.
pub struct ExecFilter {
    /// The filter.
    chain: Chain,
    /// Whether the process takes `no_new_privs` with it, as OCI's
    /// `process.noNewPrivileges` asks.
    no_new_privs: bool,
}

/// radix-process(2)'s `exec_filter`: sets the filter of `program`, an
/// array of `struct sock_filter`, for the exec of process `target` in
/// `user`'s slot, one it made that has not run, in place of any set
/// before. The exec checks it ([`LinuxProcess::exec_filter_waiting`]).
///
/// # Errors
///
/// invalid_argument for a flag it does not know, a target that has run,
/// or a program radix-bpf refuses or of no or more than
/// [`MAX_INSTRUCTIONS`] instructions; bad_address; no_memory.
#[inline(never)]
pub fn exec_filter(
    user: &UserRef,
    label: u32,
    args: &[u64; 8],
) -> core::result::Result<Answer, Status> {
    let a = ExecFilterArgs::decode(args)?;
    let (_, Object::Process(target)) =
        objects::lookup(user.cspace, a.target, ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(Kernel::Gone.status(0));
    };
    if !target.not_started() {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let len = usize::try_from(a.program.len).unwrap_or(usize::MAX) / INSTRUCTION;
    if len == 0 || len > MAX_INSTRUCTIONS || a.program.len % INSTRUCTION as u64 != 0 {
        return Err(Kernel::InvalidArgument.status(1));
    }
    if !radix_ipc::range::user_bytes(a.program.address, a.program.len) {
        return Err(Kernel::BadAddress.status(1));
    }
    let program = read_program(a.program.address, len).map_err(|err| match err {
        Error::Errno(ENOMEM) => Kernel::NoMemory.status(0),
        Error::Errno(EINVAL) => Kernel::InvalidArgument.status(1),
        _ => Kernel::BadAddress.status(1),
    })?;
    let allows = program.always_allows(AUDIT_ARCH_X86_64);
    let length = program.converted_len();
    if length > MAX_INSTRUCTIONS_PER_PATH {
        return Err(Kernel::NoMemory.status(0));
    }
    let filter = Filter {
        program,
        allows,
        log: a.flags.contains(ExecFilterFlags::LOG),
        length,
        count: 1,
        parent: None,
    };
    let chain: Chain =
        Arc::try_new_in(filter, kmalloc()).map_err(|_| Kernel::NoMemory.status(0))?;
    let no_new_privs = a.flags.contains(ExecFilterFlags::NO_NEW_PRIVS);
    let waiting = WaitingFilters::Exec(ExecFilter { chain, no_new_privs });
    // What it replaces goes out of the lock.
    let replaced = core::mem::replace(&mut *target.linux.waiting_filters.lock(), waiting);
    drop(replaced);
    info!(
        "seccomp: process {} set a filter of {len} instructions for process {}'s exec",
        user.process.number(),
        target.number()
    );
    answer(label, 0, [0; 8])
}

/// Whether `process`, as it is before its exec, may take a filter: in a
/// user map always, and in none with `no_new_privs`, which it has if
/// `no_new_privs` (radix-linux's `exec_filter_permitted` says why).
pub fn exec_filter_permitted(process: &ProcessObject, no_new_privs: bool) -> bool {
    let in_map = process.credentials().inside.is_some();
    radix_linux::seccomp::exec_filter_permitted(no_new_privs, in_map)
}

impl LinuxProcess {
    /// Whether a filter `exec_filter` set waits for the process's exec, and
    /// if one does, whether it gives the process `no_new_privs`. The exec
    /// checks it: the program must be a Linux one, whose numbers the
    /// filter speaks, and a process in no user map must have
    /// `no_new_privs` ([`exec_filter_permitted`]), as seccomp(2) asks;
    /// EACCES otherwise.
    pub fn exec_filter_waiting(&self) -> Option<bool> {
        match &*self.waiting_filters.lock() {
            WaitingFilters::Exec(filter) => Some(filter.no_new_privs),
            WaitingFilters::None | WaitingFilters::Restored(_) => None,
        }
    }

    /// The filter `exec_filter` set, taken for the first thread of the
    /// Linux program the process's exec has just begun to run. Not called
    /// for a thread `restore_thread` makes, which holds the lock.
    fn take_exec_filter(&self) -> Option<ExecFilter> {
        if !self.on() {
            return None;
        }
        let mut waiting = self.waiting_filters.lock();
        match core::mem::replace(&mut *waiting, WaitingFilters::None) {
            WaitingFilters::Exec(filter) => Some(filter),
            other => {
                *waiting = other;
                None
            }
        }
    }

    /// Lets go of the filters that wait, as the process ends or the
    /// threads that take them have all been made.
    pub fn forget_filters(&self) {
        let waiting = core::mem::replace(&mut *self.waiting_filters.lock(), WaitingFilters::None);
        drop(waiting);
    }
}

/// Takes the filter `exec_filter` set for the first thread of the Linux
/// program that `process` has just begun to run (ADR 0634). A thread that
/// `restores` one from a record takes that one's filters.
///
/// Out of line, so that the frame of the start does not hold what may wait
/// (ADR 0058).
#[inline(never)]
pub fn prepare_start(process: &ProcessObject, restores: bool) -> Option<ExecFilter> {
    if restores { None } else { process.linux.take_exec_filter() }
}

/// Gives `seccomp`, of a thread `process` starts, `no_new_privs` if the
/// process runs a Dukovo program in a user map. Called with the process's
/// state locked, as its joining of a map is
/// ([`ProcessObject::change_before_start`]).
///
/// Such a program sets up what the programs it runs start with, their root
/// and descriptors and the endpoint their calls are forwarded to, which a
/// program with more than its runner could not trust; so it and they gain
/// nothing by exec (ADR 0632). And it holds the control right on them, so
/// they run nothing that they may not read (ADR 1346).
pub fn deny_in_user_map(process: &ProcessObject, seccomp: &Seccomp) {
    if !process.linux.on() && process.in_user_map() {
        seccomp.deny_new_privs();
    }
}

impl ExecFilter {
    /// Installs it on `seccomp`, a thread's that has not run and took no
    /// filter from the thread that started it: a native one, which has
    /// none. It gives the thread `no_new_privs` if it was set with it.
    pub fn install(&self, seccomp: &Seccomp) {
        if self.no_new_privs {
            seccomp.deny_new_privs();
        }
        if seccomp.mode() == SECCOMP_MODE_DISABLED {
            seccomp.set_chain(&self.chain);
        }
    }
}

/// The program of `len` instructions at `address`, checked: EFAULT if it
/// cannot be read, ENOMEM without the memory for it, EINVAL if Linux would
/// refuse it.
fn read_program(address: u64, len: usize) -> Result<Program<Vec<Instruction, Kmalloc>>> {
    let mut instructions = Vec::new_in(kmalloc());
    instructions.try_reserve_exact(len).map_err(|_| Error::Errno(ENOMEM))?;
    // A few at a time, through the stack.
    let mut chunk = [0u8; 64 * INSTRUCTION];
    for start in (0..len).step_by(64) {
        let count = (len - start).min(64);
        let bytes = &mut chunk[..count * INSTRUCTION];
        copy_in(address.saturating_add((start * INSTRUCTION) as u64), bytes)?;
        for word in bytes.as_chunks::<INSTRUCTION>().0 {
            // Within the capacity reserved for `len`.
            let _ = instructions.push_within_capacity(Instruction::from_bytes(*word));
        }
    }
    let mut masks = Vec::new_in(kmalloc());
    masks.try_reserve_exact(len).map_err(|_| Error::Errno(ENOMEM))?;
    for _ in 0..len {
        // Within the capacity reserved for `len`.
        let _ = masks.push_within_capacity(0u16);
    }
    Program::check(instructions, &mut masks).map_err(|_| Error::Errno(EINVAL))
}
