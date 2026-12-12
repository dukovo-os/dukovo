// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The checks a restore makes of a record's values on their own, before
//! the kernel compares them with what the process may have (its limits,
//! its user map, the processor's state components): each is the check the
//! call that sets the same thing on a running process makes, so that a
//! record can hold nothing a program could not have set for itself.
//!
//! Addresses are the ones that matter: an instruction pointer, a thread
//! pointer, a handler or a signal stack at or above `USER_TOP` would take
//! the kernel's own half for the program's. The Kani proofs (`proofs.rs`)
//! show that none passes.

use radix_abi::address_space::USER_TOP;
use radix_abi::process::{ClockKind, SchedulingPolicy, TimerNotify};
use radix_abi::signal::{DEFAULT, SIGKILL, SIGSTOP, StackFlags};
use radix_posix::signal::{STOPPING, bit, valid};

/// How many words a thread's registers take: x86-64's `UserRegisters`,
/// the 18 general registers in `mcontext_t`'s order and the FS base.
pub const REGISTERS: usize = 19;
/// Where the stack pointer is among them.
pub const RSP: usize = 15;
/// Where the instruction pointer is.
pub const RIP: usize = 16;
/// Where the flags are.
pub const RFLAGS: usize = 17;
/// Where the thread pointer (FS base) is.
pub const FS_BASE: usize = 18;

/// Whether a thread may go on with `registers`, as returning from a
/// signal handler checks them (`pop_signal_frame`): its instruction
/// pointer below `USER_TOP` and its stack pointer at most there, an empty
/// stack at the top of the user half; and its thread pointer below
/// `USER_TOP`, as `set_thread_pointer` keeps it. The flags may be any:
/// the kernel keeps only those a program may hold as it returns.
pub fn registers(registers: &[u64; REGISTERS]) -> bool {
    registers[RIP] < USER_TOP && registers[RSP] <= USER_TOP && registers[FS_BASE] < USER_TOP
}

/// Whether a thread at instruction pointer `rip` may run again the system
/// call it came from: the kernel moves it back over the two bytes of the
/// `syscall` instruction.
pub fn restart(rip: u64, kind: u64) -> bool {
    rip >= 2 && kind <= 1
}

/// Whether `handler` may be a signal's action, as `sigaction` checks it:
/// the default and ignore are below every address, and SIGKILL and SIGSTOP
/// keep the default.
pub fn action(signal: u32, handler: u64) -> bool {
    if signal == SIGKILL || signal == SIGSTOP {
        return handler == DEFAULT;
    }
    handler < USER_TOP
}

/// The least an alternate signal stack may be (MINSIGSTKSZ, as Linux's).
pub const STACK_MIN: u64 = 2048;

/// Whether a thread's alternate signal stack may be `base`, `size` and
/// `flags`, as `sigaltstack` sets it: turned off with nothing, or of at
/// least [`STACK_MIN`] bytes wholly below `USER_TOP`.
pub fn signal_stack(base: u64, size: u64, flags: u64) -> bool {
    if flags == u64::from(StackFlags::DISABLED.0) {
        return base == 0 && size == 0;
    }
    flags == 0 && size >= STACK_MIN && base.checked_add(size).is_some_and(|end| end <= USER_TOP)
}

/// Whether a Linux program's break may run from `start` to `end`.
pub fn program_break(start: u64, end: u64) -> bool {
    start <= end && end <= USER_TOP
}

/// The size of Linux's `struct robust_list_head`, the only length
/// `set_robust_list` takes.
pub const ROBUST_HEAD: u64 = 24;

/// Whether a thread's robust list may be `len` long: none set yet, or as
/// `set_robust_list` takes it.
pub fn robust_len(len: u64) -> bool {
    len == 0 || len == ROBUST_HEAD
}

/// Whether `signal` may be pending, with a `code` and `errno` that fit a
/// `siginfo_t`'s `int`s.
pub fn pending(signal: u64, code: u64, errno: u64) -> bool {
    let fits = |word: u64| i32::try_from(word as i64).is_ok();
    u32::try_from(signal).is_ok_and(valid) && fits(code) && fits(errno)
}

/// Whether a process may be stopped for job control by `signal`.
pub fn stopped(signal: u32) -> bool {
    valid(signal) && bit(signal) & STOPPING != 0
}

/// Whether `mask` is a file mode creation mask, as `umask` takes it.
pub fn file_mask(mask: u32) -> bool {
    mask & !0o777 == 0
}

/// Whether a resource limit may be `current` (soft) and `max` (hard), as
/// `setrlimit` checks the pair: the soft one at most the hard one.
pub fn limit(current: u64, max: u64) -> bool {
    current <= max
}

/// Whether a POSIX timer may be made on `clock` with `notify` and
/// `signal`, as `timer_create` checks them. A timer made without a
/// `sigevent` is kept as one that sends SIGALRM, so a record holds no
/// alarm kind.
pub fn posix_timer(clock: u64, notify: u64, signal: u64) -> bool {
    let clock = u32::try_from(clock).ok().and_then(ClockKind::from_raw);
    let notify = u32::try_from(notify).ok().and_then(TimerNotify::from_raw);
    let clock_ok = matches!(
        clock,
        Some(ClockKind::Realtime | ClockKind::Monotonic | ClockKind::Boottime | ClockKind::Process)
    );
    let signal_ok = match notify {
        Some(TimerNotify::Signal | TimerNotify::Thread) => u32::try_from(signal).is_ok_and(valid),
        Some(TimerNotify::None) => true,
        Some(TimerNotify::Alarm) | None => false,
    };
    clock_ok && signal_ok
}

/// The highest real-time priority.
pub const REALTIME_MAX: u64 = 99;

/// Whether a thread may be scheduled with `policy` at real-time
/// `priority` and nice level `nice`, as `sched_setscheduler` and
/// `setpriority` check them.
pub fn scheduling(policy: u64, priority: u64, nice: i64) -> bool {
    let policy = u32::try_from(policy).ok().and_then(SchedulingPolicy::from_raw);
    let priority_ok = match policy {
        Some(SchedulingPolicy::Fifo | SchedulingPolicy::RoundRobin) => {
            (1..=REALTIME_MAX).contains(&priority)
        }
        Some(_) => priority == 0,
        None => false,
    };
    priority_ok && (-20..=19).contains(&nice)
}

/// Whether a word that says yes or no does: 0 or 1.
pub fn yes_or_no(word: u64) -> bool {
    word <= 1
}
