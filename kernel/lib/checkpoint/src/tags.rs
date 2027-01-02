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
    /// Its session's controlling terminal, by the token its file records
    /// give it ([`super::file::TERMINAL`]), for a process whose session
    /// has one.
    pub const TERMINAL: u32 = 22;
    /// How it confined itself (radix-process(2)'s `confine`): a `u32`, 1
    /// with 2 if it kept the making of code and 4 of sockets. Left out if it
    /// did not.
    pub const CONFINEMENT: u32 = 23;

    /// Every tag, in order.
    pub const ALL: [u32; 23] = [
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
        TERMINAL,
        CONFINEMENT,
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
    /// The end that a relative wait a signal interrupted keeps for the
    /// call that runs it again: the nanoseconds the call asked to wait,
    /// then where the wait ends on the container's CLOCK_MONOTONIC.
    pub const RESTART_DEADLINE: u32 = 13;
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
        RESTART_DEADLINE,
        AFFINITY,
        VDSO_FRAMES,
    ];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 1] = [PENDING];
}

/// A network socket's fields: a TCP connection, a listening TCP socket or
/// a UDP socket of a network space (radix-process(2)'s `describe`, after
/// the socket's file record, and radix-network-space(2)'s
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
    /// Whether a connection holds its port in the space's tables, a `u64`
    /// of 0 or 1: one that connected holds its own, and one a listening
    /// socket took holds none, as the listener holds it. Only a
    /// connection's; none is 0.
    pub const OWN_PORT: u32 = 8;

    /// Every tag, in order.
    pub const ALL: [u32; 8] =
        [SOCKET, LOCAL, PEER, OPTIONS, CONNECTION, BACKLOG, WAITING, OWN_PORT];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 1] = [WAITING];
}

/// An open file's fields (radix-process(2)'s `describe`, radix-file(2)'s
/// `restore`). Which fields a record has follows from its kind
/// ([`crate::file::FileKind`]); bulk contents (the bytes a queue holds)
/// are in the data file, in the order the fields that count them come.
pub mod file {
    /// The open file description's token: two slots that hold the same
    /// description answer the same one. Needed.
    pub const TOKEN: u32 = 1;
    /// What it is: a [`crate::file::FileKind`]. Needed.
    pub const KIND: u32 = 2;
    /// Its status flags (radix-file(2)'s DescriptionFlags) and the rights
    /// of the capability in the slot: two `u64`s.
    pub const STATUS: u32 = 3;
    /// The offset reads and writes at the current place use.
    pub const OFFSET: u32 = 4;
    /// The path it was opened by, in the process's view, when the kernel
    /// knows it whole.
    pub const PATH: u32 = 5;
    /// Its node as it is now: its kind (radix-file(2)'s FileKind), size,
    /// links (0 for a file removed while open) and number.
    pub const NODE: u32 = 6;
    /// Its owner (F_SETOWN): radix-file(2)'s OwnerKind and the number of
    /// the thread, process or group in the container's number space.
    pub const OWNER: u32 = 7;
    /// An end of a pipe: the pipe's token, which way the end goes (0
    /// reads, 1 writes, 2 both, a named pipe opened both ways), the pipe's
    /// size, and how many bytes it holds, which are in the data file.
    pub const PIPE: u32 = 8;
    /// A Unix socket: its type (radix-network(2)'s SocketType), where it
    /// is (0 neither listening nor connected, 1 listening, 2 connected),
    /// whether it passes credentials, whether it is shut for reading and
    /// for writing, and a listening socket's backlog.
    pub const SOCKET: u32 = 9;
    /// A socket's name, or a memory file's.
    pub const NAME: u32 = 10;
    /// The name of the socket at the other end.
    pub const PEER_NAME: u32 = 11;
    /// The process at the other end of a connection, as it was when the
    /// connection was made, or the maker of a pair: its number in the
    /// container's number space (0 for one outside it), the user it acts
    /// for and that user's group, then its real user and group and its
    /// effective user and group as the container's user map numbers them
    /// (`file::NO_ID` for one the map has none for).
    pub const PEER: u32 = 12;
    /// A connected stream socket's connection: the tokens of the pipe it
    /// reads and the pipe it writes, the size of each, and how many bytes
    /// it has to read, which are in the data file.
    pub const STREAM: u32 = 13;
    /// The lengths of the records a sequenced packet socket has to read,
    /// oldest first, which together are the bytes [`STREAM`] counts.
    pub const RECORDS: u32 = 14;
    /// Files in flight in a queue the socket reads: which queue (0 its
    /// own, N the Nth connection waiting at a listening one), the place
    /// they ride on (a byte's from the queue's first, or a record's or
    /// datagram's number from the first), then for each file its token
    /// and the rights it was sent with. One entry each, in queue order.
    pub const FLIGHT: u32 = 15;
    /// A datagram socket: the token of its queue, the token of the queue
    /// of the socket it is connected to (0 for none), and whether it is
    /// shut for reading and for writing.
    pub const DATAGRAM: u32 = 16;
    /// A datagram waiting in a datagram socket's queue: its length, the
    /// process that sent it as [`PEER`] has it, as it was when it sent,
    /// then the name of the socket it came from. One entry each, oldest
    /// first; the bytes are in the data file.
    pub const MESSAGE: u32 = 17;
    /// A connection waiting at a listening socket for `accept`: the tokens
    /// of the pipe its end reads and the pipe it writes, how many bytes it
    /// has to read, which are in the data file, then the connecting
    /// process as [`PEER`] has it, then the connecting socket's name. One
    /// entry each, in the order `accept` takes them.
    pub const WAITING: u32 = 18;
    /// An event counter: its count, and whether a read takes 1.
    pub const COUNTER: u32 = 19;
    /// A timer file: its clock (radix-process(2)'s ClockKind), whether it
    /// is set, the nanoseconds until it expires, its interval, the
    /// expiries not yet read, whether setting the clock cancels it, and
    /// whether that happened since it was last read.
    pub const TIMER: u32 = 20;
    /// A signal file's mask.
    pub const SIGNALS: u32 = 21;
    /// A process file: the number of its process in the container's
    /// number space (0 for one outside it), and whether that process has
    /// ended.
    pub const PROCESS: u32 = 22;
    /// A watch of a watch file: its number and its mask (Linux's bits),
    /// then the path of what it watches in the view. One entry each, in
    /// order of number.
    pub const WATCH: u32 = 23;
    /// The number a watch file's next watch gets.
    pub const WATCH_NEXT: u32 = 24;
    /// A side of a pseudo-terminal: the terminal's token, whether this is
    /// its master, its number in its folder of terminals, whether the
    /// terminal side is locked, the session it controls and that
    /// session's foreground group in the container's number space (0 for
    /// none), and its window size (rows, columns, and their pixels).
    pub const TERMINAL: u32 = 25;
    /// A terminal's settings: radix-terminal(2)'s Termios, whole, as
    /// `get_attributes` gives it.
    pub const TERMIOS: u32 = 26;
    /// A terminal's queues and line state: the bytes typed and not read
    /// and the bytes written for the master to read, which are in the
    /// data file in that order, then the line discipline's state
    /// ([`crate::file::Line`]).
    pub const LINE: u32 = 27;
    /// A file of a memory filesystem: the token of its pages, which region
    /// records name too, its seals (radix-file(2)'s Seals) and its size.
    pub const MEMORY: u32 = 28;
    /// A lock on the file: whose it is (0 the description's own, else the
    /// number in the container's number space of the process it belongs
    /// to), its space (0 the whole file, as `flock` takes, 1 a range), its
    /// kind (0 shared, 1 exclusive), and its first and last byte. One
    /// entry each.
    pub const LOCK: u32 = 29;
    /// A watch of an event queue: its ident, its filter (radix-event-
    /// queue(2)'s QueueFilter), the token of the description it watches
    /// (0 for a user event), its options (QueueFlags), the events it asks
    /// for, whether it is enabled, its user data, whether a user event is
    /// triggered, its flags and value, and whether it is exclusive. One
    /// entry each.
    pub const QUEUE_WATCH: u32 = 30;
    /// A connected stream socket whose other end is closed, so that it
    /// reads what [`STREAM`] counts and then the end, and a write to it
    /// fails as one to a pipe nobody reads: 1. Absent while the other end
    /// is open.
    pub const PEER_CLOSED: u32 = 31;
    /// The most nanoseconds a receive and a send of a Unix socket wait
    /// (SO_RCVTIMEO and SO_SNDTIMEO), 0 for no limit. Absent when neither
    /// has one.
    pub const TIME_LIMITS: u32 = 32;

    /// Every tag, in order.
    pub const ALL: [u32; 32] = [
        TOKEN,
        KIND,
        STATUS,
        OFFSET,
        PATH,
        NODE,
        OWNER,
        PIPE,
        SOCKET,
        NAME,
        PEER_NAME,
        PEER,
        STREAM,
        RECORDS,
        FLIGHT,
        DATAGRAM,
        MESSAGE,
        WAITING,
        COUNTER,
        TIMER,
        SIGNALS,
        PROCESS,
        WATCH,
        WATCH_NEXT,
        TERMINAL,
        TERMIOS,
        LINE,
        MEMORY,
        LOCK,
        QUEUE_WATCH,
        PEER_CLOSED,
        TIME_LIMITS,
    ];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 6] = [FLIGHT, MESSAGE, WAITING, WATCH, LOCK, QUEUE_WATCH];
}

/// A System V object's fields (radix-directory(2)'s `ipc_records` and
/// `ipc_restore`).
pub mod ipc {
    /// What it is (0 a shared memory segment, 1 a semaphore set) and its
    /// number. Needed.
    pub const OBJECT: u32 = 1;
    /// Its key, owner, group, maker's user and group, and permission
    /// bits. Needed.
    pub const PERM: u32 = 2;
    /// A segment's size in bytes, or a set's count of semaphores. Needed.
    pub const SIZE: u32 = 3;
    /// Its times, in seconds since 1970: a segment's last attach, last
    /// detach and last change; a set's last operation, 0 and last change.
    pub const TIMES: u32 = 4;
    /// A segment's maker and last attaching or detaching process, by
    /// machine number, and whether it is locked (SHM_LOCK) and was removed
    /// while attached.
    pub const SEGMENT: u32 = 5;
    /// The token of a segment's pages, which the region records of its
    /// attachments name too.
    pub const PAGES: u32 = 6;
    /// A set's values, as 16-bit numbers. Needed for a set.
    pub const VALUES: u32 = 7;
    /// A process's undo adjustments in a set: its machine number, then an
    /// adjustment for each semaphore, as 16-bit numbers. One entry each.
    pub const UNDO: u32 = 8;
    /// For each of a set's semaphores, the machine number of the process
    /// that last changed it, as 64-bit numbers, 0 for none yet. Needed
    /// for a set.
    pub const PIDS: u32 = 9;

    /// Every tag, in order.
    pub const ALL: [u32; 9] = [OBJECT, PERM, SIZE, TIMES, SEGMENT, PAGES, VALUES, UNDO, PIDS];

    /// The tags that may appear more than once.
    pub const REPEATED: [u32; 1] = [UNDO];
}

/// Whether records of `kind` have a field `tag`.
pub fn known(kind: RecordKind, tag: u32) -> bool {
    match kind {
        RecordKind::Process => process::ALL.contains(&tag),
        RecordKind::Thread => thread::ALL.contains(&tag),
        RecordKind::File => file::ALL.contains(&tag),
        RecordKind::Ipc => ipc::ALL.contains(&tag),
        RecordKind::Socket => socket::ALL.contains(&tag),
    }
}

/// Whether a record of `kind` may have field `tag` more than once.
pub fn repeats(kind: RecordKind, tag: u32) -> bool {
    match kind {
        RecordKind::Process => process::REPEATED.contains(&tag),
        RecordKind::Thread => thread::REPEATED.contains(&tag),
        RecordKind::File => file::REPEATED.contains(&tag),
        RecordKind::Ipc => ipc::REPEATED.contains(&tag),
        RecordKind::Socket => socket::REPEATED.contains(&tag),
    }
}
