// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fields of each kind of record, by tag. A tag is never used again
//! for another field: a field that goes keeps its number, unused. Every
//! tag is below 64, so that a reader keeps the fields it has seen in one
//! word ([`crate::each_field`]).
//!
//! The kernel's writers and readers name every field here; one added to a
//! kind is added to its list ([`known`]) in the same change, or readers
//! refuse it. A field appears once unless its kind's list of repeated
//! tags names it ([`repeats`]).
//!
//! Numbers of processes and threads are those of the container's number
//! space. Times left are relative, so that a timer due in 5 s is due 5 s
//! after a restore.

use radix_abi::checkpoint::RecordKind;

/// A process's fields (radix-process(2)'s `save` and `restore`).
pub mod process {
    /// Its number, its parent's, its group's and its session's: four
    /// `u64`s, 0 for a parent outside the number space. Needed.
    pub const NUMBERS: u32 = 1;
    /// Its name.
    pub const NAME: u32 = 2;
    /// The path of the file it last ran, as `exec` was given it.
    pub const IMAGE: u32 = 3;
    /// Whether it runs a Linux program, and whether it has run `exec`
    /// since it was forked: two `u64`s, 0 or 1.
    pub const LINUX: u32 = 4;
    /// Its Linux program's break: start and end.
    pub const BREAK: u32 = 5;
    /// The arguments its program started with, each ending with a NUL, as
    /// `/processes/<n>/cmdline` shows them.
    pub const ARGS: u32 = 6;
    /// Its credentials in its user map, as radix-process(2)'s
    /// `set_credentials` takes them.
    pub const CREDENTIALS: u32 = 7;
    /// Its file mode mask.
    pub const FILE_MASK: u32 = 8;
    /// Its working folder's absolute path.
    pub const DIRECTORY: u32 = 9;
    /// Its resource limits, by radix-process(2)'s LimitKind: soft then
    /// hard, 16 pairs of `u64`s.
    pub const LIMITS: u32 = 10;
    /// Its 64 signal actions: for each, handler, flags, mask and
    /// restorer.
    pub const ACTIONS: u32 = 11;
    /// A signal pending for the process: number, code, errno, sender and
    /// status, as `u64`s; one entry each, in the order they are taken.
    pub const PENDING: u32 = 12;
    /// The signal it is stopped with for job control.
    pub const STOPPED: u32 = 13;
    /// Its three interval timers: for each, whether it is set, the
    /// nanoseconds until it expires (an `i64`, below 0 once due) and its
    /// interval.
    pub const ITIMERS: u32 = 14;
    /// A POSIX timer: number, clock, notify kind, signal, value, thread,
    /// whether it is set, the nanoseconds until it expires (an `i64`),
    /// interval, whether its signal waits to be taken, and the overrun of
    /// the last one taken; one entry each.
    pub const POSIX_TIMER: u32 = 15;
    /// Its place in the process tree beyond its numbers: whether it
    /// adopts orphans (PR_SET_CHILD_SUBREAPER), its parent-death signal,
    /// whether it has run `exec` since it was forked, the stop its parent's
    /// `wait` has yet to hear of (0 for none), and whether its parent has
    /// yet to hear it continued.
    pub const TREE: u32 = 16;
    /// Whether it may make memory writable and executable (memory.jit),
    /// and whether it was refused that: two `u64`s.
    pub const JIT: u32 = 17;
    /// A seccomp filter its threads use: the number of the filter it was
    /// added to, plus one (0 for the first of a chain), whether its
    /// refusals are logged, then its program's instructions; one entry
    /// each, a filter after the one it was added to.
    pub const FILTER: u32 = 18;
    /// How it ended, for a zombie: whether a signal ended it, the signal
    /// or the exit code, and its CPU time in user mode and in all.
    pub const ENDED: u32 = 19;
    /// The CPU time of the children it waited for: in user mode and in
    /// all.
    pub const CHILDREN_TIMES: u32 = 20;
    /// Its I/O class and level.
    pub const IO_PRIORITY: u32 = 21;

    /// Every tag, in order.
    pub const ALL: [u32; 21] = [
        NUMBERS,
        NAME,
        IMAGE,
        LINUX,
        BREAK,
        ARGS,
        CREDENTIALS,
        FILE_MASK,
        DIRECTORY,
        LIMITS,
        ACTIONS,
        PENDING,
        STOPPED,
        ITIMERS,
        POSIX_TIMER,
        TREE,
        JIT,
        FILTER,
        ENDED,
        CHILDREN_TIMES,
        IO_PRIORITY,
    ];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 3] = [PENDING, POSIX_TIMER, FILTER];
}

/// A thread's fields (radix-process(2)'s `save_thread` and
/// `restore_thread`).
pub mod thread {
    /// Its number in the container's number space. Needed.
    pub const NUMBER: u32 = 1;
    /// Its name.
    pub const NAME: u32 = 2;
    /// Its user registers, in the order of x86-64's `UserRegisters`: the
    /// general registers as Linux's `mcontext_t` has them, then its thread
    /// pointer (FS base). Needed.
    pub const REGISTERS: u32 = 3;
    /// Its extended state: the processor's enabled components (XCR0), then
    /// the state in XSAVE's standard (not compacted) form.
    pub const EXTENDED: u32 = 4;
    /// The call it runs again: number, the ten argument words and the
    /// kind of restart (0 always, 1 only if no handler runs).
    pub const RESTART: u32 = 5;
    /// Its signal mask, whether a `sigsuspend` saved one, and that one:
    /// three `u64`s.
    pub const MASKS: u32 = 6;
    /// A signal pending for the thread alone, as the process's are; one
    /// entry each.
    pub const PENDING: u32 = 7;
    /// Its alternate signal stack: base, size and flags.
    pub const STACK: u32 = 8;
    /// Its set and clear child thread addresses, robust list head and
    /// length: four `u64`s.
    pub const LINUX: u32 = 9;
    /// Its seccomp: mode, `no_new_privs`, and the number of the newest
    /// filter of its chain in its process's list, plus one (0 for none).
    pub const SECCOMP: u32 = 10;
    /// Its scheduling: policy, real-time priority and nice level (an
    /// `i64`).
    pub const SCHEDULING: u32 = 11;
    /// A fault's signal it has yet to take: signal, vector, error code and
    /// address.
    pub const TRAP: u32 = 12;
    /// The milliseconds an interrupted `poll` runs again with.
    pub const POLL_LEFT: u32 = 13;
    /// The CPUs it asked to run on, 64 to a word.
    pub const AFFINITY: u32 = 14;
    /// How many of its signal frames were pushed with the program counter
    /// in the vDSO and have not been returned from: a restore onto another
    /// build of the vDSO is refused while there are any.
    pub const VDSO_FRAMES: u32 = 15;

    /// Every tag, in order.
    pub const ALL: [u32; 15] = [
        NUMBER,
        NAME,
        REGISTERS,
        EXTENDED,
        RESTART,
        MASKS,
        PENDING,
        STACK,
        LINUX,
        SECCOMP,
        SCHEDULING,
        TRAP,
        POLL_LEFT,
        AFFINITY,
        VDSO_FRAMES,
    ];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 1] = [PENDING];
}

/// A network socket's fields: a TCP connection, a listening TCP socket or
/// a UDP socket of a network space (radix-network-space(2)'s
/// `restore_socket`, ADR 0958). An endpoint is four `u64`s: the version
/// of its address (0 for any, 4 or 6), the address's first and last 64
/// bits, read in network order, and its port. The bytes a connection has
/// to read and to send are in the data file, those to read first.
pub mod socket {
    /// What it is ([`crate::socket::SocketKind`]), whether it is an IPv6
    /// socket, and whether it is shut for reading and for writing: four
    /// `u64`s. Needed.
    pub const SOCKET: u32 = 1;
    /// The endpoint it is bound to. Needed for a listening socket.
    pub const LOCAL: u32 = 2;
    /// The endpoint a UDP socket is connected to.
    pub const PEER: u32 = 3;
    /// Its options, as radix-file(2)'s `socket_option` sets them
    /// ([`crate::socket::Options`]).
    pub const OPTIONS: u32 = 4;
    /// A TCP connection ([`crate::socket::Connection`]). Needed for a
    /// connection.
    pub const CONNECTION: u32 = 5;
    /// A listening socket's backlog. Needed for a listening socket.
    pub const BACKLOG: u32 = 6;
    /// A connection waiting at a listening socket for `accept`, as
    /// [`CONNECTION`] holds one. One entry each, in the order `accept`
    /// takes them; their bytes are in the data file in that order.
    pub const WAITING: u32 = 7;

    /// Every tag, in order.
    pub const ALL: [u32; 7] = [SOCKET, LOCAL, PEER, OPTIONS, CONNECTION, BACKLOG, WAITING];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 1] = [WAITING];
}

/// Whether records of `kind` have a field `tag`. The kinds whose fields
/// are not listed yet have none.
pub fn known(kind: RecordKind, tag: u32) -> bool {
    match kind {
        RecordKind::Process => process::ALL.contains(&tag),
        RecordKind::Thread => thread::ALL.contains(&tag),
        RecordKind::Socket => socket::ALL.contains(&tag),
        RecordKind::File | RecordKind::Ipc => false,
    }
}

/// Whether a record of `kind` may have field `tag` more than once.
pub fn repeats(kind: RecordKind, tag: u32) -> bool {
    match kind {
        RecordKind::Process => process::REPEATED.contains(&tag),
        RecordKind::Thread => thread::REPEATED.contains(&tag),
        RecordKind::Socket => socket::REPEATED.contains(&tag),
        RecordKind::File | RecordKind::Ipc => false,
    }
}
