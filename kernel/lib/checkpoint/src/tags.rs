// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fields of each kind of record, by tag. A tag is never used again
//! for another field: a field that goes keeps its number, unused.
//!
//! The kernel's writers and readers name every field here; one added to a
//! kind is added to its list ([`known`]) in the same change, or readers
//! refuse it.

use radix_abi::checkpoint::RecordKind;

/// A process's fields (radix-process(2)'s `save` and `restore`).
pub mod process {
    /// Its number, its parent's, its group's and its session's in the
    /// container's number space: four `u64`s, 0 for a parent outside it.
    pub const NUMBERS: u32 = 1;
    /// Its name.
    pub const NAME: u32 = 2;
    /// Its program's path, as the container's view names it.
    pub const PROGRAM: u32 = 3;
    /// Whether it runs a Linux program, and whether it has run `exec`:
    /// two `u64`s.
    pub const LINUX: u32 = 4;
    /// Its image: the ranges of its code, data, stack, break, arguments,
    /// environment and auxiliary vector, as `u64`s.
    pub const IMAGE: u32 = 5;
    /// Its auxiliary vector's words.
    pub const AUXV: u32 = 6;
    /// Its credentials, as radix-process(2)'s `set_credentials` takes them.
    pub const CREDENTIALS: u32 = 7;
    /// Its file mode mask.
    pub const FILE_MASK: u32 = 8;
    /// Its working folder, as the container's view names it.
    pub const DIRECTORY: u32 = 9;
    /// Its resource limits: pairs of `u64`s, soft then hard, in Linux's
    /// order.
    pub const LIMITS: u32 = 10;
    /// Its 64 signal actions: for each, handler, flags, restorer and mask.
    pub const ACTIONS: u32 = 11;
    /// A signal pending for the process: number, code, errno, pid, status
    /// and the rest of its `siginfo`, as `u64`s; one entry each.
    pub const PENDING: u32 = 12;
    /// The signal it is stopped with for job control.
    pub const STOPPED: u32 = 13;
    /// Its three interval timers: left and interval of each, in
    /// nanoseconds.
    pub const ITIMERS: u32 = 14;
    /// A POSIX timer: id, clock, notify kind, signal, value, thread, left,
    /// interval and overrun; one entry each.
    pub const POSIX_TIMER: u32 = 15;
    /// Its controlling terminal's token (radix-process(2)'s `describe`),
    /// and the terminal's foreground group.
    pub const TERMINAL: u32 = 16;
    /// Linux's PR_SET_CHILD_SUBREAPER, parent-death signal, exit signal
    /// and personality: four `u64`s.
    pub const LINUX_FLAGS: u32 = 17;
    /// Its out-of-memory score adjustment and whether it may make code at
    /// run time: two `u64`s.
    pub const MEMORY: u32 = 18;
    /// The close-on-exec bits of its descriptor slots.
    pub const CLOSE_ON_EXEC: u32 = 19;
    /// A seccomp filter its threads use: flags, then its program; one
    /// entry each, which threads name by their order.
    pub const FILTER: u32 = 20;
    /// Its break: start and current end.
    pub const BREAK: u32 = 21;
    /// How it ended, for a zombie: the status `wait` reports and its CPU
    /// times.
    pub const ENDED: u32 = 22;
    /// The started limits: which limits a container's spec gave.
    pub const STARTED_LIMITS: u32 = 23;
    /// Its user map's process 1 and first number of its number space, for
    /// a check that it is restored into the same shape: two `u64`s.
    pub const SPACE: u32 = 24;

    /// Every tag, in order.
    pub const ALL: [u32; 24] = [
        NUMBERS,
        NAME,
        PROGRAM,
        LINUX,
        IMAGE,
        AUXV,
        CREDENTIALS,
        FILE_MASK,
        DIRECTORY,
        LIMITS,
        ACTIONS,
        PENDING,
        STOPPED,
        ITIMERS,
        POSIX_TIMER,
        TERMINAL,
        LINUX_FLAGS,
        MEMORY,
        CLOSE_ON_EXEC,
        FILTER,
        BREAK,
        ENDED,
        STARTED_LIMITS,
        SPACE,
    ];
}

/// A thread's fields (radix-process(2)'s `save_thread` and
/// `restore_thread`).
pub mod thread {
    /// Its number in the container's number space.
    pub const NUMBER: u32 = 1;
    /// Its name.
    pub const NAME: u32 = 2;
    /// Its user registers, in the order of the kernel's `UserRegisters`,
    /// and which frame it parked with.
    pub const REGISTERS: u32 = 3;
    /// Its extended state, in XSAVE's standard form, after its component
    /// mask.
    pub const EXTENDED: u32 = 4;
    /// The call it runs again: number, the ten argument words and the
    /// kind of restart.
    pub const RESTART: u32 = 5;
    /// Its signal mask, and the mask a `sigsuspend` saved (with whether
    /// there is one): three `u64`s.
    pub const MASKS: u32 = 6;
    /// A signal pending for the thread alone, as the process's are; one
    /// entry each.
    pub const PENDING: u32 = 7;
    /// Its alternate signal stack: base, size and flags.
    pub const STACK: u32 = 8;
    /// Its set and clear child thread addresses, robust list head and
    /// length: four `u64`s.
    pub const LINUX: u32 = 9;
    /// The filters of its seccomp chain, by their order in the process's
    /// list.
    pub const FILTERS: u32 = 10;
    /// Its scheduling: policy, nice, priority, and its own affinity.
    pub const SCHEDULING: u32 = 11;
    /// A trap's signal it has yet to take: signal, code, address and
    /// error, as `u64`s.
    pub const TRAP: u32 = 12;
    /// What is left of a `poll`'s timeout when its call runs again.
    pub const POLL_LEFT: u32 = 13;
    /// Its thread pointer (FS base) and GS base.
    pub const BASES: u32 = 14;

    /// Every tag, in order.
    pub const ALL: [u32; 14] = [
        NUMBER, NAME, REGISTERS, EXTENDED, RESTART, MASKS, PENDING, STACK, LINUX, FILTERS,
        SCHEDULING, TRAP, POLL_LEFT, BASES,
    ];
}

/// Whether records of `kind` have a field `tag`. The kinds whose fields
/// are not listed yet have none.
pub fn known(kind: RecordKind, tag: u32) -> bool {
    match kind {
        RecordKind::Process => process::ALL.contains(&tag),
        RecordKind::Thread => thread::ALL.contains(&tag),
        RecordKind::File | RecordKind::Ipc | RecordKind::Socket => false,
    }
}
