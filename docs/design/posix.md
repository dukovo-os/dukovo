<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The POSIX layer: processes, signals, terminals and the C library

This note describes Radix's POSIX layer as of Phase 8: anonymous memory
and copy-on-write, the process tree, signals, `fork` and `exec`, file
descriptors and paths, pipes, `poll` and event queues, pseudo-terminals,
clocks and timers, futexes, file locks, scheduling and limits; then the
C library (mlibc and its Radix system layer), the toolchain and ports,
Rust's standard library, dynamic linking and the locale. It ends with the lock
order, the arguments that no wake-up or timer is lost and that every
lock goes with its owner, which TLA+ models check, and the known
limits. The
user-facing description is radix-posix(7), with radix-process(2),
radix-signal(2), radix-terminal(2) and radix-file(2); the decisions are
ADRs 0060 to 0075.

## Crates and files

```text
kernel/lib/posix        radix-posix: the process tree, signal sets, actions
                        and pending queues, wait statuses, exec blocks, #!
                        lines, the System V initial stack and the rules of an
                        event queue's watches (host-tested)
kernel/lib/tty          radix-tty: byte rings and the line discipline
                        (Ldisc, Settings), POSIX's terminal interface
                        (host-tested)
kernel/fs/vfs/locks.rs  radix_vfs::locks: what a file's list of advisory
                        locks becomes (host-tested, with a model)
kernel/lib/elf          radix-elf: read_program, for exec (interpreters and
                        thread-local storage allowed)
kernel/radix/src/user/memory/anon.rs    anonymous regions, faults, fork
kernel/radix/src/user/memory/futex.rs   futex_wait and futex_wake
kernel/radix/src/user/queue.rs  event queues, as radix-event-queue(2)
kernel/radix/src/user/posix/            the tree, signals, fork, exec,
                        timers, poll, priority and limits, as radix-process(2)
kernel/radix/src/fs/pipe.rs   pipes, on the detached pipefs
kernel/radix/src/fs/tty.rs    pseudo-terminals, /devices/ptmx, /devices/pts, /devices/tty
kernel/radix/src/fs/locks.rs  the table of file locks, and lock waits
ports/                  the ports: mlibc (with sysdeps/radix, patches and
                        musl/), mlibc-tests, freestnd-cxx-hdrs, locales,
                        rust-std, lua
tools/xtask/src/ports.rs      ob ports: fetching, patching, building, the
                        toolchain wrapper and the Meson cross files
tools/xtask/src/libc_check.rs the libc crate's Radix module against mlibc
userspace/posix/        the C tests and their runner; dynamic/
userspace/programs/     Rust programs on std (std-test)
userspace/targets/      the x86_64-unknown-radix target
```

## Why the kernel keeps POSIX's state

Radix's own model is capabilities: a process belongs to whoever holds its
capability, and a program gets exactly what its starter gives it. A C
library could build much of POSIX on that alone, as WASI's does, but some
of it must span processes or happen between two instructions of a
program: the tree that `wait` reads after the parent's address space has
changed hands, process groups for job control, signals that interrupt a
thread wherever it is, a pipe that knows when the last writer in any
process has gone, and the controlling terminal of a session. Those are in
the kernel; their rules are plain data in `radix-posix` and `radix-tty`,
with no locks and no `unsafe` code, so that host tests and property
tests check them. Everything else (paths against a working directory,
`select`, `posix_spawn`, stdio, locales) is the C library's.

Radix takes Linux's numbers for what programs see (errno values, signal
numbers and frames, `struct stat`, `termios` and `ioctl` requests,
clocks, the auxiliary vector), so that mlibc's Linux ABI headers, Rust's
`libc` crate and ported programs describe it with little new
(ADR 0068).

## Anonymous memory and copy-on-write

An address space holds anonymous regions besides frames: runs of
addresses with an access and nothing behind them yet, sorted in a list
under the space's regions lock, which a fault, `mmap` or `munmap`
searches by halves, so a program with many mappings pays little for
them. A fault in one (or a kernel copy to or
from user memory that faults there) makes the page: a frame from the
allocator owned by `Anon`, zeroed or filled from the file the region
maps, charged to the space's domain. Entries for pages under `PROT_NONE`
keep their frame without access, so `mprotect` loses nothing.

The page allocator's record of each frame counts the spaces that map it.
`fork_into` gives the child an entry for every page the parent has and
counts each shared; a private page is then mapped read-only in both. A
write fault on a page shared by more than one space copies it for the
writer: the copy is mapped writable (with the old entry's TLB entries
gone) before the original's count drops. A page whose count is one is
made writable in place. A `MAP_SHARED` region stays writable in both,
and keeps its pages in a `SharedPages` that every region mapping it
holds, in the parent, in each child and in the parts a split leaves: a
fault on a page with no entry takes the mapping's page, made by
whichever space touched it first, so a page first touched after a fork
is the same page in both (ADR 0110). The mapping counts as one more
sharer of each page and keeps it until the last region holding it goes.
Every page a space maps is charged to its domain once, so a fork charges
the child's domain for everything up front and a domain's limit bounds
what its programs can touch; a shared mapping's pages are also charged
to the domain of the space that made it, while it lasts, so that a page
no space maps at the moment still counts. The page tables that map them
are charged as well (ADR 1422).

`exec` and `mmap` of a file map the file's pages as the process's own
copy, filled when touched (ADR 0060). A file that cannot change, as the
system's programs in their read-only slot, is the exception (ADR 0563):
its whole pages, where the region may not be written, are in memory
once, kept in the file's `ProgramPages` for every space that maps them,
which counts as one more sharer of each. So is a file no one may write
by its mode, as a sealed bundle's are, on Btrfs or tmpfs (ADR 0658): its
pages are kept only while no handle may write it, and while they are,
an open to write it or cut it fails with ETXTBSY. A write after `mprotect`, and
the kernel's relocation of a new program, copy a kept page first, so it
is never written in place; a region's end frees the kept pages it
spanned that no space maps any more.

A shared mapping of a file shows the pages of the file's cache
themselves (ADR 1420; the [storage note](storage.md) has the cache's
side). `memory/file.rs` keeps it: the region's `FileMap` names the file
and a window in the cache's list of them, by which the cache takes write
access or the entries away. The frames are the cache's, so an entry adds
nothing to a frame's count of sharers and nothing to the space's charge,
and `fork` copies no entry: the child faults its own in. A fault takes
the spaces' locks only to look the region up and to put the entry in. In
between, with no lock of the space held, it reads the page from the disk
or, for a store, has the filesystem take room for it and marks it dirty,
all under the lock of the file's cache; then it looks the region up again
and starts over if it changed. A store that the filesystem refuses, or a
page past the end, is SIGBUS, and EFAULT or a short count for a copy by
the kernel.

A fault that does not write a page of a shared mapping, or a kept page
of a file, also maps the pages around it that are there already, as
Linux's fault-around does (ADR 0799): those of the aligned run of 16
pages that holds it, within its region, that the space holds nothing
for, each charged to the space. Nothing is made for them, so a backend
that reads shared buffers another made, or a program whose code another
process ran, takes a fault for each run rather than for each page. A
page past a memory file's end is never among them.

Shared memory by name is a filesystem of its own, `shm`, which Spark
mounts on `/devices/shm` (`/dev/shm`) (ADR 0490). Its files keep their
pages in a `SharedPages`, so a shared mapping of one is the same pages
in every process, however each opened it, and `read` and `write` copy
through them. `SharedPages` ends at the file's size: a fault past it is
SIGBUS, `fork` copies no entry past it, and a shrink frees the pages
past the new end and takes them from every space that maps them, under
the spaces list's lock (`unmap_past`), after storing the end, so that a
fork in between copies none of them. The filesystem's room bounds the
pages its files and segments hold together.

A memory file with no name is the same file without a filesystem
(ADR 0851): each open of `/devices/memory/new` makes one, which its
handle alone reaches. Its `SharedPages` is charged to the domain of the
program that opened it, one of three ways a `SharedPages` is charged
(`Charge`): a shared mapping's to the domain of the space that made it,
where a refused page is memory run out for the thread that touched it;
a named file's or a segment's to its filesystem's room; and a file with
no name's to its maker's domain, where a refused page is a full file
(ENOSPC, SIGBUS) to whoever touched it, since that may be a program of
another domain, as windowd is to an app whose pixels it reads. A view
is given the folder `/devices/memory`, not the file: what a view holds
was opened to be attached, and an open of `new` is one file already.

System V shared memory and semaphores belong to a memory filesystem:
each keeps a table of segments and one of semaphore sets, which the C
library reaches by the path `/devices/shm` beneath the process's root,
so a program in a view without it has none. Their rules, Linux's
`ipc_perm` checks, keys and numbers, and `semop`'s all-or-none
operations and undo adjustments, are `radix_posix::ipc`'s, host-tested.
A segment is a `SharedPages` without a name; `shmat` maps it with an
attachment that each region holding it counts, so `fork`, a split,
`shmdt`, `munmap` and exit keep `shm_nattch` right, and a removed
segment goes with its last attachment. A `semop` that cannot go on
waits on its set's change count; a process that used SEM_UNDO has its
adjustments made when it ends.

## The process tree

One tree (`TREE`, a spin lock around a `radix_posix::tree::Tree`) holds
each member's number, parent, process group, session, life (running,
stopped, zombie) and what its parent's `wait` will read, with the
member's `ProcessRef`, so that a zombie lasts until it is waited for. A
process joins when it is forked, when `exec` starts a process `create`
made, or when it first calls a method that needs the tree, as the root of
a session of its own (Spark, and programs started the Phase 6 way).
`/processes` finds a member through the tree for as long as it is one
(ADR 0927): the store lets a forked process go as it finishes, when its
own capability goes, before the tree makes it a zombie.

A process is reported to its parent when it finishes
(`ProcessObject::finish`), which may run with the capability store
locked, so nothing that holds the tree takes the store. A process with no
parent is reaped at once; a child whose parent ends loses its parent.
There is no init that adopts orphans: Radix's capabilities already say
who may control a process, and Spark supervises what it starts through
its own exit notifications. `kill` may reach the caller, its descendants
and its session, the nearest rule to POSIX's same-user rule while every
process is user 0.

## Signals

A process has a `signal::Actions` (one action per signal) and pending
signals for the process; each thread has a mask, an alternate stack and
pending signals of its own (`ThreadSignals`). Standard signals pend as a
bit; real-time signals queue with their values, up to `QUEUE_MAX`
(1,024) per process, taken lowest number first.

Sending (`send_process`, `send_thread`) does what the signal does at once
(SIGCONT continues; SIGKILL, and a default action that ends the process,
end it), makes it pending, picks a thread that does not block it, marks
that thread `signalled` and wakes it, so a wait it is in ends as
interrupted; a thread running on another CPU gets a reschedule IPI
there (`sched::interrupt`, as Linux's `kick_process`), since a CPU that
runs one thread alone arms no timer and a thread spinning in user mode
would not otherwise come back to the kernel. Spark, whose end stops the kernel (`ProcessObject::is_vital`),
takes only the signals it has a handler for, as Linux's init
(`SIGNAL_UNKILLABLE`): the others, SIGKILL and SIGSTOP included, are
dropped as they are sent, or as they are taken if they were sent while
blocked. Before this, a reply Spark wrote to a `service` client that had
just ended raised SIGPIPE and ended Spark, and the system with it. A
fault Spark has no handler for still ends it. `kill(-1, ...)` leaves
process 1 out, as Linux's does. On every return to user mode, its first
included, `on_return` calls `deliver`, and makes its last look at the
thread's mark with interrupts masked, so a signal sent after the look
finds the thread in user mode and interrupts it. `deliver` takes the
thread's signals one at a time: a stop stops the whole
process (each thread waits in `deliver` until SIGCONT), and a handler gets
Linux's x86-64 frame on the thread's stack or alternate stack: the
restorer, a `ucontext_t` as far as its 8-byte signal mask (304 bytes,
as Linux's kernel writes it; the C library's type goes on), the
`siginfo_t`, and the XSAVE area, 64-byte aligned below the red zone
(`UserMode::push_signal_frame`). Of the area, the frame gets the image's
head and each component its header names as in use, as Linux's XSAVE
into the frame writes no others: a program that never used AVX-512 has
832 bytes copied each way, not the whole 2.7 KiB (and 8 more for
protection keys, past AVX-512's place, where the CPU counts them in
use), and `signal_return` reads back as much.
`signal_return` restores every register from the context, so a handler
may change them, and returns through the slow path, which restores all
registers rather than SYSRET's subset.

A system call a signal interrupts says how it may be restarted
(`Restart`): `Always` (a pipe read, a lock wait) runs again when no
handler ran or the handler has SA_RESTART; `NoHandler` (poll,
sigsuspend, sigtimedwait, timed futex waits) only when no handler ran;
`Never` fails with EINTR.

Faults become signals for the faulting thread. One whose signal is
blocked or has no handler ends the process with that signal, as Linux
does, rather than looping on the fault.

## fork and exec

`fork` builds the child completely before it runs: a capability space of
the caller's size with every capability that has the copy and transfer
rights copied to the same slot with its slot flags (the same open file
description for a file), the kept capabilities, the address space by
`fork_into`, the signal actions, terminal, limits and mask, and one
thread with the caller's registers, extended state and thread pointer.
The child holds its own original capability, so it does not end with
the caller (ADR 0063).

A signal sent to the child as it starts is taken before its first
instruction, while the child's memory still holds what the C library
knew of the parent: its cached process number, its thread number in the
TCB and its descriptor table. So the C library's `fork` blocks every
signal, its own included, from before the call until the child has
dropped the first, set the second and read the third, and then puts the
caller's mask back, in both processes, as musl's does. A handler that
ends its process as the signal's default would, with
`kill(getpid())`, as PHP's do, then ends the child and not the parent.

The child has only the thread that forked, so a lock that another thread
of the parent held would stay held there for good. The thread therefore
holds every lock of the C library's heap from before the call until after
it, in both processes, as glibc's and musl's do, and the child can
allocate, as `execvp` does. In the child, the dynamic linker's locks are
free too. The streams' are not: a child that uses a stream which another
thread was using waits for ever (docs/deferred.md). `execve` itself takes
no lock and no memory of the heap, so a signal handler can call it.

`exec` has two halves. The first does everything that can fail in a new
address space no thread runs in: reads the program's headers through
`radix_elf::read_program`, maps its segments as anonymous regions filled
from the file, maps an interpreter or runs a `#!` interpreter (one
level), applies a static program's relative relocations, writes the
System V stack (`radix_posix::exec`) below a random top and maps the
start-up page. Only then does the second half touch the caller: stop its
other threads, swap the space in (remaking the original capability in
the hidden slot 0, so every capability to the old space goes), empty the
`close_on_exec` slots, reset handled signals, delete POSIX timers, and
start the new thread, which takes the caller's place among its domain's
threads as the caller exits: the domain counts one thread throughout, as
Linux's `exec` keeps one task, so a supervisor that counts what a service
left behind never finds two for a process changing its program. On a
process `create` made that has not started,
the second half instead joins it to the tree as the caller's child and
starts it: `posix_spawn`'s way, which Spark uses.

## File descriptors and paths

Descriptor _n_ is slot `SLOT_FD_BASE` (64) + _n_; slots below are the
start-up slots every program has. A file capability is the open file
description, so `dup`, `fork` and `exec` need nothing from the C library.
`close_on_exec` is a flag on the slot in the capability store, so a copy
of a capability does not inherit it.

The kernel resolves every path beneath a directory capability and never
above it (ADR 0054), following symbolic links on the way (ADR 0081). The
C library keeps the working directory as a canonical absolute string. It
passes the kernel an absolute path as it is, beneath `SLOT_ROOT`, and a
relative one joined to the working directory; it works out no `.` or
`..` itself, since only the kernel knows where a link leads. `chdir`
and `realpath` ask the kernel for the canonical path (`real_path`).
Directory descriptors (`openat`) go to the kernel with their capability,
beneath which `..` fails with `outside` (EXDEV). So the C library notes
the path, beneath the root, by which each directory descriptor was
opened (ADR 0089), copies it with the descriptor on `dup`, and forgets
it on `close`: a path that leads out of a descriptor's directory by a `..`
goes to the kernel from the root by that path, and `fchdir` changes to it. A
descriptor from before exec has none, so `..` above it still fails
with EXDEV and `fchdir` with ENOSYS.

`/devices/fd/N`, `/devices/stdin`, `/devices/stdout` and
`/devices/stderr`, and the same names in `/dev`, are the C library's
(ADRs 0084 and 0113): `open`, `stat` and `access` match the resolved
path and work on the descriptor, as `dup` and `fstat` do, since no
filesystem differs from one process to the next. A path that goes on from
such a name (`/devices/fd/5/data`) is resolved beneath the directory that
the descriptor holds, which is how a process without a root gives a library
a path (ADR 1403).

## Pipes

A pipe is a `radix-tty` `Ring` of `CAPACITY` (64 KiB) under a sleeping
lock, with two nodes on `pipefs`, a filesystem mounted nowhere. Each end
is a node, so its open file descriptions are ordinary file capabilities,
and the pipe learns an end has gone when its node drops. The waits are
the kernel's wait queue's on the pipe's address, with conditions that
read only atomic counts kept beside the ring. The pipe counts its
waiters (`WaitCount`), so a read or write that nobody waits for takes no
lock of the wait queue. A write of up to `ATOMIC`
(4,096) bytes waits for room for all of it, so writers never interleave;
copies to and from user memory are made with the ring's sleeping lock
held, so a page fault in the copy may sleep. The buffers of pipes that
are gone are kept for new ones, up to 32 of them (2 MiB), so that a
server that takes a Unix connection for each request does not have the
heap make and zero two 64 KiB buffers for each (ADR 0655); a ring reads
only what was written to it, so what a buffer held before stays out of
reach.

## Sockets

A socket pair (ADR 0085) is two pipes, one each way: each socket is a
node on `pipefs`, and its end of the connection counts as the reader of
one pipe and the writer of the other, so reads, writes, waits, SIGPIPE
and poll are the pipe's. An end's `shutdown` lets go of its reader or
writer count early, once, with a flag per direction; dropping the end,
with the socket's node, lets go of what is left.
`send` and `receive` are the pipe's write and read with the caller's
`dont_wait` and `no_signal`.

A named socket (ADR 0091) moves once from fresh to listening or to
connected. `bind_socket` makes a tmpfs node of the socket kind holding a
`Binding`, through which a connecting socket finds the `Listener` while
the socket listens; `connect_socket` makes the two pipes, keeps one end
and queues the other at the listener, and `accept` gives the queued end
a socket of its own. The socket's state is a spin lock taken only to
move its phase; the listener's queue is a sleeping lock, and its waits
read an atomic count beside it. The threads blocked in `accept` and those
waiting in `connect` for room in the backlog wait on two keys of their
own: a queued connection wakes one blocked accept, as Linux's exclusive
waits do, and an accept woken so that a signal interrupted meanwhile
still takes a waiting connection; an accept that makes room wakes all the
connects (ADR 0650). Files sent with `send_files` ride on a
byte of the pipe: each pipe keeps a queue of attachments, each the
position of its byte in all that was written and the files, and a read
ends before the next attachment's byte unless it starts there, so the
files come out with their bytes.

A datagram socket (ADR 0525) owns the queue its datagrams come out of,
an inbox of at most 512 datagrams and 212,992 bytes. Each datagram holds
its bytes, the name, process, user and group of its sender, and the files
that ride with it. A named socket's binding gives its inbox to whoever
sends to the name; a connected socket finds its peer's through a weak
reference, so that a pair's two ends do not hold each other open.

A socket may be sent as a file, unless that could make a cycle of sockets
that hold each other open, which no process could then close. A socket
keeps the queues it reads: a stream end the pipe it reads, a listener
the pipes of the connections that wait, a datagram socket its inbox. A
send fails with `too_many` (`ETOOMANYREFS`) when a queue the socket keeps
holds a socket on its way, or when the files go into a queue it keeps.
Such a send starts no cycle: it adds only edges into the socket, which
has none out of it until then, and every check and the insertion after it
happen under one lock, so two sends never each pass against the state
before the other (ADR 0525 has the proof). The kernel needs no collector. A queue that holds sockets
frees them through the kernel's deferred drops, one after the other, so
that a chain of them does not recurse down the stack.

## poll

`poll` copies the `pollfd` array in (onto the kernel stack, for up to
eight entries), looks at each slot, and returns if one is ready or the
poll does not wait (a `ppoll` with a signal mask takes the mask first,
so that a signal the mask lets through interrupts it, as on Linux).
Otherwise it holds the objects its entries designate, as Linux's poll
holds its files (a descriptor closed meanwhile does not change what it
waits for), adds itself to each one's pollers, looks again, and waits
for a change to any of them. Everything a poll looks at (pipes,
socket listeners, terminals, the kernel log, the keyboard,
notifications and event queues) keeps a `Polled`, which holds the threads
waiting in `poll` on it, once for each time a poll names it, and calls
`changed` on it after it changes (ADR 0558). A poll that waits adds the
thread to each object it holds, clears the thread's `poll_changed` flag,
then looks. `changed` reads the count of pollers after the change and,
while it is not 0, takes the object's lock, sets the flag of each poller
on its list and wakes the poller unless the flag was already set. A
poller sleeps outside the scheduler's wait table until its flag is set, a
signal or a stop reaches it, or its deadline passes; a woken poller looks
at all its objects again and takes itself off their lists when the poll
ends. So a change wakes only the threads polling what changed, as the
wait queues of Linux's files do. A read from a pipe, or from one
direction of a socket, changes it only by making room, so of its pollers
it wakes those whose entry asks whether the object can be written
(`made_room_by_rmw`, ADR 0830): a `Polled` counts them apart, as it does
the watches for writing. A program that waits for the other end of its
socket to write is not woken each time that end reads what the program
wrote. A change to what nobody polls, such as
the pipe between two programs that only read and write it, costs a
barrier and two loads. A poll that does not wait (a timeout of 0 with no
signal mask, or something ready at the first look) adds itself nowhere.
A poll that waits may fail with `ENOMEM` when an object's list cannot
grow; a list keeps its room once it has grown, so a busy object stops
allocating after its first polls.

Up to 16 entries, the look at each slot goes through the CPU's capability
cache, as any system call's look-up does. More than that would miss the
cache on most of them, so `poll` takes the space's lock once and borrows
each object from it, without a reference or a lock of its own (ADR
0354): a capability holds its object while it stays in its slot, and only
a holder of the space's lock empties a slot. A pipe, a Unix socket, a
terminal, a file, a notification and an event queue are looked at there,
as their readiness is kept in atomics and behind spin locks. Anything
else, whose look may wait for a lock (a network socket, a device), is
held, eight at a time, and looked at once the space's lock is let go; the
next entries are looked at under the lock again. A poll that waits holds
its objects under one hold of the lock too.

A network socket keeps its own `Polled`, and its own count that its
blocked calls wait on (`net::waiters`, ADR 0550): smoltcp wakes the
socket whose state a packet changed, so a round trip between two
programs wakes them alone, and the pollers of what changed, not every
thread that waits on the network. The handshakes of a listening TCP
socket wake nobody, and each connection made wakes one thread blocked in
`accept`, and its pollers, as Linux's exclusive waits do; a waiter that
leaves at its timeout or for a signal takes a connection that waits as it
goes (ADR 0651). A connected TCP socket keeps what the last look found
it ready for, with the counts of changes it read first, and a look that
finds the counts where they were takes that without the stack's lock
(ADR 0771); the socket's own calls move a count of their own, as
smoltcp does not wake for what they change.

What an entry found is written back only where it differs from what
the entry held when it was copied in. A program polls the same array
again and again, and most entries find what they found the last time,
ready or idle; such a poll writes nothing, so it needs no second copy,
and a page of the array still shared after a `fork` stays shared. A
second thread that rewrites `revents` while the poll runs races with it
on any system. One difference from Linux follows: a poll of an array in
read-only memory that changes nothing succeeds, where Linux's fails
with `EFAULT`.

## Event queues

An event queue (ADR 0353, radix-event-queue(2)) watches many descriptors
at once and hands out what became of them, as BSD's kqueue does. The C
library's `kqueue` makes one with radix-process(2)'s `create`, in the
lowest free descriptor, and `kevent` is its one method, `wait`: it makes
its changes in order, then waits up to a timeout for events. Go's
network poller is built on it, and a program with thousands of idle
descriptors pays for the ones that change, where `poll` looks at every
one.

A watch is named by its `ident` and `filter`, and a queue holds at most
one of each pair. The `read` and `write` filters watch the description
in the slot `ident` names, less the call's base: a pipe, a socket, a
terminal, a device that `poll` waits for, or a notification. A file or a
directory, always ready, cannot be watched (`add` fails with EPERM, as
Linux's `epoll_ctl` does). Another event queue can be watched for reading:
it is ready while a `wait` on it would return an event, and a watch put on
its ring is a change of it, which climbs to the queues above, five of them
at the most (ADR 1402). The
`user` filter watches an event of the program's own, which a change with
`USER_TRIGGER` makes ready, and whose flags and value the changes set. A
watch holds its description weakly, so that watching keeps nothing open:
it ends when it is deleted, when a oneshot watch is reported, when an
`add` of its `ident` finds another description in the slot (a watch of
that one takes its place), when its queue goes, and when its description
goes, which is when the last descriptor of it in every process closes.
Each watch is charged to the account of the process that added it. A
watch is level-triggered unless it has `clear` (reported once, then
again only after a change), `oneshot` (deleted when reported) or
`dispatch` (disabled when reported, and looked at again when enabled).

What a change asks of a queue, what it does to a watch's state, and what
a look at a watch reports and leaves, are plain data in `radix-posix`'s
`watch` module, with host tests: a change is read from the 32 bytes of
the C library's `struct kevent`, and a user event's flags and value
follow FreeBSD's `EVFILT_USER`, but for one difference: an event with
`clear` forgets its flags and value when it is reported, as it forgets
that it was triggered, so that each report carries only what came since
the one before. The kernel's `queue.rs` keeps each watch's state, which
only a holder of the queue's registry changes, finds what each
description is ready for (`poll`'s own `events_of`) and carries out what
the module decides. A change that fails, or asks for a receipt, comes
back as an event with `error` and the status in `data`, while the call
has room for it; with none, the call stops there and fails with the
status, or returns the receipts written so far.

A call costs the watches that changed or are ready, not those that are
watched. Each description a queue can watch keeps its watches in its
`Polled`, which `poll` already uses for its pollers: `changed` queues
each watch of it on its queue's ready ring, once, in the order they were
queued, and wakes the queue's waiters. The ring has a slot for every
watch that may be on it, made when the watch is added, so a change
allocates nothing and may run with any lock held, in an interrupt
handler too. `wait` takes the watches off the ring, looks at each
description, reports the ready ones, up to the room the caller gave, and
puts a level-triggered watch it reported back on the ring for the next
call. A Unix stream socket has a `Polled` of its own, which its `listen`
and `connect` change once the listener or the end is set, beside those
of the pipes of its connection. A watch added before then is counted in
the ones it gains when the queue next looks at it. A queue is itself
something to `poll`: it reads as ready while a watch waits for a look,
which may find none ready, and then `kevent` returns 0.

Several threads may wait on one queue, and each event goes to one of
them. A signal that is caught interrupts the wait (EINTR); `kevent` is a
cancellation point when it may wait. `fork` shares the queue, as a copy
of the capability is the same queue: Linux's epoll descriptor does the
same, where BSD's children do not inherit a kqueue.

The locks of the queue, from first to last:

1. the queue's registry, a mutex, which every change and every look
   holds, so that a delete is never overtaken by a report of the watch;
2. a watch's state;
3. a `Polled`'s list of watches, taken with interrupts masked, since the
   keyboard and the mouse change in their interrupt handlers;
4. the queue's ready ring, taken the same way;
5. the scheduler's wait table.

A change to a watched description (`Polled::changed`) takes only the
last three, so it may run under any other lock. A read that leaves a
pipe empty while some end still writes it tells only its pollers and
its watches for writing, which a `Polled` counts apart: a watch for
reading would find nothing to report, and the next write, or the last
writer's going, tells it (ADR 0777). Closing a queue, which
may happen with the capability store's locks held, takes only spin locks
and frees only memory. Looking at a description takes its object's
locks, so it is never done under a spin lock of the queue, and user
memory is copied to and from only with no spin lock held.

## Terminals

A pseudo-terminal is an `Ldisc` and two rings behind the terminal's lock,
with a node per open of either side (`Handle`), so it counts the
descriptions of each. The master is what drives a screen; the terminal
side is what programs hold. What is written to the master is fed to the
line discipline as typed input, which edits lines, echoes into the output
ring, and names signals for the foreground group; what programs write
goes through output processing to the master's reads.

A terminal remembers the session it controls and its foreground group;
each process remembers the terminal its session had when it looked
(`PosixState::terminal`), which forks inherit. Job control checks are
made with the terminal's state, then the tree, locked in that order, and
signals are sent with neither held. `/devices/tty` opens the caller's
controlling terminal through that remembered handle.

## Clocks and timers

Clocks are read through radix-process(2)'s `clock`: the wall clock from
the hardware, the monotonic and boot-time clocks from the scheduler's
clock, and CPU time from what the scheduler counts at ticks. A sleep is a
timed futex wait on a word nobody wakes, which reports what was left.

Each process's `PosixState` holds its three interval timers and its
POSIX timers. One kernel thread runs them all (`expire_due`): it copies
the processes in `ARMED` (weak references, so a process that ended drops
out), sends the signal of each timer that has expired, and sleeps until
it must look again (`NEXT_LOOK`): when the next timer on the kernel's
clock is due, and for a CPU-time timer once its process could have used
what is left of it on every CPU, but no sooner than `CPU_TICK_NS`
(10 ms), since CPU time is only counted at ticks. A setter wakes the
thread only if its timer is due before `NEXT_LOOK`; turning a timer off,
or setting it later than the thread plans to look, wakes nobody
(ADR 0650). An interval timer that `setitimer` replaces while it is due,
its signal not yet sent, sends the signal then: `getitimer` sets the
timer again with what it read, and would otherwise keep moving a due
timer on. A process whose timers are all off is taken out of `ARMED`
(`unregister`). A POSIX timer with an interval waits until its
signal is taken, then counts the expiries missed meanwhile as overruns
(`taken`); one whose signal was dropped while pending is set again
(`discarded`).

## Futexes

A futex word in memory only its address space maps is named by the
space and its address. One in memory other spaces may map too, at
addresses of their own (a shared mapping, a frame, a ring), is named by
that memory and the word's place in it, so a wake in one process reaches
waiters in another, and the waiter holds the memory while it waits so
that the name stays its own (ADR 0110). A space that never mapped such
memory names its words without looking at its regions. The name is
hashed into one of 64 buckets, each a lock around a list of waiters in
arrival order. `futex_wait` compares the word with the bucket locked and queues
the waiter before letting go; `futex_wake` takes the same lock. A woken
waiter is taken off the list by its waker and told through its own flag,
with the lock held; the waker wakes the thread only once it has let the
lock go, so that the thread, which may run at once on the waker's CPU,
does not find the bucket still locked and sleep again on it. A waiter
without a deadline sleeps outside the scheduler's wait table until its
flag is set or it is interrupted: a wake that comes before it sleeps
makes the sleep return at once. One that leaves for another reason (a
timeout, a signal) takes itself off unless a waker already did, which
then counts as its wake-up, so a wake is never spent on a waiter that has
gone.

## Thread cancellation

A cancellation point is a system call made as musl makes one (ADR
0104). `ridlc` gives each method's C function a `radix_<object>_<method>_with`
form that takes the system call function, so the Radix layer makes a
point's call through `radix::cancellable`, and every other call through
`radix_syscall`. Both inline: `radix::cancellable` puts the call in its
registers as `radix_syscall` does and calls a stub in `x86_64/cancel.S`
from inline assembly, past the red zone, so a point's arguments and
results never go through memory (ADR 0802). Between its labels
`__radix_cancel_begin` and `__radix_cancel_end` the stub
`__radix_cancellable_syscall` reads the thread's cancel bits and, if
cancellation is enabled and a cancel is due, jumps to
`__radix_cancel_now` instead of making the call, where `__radix_cancel`
ends the thread. `radix::cancellable_masked` calls the second stub,
`__radix_cancellable_syscall_masked`, whose labels are its own and whose
`__radix_cancel_masked_now` returns a status that maps to ECANCELED, to
a caller that must first put back what it holds: a condition's mutex,
`poll`'s copy of the entries.

`pthread_cancel` sets the bit and sends SIGCANCEL. Its handler (patch
0041) asks the layer's `CancelInContext` about the context it
interrupted: one whose instruction pointer lies between a stub's labels
has not made its call, or the kernel has put it back on the `syscall`
instruction to make it again (`Restart::Always`, since the handler has
SA_RESTART), so the handler moves it to that stub's now label and
returns, and the thread acts on the cancel in its own frame, where
cleanup handlers may run. A wait that a signal ends for good
(`NoHandler`) returns interrupted at the end label, where the stub's
caller looks at the bits again. Anywhere else the handler leaves
SIGCANCEL blocked in the interrupted context and sends it again: if it
came while another signal's handler ran over a point, it arrives once
that handler returns there, and ends the point; otherwise the next point
the thread comes to acts on the bit, which needs no signal.

Points that need not wait act on a due cancel all the same, as POSIX's
"shall occur" asks and musl does: `open`, `openat`, `creat`, `close`,
`sem_wait`, `pthread_join`, `pthread_cond_wait`, `clock_nanosleep`, a
zero `sleep` or `nanosleep`, `msync`, `tcdrain`, and `readv`, `writev`,
`recvmsg` and `sendmsg` of no bytes. stdio, `popen`, `pclose`,
`wordexp`, `opendir` and `closedir` make plain calls, as on musl, so
that no child or stream is left to nobody. A cancelled `system` kills its
command and waits for it, and SIGINT and SIGQUIT come back only when the
last thread's command is done, as on glibc. `sigtimedwait` never takes
the C library's own signals. An exiting thread disables its
cancellation, so a point in a cleanup handler or a destructor goes on,
and its cleanup handlers run before its `thread_local` destructors, as
on glibc.

## File locks

The kernel keeps every file's locks in one `TABLE`, a spin lock taken
after every other lock, holding for each file with locks its node's
address, a weak reference that keeps the address from being reused, and
its locks. What a list becomes is `radix_vfs::locks::set`, pure code with
a property test against a model that records each owner's kind for every
byte. A lock in the way makes the caller wait on a key derived from the
node's address until `CHANGES` moves; every release and every change
moves it with the table locked and wakes that key. Before a process lock
waits, `deadlocks` follows the chain of waiting processes from the holder
(at most `CHAIN_MAX`, 10 links, as Linux's MAX_DEADLK_ITERATIONS) and
fails with EDEADLK if it comes back to the caller.

Locks go with their owners: a description's when the description's last
reference drops (`description_gone`, from the `FileObject`'s drop, which
may run with the capability store locked, hence the leaf lock); a
process's on a file when it deletes any capability of the file
(`capability.delete`, and `exec`'s emptying of `close_on_exec` slots),
and on every file when it finishes (`process_gone`).

## Scheduling and limits

`priority` and `scheduling` keep each program thread's POSIX policy,
real-time priority and nice level (`Scheduling`) and set the scheduler's
`Policy` from them (ADR 0074). A thread starts with its maker's. The
rules for asking for more CPU are Linux's for a process without
`CAP_SYS_NICE`, through `RLIMIT_NICE` and `RLIMIT_RTPRIO`. Limits are
sixteen `Limit`s in `PosixState` with Linux's defaults; the kernel uses
the stack limit (to size a new program's stack), the nice and real-time
limits, and the C library the descriptor limit.

## The C library

mlibc 7.0.0 is built with Meson for no OS, with its POSIX, glibc and BSD
options and not its Linux one (ADR 0068). The Radix system layer,
`ports/mlibc/sysdeps/radix`, is C++: each `Sysdeps<Tag>` turns one C
library call into capability methods through the C headers `ridlc`
generates, and maps the kernel's status word to an errno (each kernel
error names its errno in `abi/errors.ridl`). Its files share
`radix.hpp`: the start-up slots, descriptors as slots, the working
directory and path resolution, and stat filling. Its `abi-bits` link to
mlibc's Linux ones, but for `ioctls.h` and `auxv.h`.

mlibc's own code is changed only by patches, each with what it changes
and why:

| Patch | What |
| --- | --- |
| 0001 | Meson: the `radix` system |
| 0002 | frigg's `printf` fixes from upstream |
| 0003 | `printf` as glibc does: `%p`, `%c`, `%s`, zero precision, `%C`, `%S`, positional arguments, unknown conversions |
| 0004 | Exact floating-point conversions from musl 1.2.5 (`printf`, `strtod`, `scanf`) |
| 0005 | stdio's errors as glibc's and musl's |
| 0006 | `strftime` and `wcsftime` from musl 1.2.5 |
| 0007 | Time conversions from musl 1.2.5's calendar code |
| 0008 | Random temporary-file names from `getentropy` |
| 0009 | Locales in `/system/libraries/locale`, named as asked, `MB_CUR_MAX` |
| 0010 | `getpriority`'s failure value |
| 0011 | `preadv` and `pwritev` |
| 0012 | `/system/commands` as the default program path, and `confstr`'s failure |
| 0013 | `lrand48`, `nrand48` and `lcong48` from musl 1.2.5 |
| 0014 | Every resource limit's name, whatever the feature macros |
| 0015 | `strtol`'s bases, `memmem` and `wcsstr` with an empty needle, `wctob` |
| 0016 | Running out of memory: the allocator, `malloc`, `realloc` and a thread's TLS |
| 0017 | `setenv`, `putenv`, `unsetenv` and `clearenv` as POSIX says, out of memory included |
| 0018 | `scanf` and `wscanf` on musl 1.2.5's, and stdio's positions, errors, `fmemopen`, `fputc` and wide output |
| 0019 | Threads and processes: the last `pthread_exit`, mutex types, unlocking without a system call, process-wide `pthread_atfork`, `daemon` |
| 0020 | `strptime`'s conversions as POSIX has them |
| 0021 | `inet_pton` and `inet_ntop` from musl 1.2.5 |
| 0022 | `raise` signals the calling thread; the C library's own signals kept out of programs' masks |
| 0023 | `madvise` and `getrandom` without the Linux option |
| 0024 | A `Realpath` system call for `realpath` |
| 0025 | Calls a signal interrupts around children: `signal` with SA_RESTART, `pclose` and `system` waiting again |
| 0026 | `drem`, `scalb` and `significand` declared |
| 0027 | `getopt`'s clusters of short options |
| 0028 | Message catalogs (`catopen`, `catgets`, `catclose`) from musl 1.2.5 |
| 0029 | `struct winsize` in `<sys/ioctl.h>` on every system |
| 0030 | Symbol lookups in a statically linked program |
| 0031 | Every name of `pathconf`, with musl's values |
| 0032 | `printf`'s `L` before an integer conversion, as glibc reads it |
| 0033 | Linux's error texts in `strerror`, `perror` and `%m` |
| 0034 | `clock_nanosleep` as POSIX and Linux have it |
| 0035 | Large and aligned allocations |
| 0036 | A null `environ`, and `realpath`'s corner cases |
| 0037 | Functions mlibc left unfinished, as glibc has them |
| 0038 | The C library's own signals kept out of programs' sets |
| 0039 | `popen` as POSIX and glibc have it |
| 0040 | A new thread's signal mask |
| 0041 | Cancellation points as POSIX has them, made as musl makes them |
| 0042 | `sigwait`'s error number, and no EINTR |
| 0043 | GNU's CPU affinity calls without the Linux option |
| 0044 | A slab's objects handed out as they are asked for |
| 0045 | A semaphore's waiters bit cleared when it wakes them |
| 0046 | Semaphores shared between processes |
| 0047 | The root's folders by their plain names in `paths.h` and `ctermid` |
| 0048 | `/system/commands` and `/system/resources/man` in `paths.h` |
| 0049 | `readdir` and `readdir_r` give an error, not end the program, when a directory cannot be read |
| 0050 | The extended attribute calls without the Linux option |
| 0051 | The time zone read with musl 1.2.5's code |
| 0052 | DNS lookups as glibc and musl make them |
| 0053 | Lookups over IPv6, and AF_UNSPEC lookups for both families |
| 0054 | `getifaddrs` without the Linux option |
| 0055 | `getnameinfo` with IPv6 scopes, and without its warning |
| 0056 | `res_query` asking the nameservers |
| 0057 | `gethostbyaddr` from `/etc/hosts` and DNS |
| 0058 | `getaddrinfo`'s loopback address in network byte order |
| 0070 | `semop` and `semtimedop` through a sysdep; named semaphores from musl 1.2.5 (ADR 0490) |
| 0071 | Corners CPython's tests found, as glibc has them: `writev` with no buffers, `strsignal`'s words, `fpathconf` and `pathconf` errors, `setlogmask(0)` and `openlog`'s options |
| 0072 | `dladdr` in static programs |
| 0073 | `fma` with the product's sign when the product rounds to zero |
| 0074 | `getaddrinfo`: `EAI_SERVICE` for an unknown service, and IPv6 scopes after a `%` |
| 0075 | CPU-time clocks of threads and processes |
| 0076 | `prlimit` of any process, through a sysdep |
| 0077 | `EINVAL` for a stream mode that does not start with `r`, `w` or `a` |
| 0078 | `close_range`, through a sysdep |
| 0080 | `fflush(NULL)` flushes only the streams with pending writes, so input keeps what it read ahead |
| 0081 | `nl_langinfo`'s `LC_MONETARY` items, the numbers as strings of one byte as in glibc |

Patches 0013 to 0022 fix what libc-test found (below); each says which
of its tests it answers. One of mlibc's own tests changes with patch
0021 (`ports/mlibc-tests/patches`): as in glibc and musl, `inet_pton`
refuses leading zeros in an IPv4 address and lets any IPv6 address end
in a dotted IPv4 one, where mlibc did the opposite. Another changes
with patch 0035: `aligned_alloc` takes any size, as C17 has it. Patch
0041 lets mlibc's own `pthread_cancel` test and four of libc-test's run
(`pthread_cancel`, `pthread_cancel-points`, `pthread_cancel-sem_wait`
and `pthread_cond_wait-cancel_ignored`). Patch 0070, with the memory
filesystem on `/dev/shm` (ADR 0490), lets libc-test's `ipc_shm`,
`ipc_sem`, `sem_open` and `sem_close-unmap` run, and the `shm_open`
case of `pthread_cancel-points`.

The musl code lives in `ports/mlibc/musl/` with musl's copyright lines,
and `build.sh` copies it into the source (ADR 0072).

The C library is built twice from the same objects' sources: a static
`libc.a` with its start files for system programs, and a shared
`libc.so` with mlibc's dynamic linker, `ld.so`, for bundles (ADR 0071).
The system layer is built into the dynamic linker as Linux's is, with
`MLIBC_BUILDING_RTLD` leaving out what only the C library proper may
call; compiler-rt's builtins are linked into both.

## The toolchain and ports

The toolchain is the build host's Clang 20, LLD and LLVM tools, wrapped
by scripts `ob` writes (ADR 0069). `x86_64-radix-cc` compiles for
`x86_64-unknown-linux-musl` (Linux's x86-64 ABI) with `-nostdinc`, the
sysroot's headers, Linux's macros undefined and `__radix__` and
`__dukovo__` defined. When it links, it adds the start files, the C
library and the builtins around the caller's arguments, in one of three
modes: static (`-static-pie`, the default), `-dynamic` (a PIE whose
interpreter is `/system/libraries/ld.so`) and `-shared`. The C library goes in
with `-Bstatic` or `-Bdynamic` stated, since rustc ends its arguments
with `-Bdynamic`.

A port is a recipe, patches and a build script; `ob ports` fetches each
source by commit into `target/ports/sources`, applies the patches to a
fresh copy in `target/ports/work`, and runs the script with the toolchain
in `PATH`, rebuilding a port only when its directory, the toolchain or a
port it depends on changed. Every port's license and notices go into the
image's license manifest.

## Rust's standard library

The `rust-std` port builds `std` for `x86_64-unknown-radix` from the
pinned nightly's `rust-src`, offline from the crates it vendors, with
five patches (ADR 0070): the `radix` OS in `std` (mostly Linux's and the
Hurd's Unix code, with Radix's stat fields and the program path from the
auxiliary vector), symbols in `backtrace` through `dl_iterate_phdr` and
gimli, the pure-Rust `unwinding` crate in `unwind`, a Radix module in
the `libc` crate, and `unwinding` itself. After every build,
`libc_check` compiles a C file of expressions with Clang to LLVM IR and
compares each type's size and alignment, each field's offset and each
constant with the `libc` module's, and checks that the C library defines
every function the module declares. It found that mlibc aligns
`struct sched_param` to 8 bytes, where the module had 4.

## Dynamic linking

`ld.so` searches the needing object's run path (with `$ORIGIN`), then
`LD_LIBRARY_PATH`, then `/system/libraries`. The `dynamic` test builds a
bundle's shape: a program, a private library in `lib/` beside it found
through `$ORIGIN/lib`, with a constructor, data and thread-local storage,
and a plugin opened with `dlopen` whose thread-local storage each thread
gets when it first asks. Bundles' own layout and search path come with
Phase 13.

The system's programs that show windows load one library of Rust code,
`libdukui_shared.so`: DukUI, the crates it is made of and the standard
library (ADR 1360). Its names carry the hash of the build they are from, so
a program finds the library it was built with or does not start.

## The locale

The `locales` port compiles C.UTF-8 from glibc 2.42's locale sources
with glibc's `localedef`, built from the same source (ADR 0073, 1447).
mlibc reads glibc's compiled format; it looks in `LOCPATH`, then
`/system/libraries/locale`.

## Lock order

From first to last:

1. the capability store;
2. the armed timer list (`ARMED`), never with the tree held;
3. a terminal's state;
4. the process tree (`TREE`);
5. a process's POSIX state;
6. a process's state (its thread list);
7. a thread's signals;
8. a thread's scheduler state.

A space's regions lock is taken with none of these held but the
capability store, and a futex bucket with none at all. The file locks'
`TABLE` is a leaf, taken after every other lock. Signals are never sent
with the tree or a terminal locked, since sending one may end a process,
whose finish takes the tree.

An event queue's locks are a chain of their own (Event queues, above).
The last three of it, which a change to a watched object takes, are
leaves, as `TABLE` is: they are taken after every lock on this list, so a
change may be made under any of them.

A `Polled`'s lock is taken with interrupts masked: by a change, under
whatever lock its caller holds, and by a poller with none. Under it a
change wakes threads (a thread's scheduler state, then a run queue) and
queues the event queues' watches. An event queue's own `Polled` lock may
be taken under a watched object's and holds no watches, so it is the last
`Polled` lock taken.

## Correctness

The kernel's waits follow one pattern: read a word, decide to wait, and
sleep on the kernel's wait queue with a condition that rereads the word
after the waiter is queued. Each argument below shows that the change a
waiter needs either happens before it reads the word, or wakes it after
it is queued.

**No poll misses a change.** A poller adds itself to the list of each
object it holds (the push, then the count, under the object's lock),
clears its `poll_changed` flag, takes a full barrier and looks; a change
is made, then `changed` takes a full barrier (or is a sequentially
consistent read-modify-write, as a notification's is), reads the object's
count of pollers, takes the lock and swaps each poller's flag to set,
waking the poller if it was clear. If the poller's look misses the change,
its barrier comes before the change's in the order of sequentially
consistent operations, so the change's read of the count sees the add, the
lock shows the entry, and the swap reads the flag the poller cleared, or
one another change set and woke for. The poller is then woken, and a wake
that comes before it sleeps makes the sleep return at once. A flag set
before the poller cleared it belongs to a change made before the clear's
barrier, which the look sees. The poller looks at the objects it added
itself to, not at its slots again, so no change it waits for is to an
object it is not on the list of.

**No event queue misses a change.** A look takes a watch off the ring
and clears its queued mark, then reads what its description is ready
for; a change is made, then `changed` finds each watch of the
description, sets its mark and puts it on its queue's ring. Both sides
have a full barrier between their write and their read (the look's
read-modify-write of the mark with the barrier after it, and
`changed`'s barrier or, for a notification, its read-modify-write;
`radix_sync::barrier`, ADR 0773), so either the look sees the change, or `changed`
finds the mark clear and queues the watch again, and the next look
reports it. A waiting call counts itself among the queue's waiters,
takes a full barrier, and reads the ring's count after it is on the
scheduler's wait table; `changed` puts the watch on the ring, takes a
full barrier, and wakes the table's key if a waiter is counted
(`WaitCount`). So a change between the call's look and its sleep is seen
by the condition the sleep rereads, or finds the call counted and wakes
it once it sleeps, and a change to a queue nobody waits on takes no lock
of the wait table. A pipe counts its waiters the same way, as each read
and write is a change. The mark also says that a watch is deleted: a delete sets it
with the registry held, which every look holds, so no look begins
between the delete and its return, a deleted watch is never queued
again, and one deleted while on the ring is dropped by the look that
takes it off. So a watch is on the ring at most once, no change it waits
for is lost between a look and a sleep, and no call reports a watch
after the delete of it has returned. `kernel/radix/tla/EventQueue.tla`
checks these.

**No signal is missed by a thread about to wait.** A sender sets the
pending bit and the target thread's `signalled` flag with the process's
POSIX state and the thread's signals locked, and then wakes it. The
thread clears `signalled` and checks for pending signals under the same
two locks before it decides it has nothing to do, and every
interruptible wait's condition includes `sched::interrupted`, which reads
the flag. So a signal sent before the check is seen by the check, and one
sent after it sets a flag the wait's condition reads.

**No armed timer is forgotten.** Setting a timer takes `ARMED`'s lock,
puts the process in the list if it is not there, sets the timer in the
process's POSIX state, and only then lets the list go. `unregister`
takes the same lock and removes the process only if none of its timers is
set. So `unregister` runs either before the setter takes the lock (and
the setter puts the process back) or after it lets go (and sees the
timer set). Before this was so, `unregister` could see no timer, the
setter put the process in (it was already there) and set the timer, and
`unregister` take it out: the timer never fired. The `signal` test's
`rearms` part set and cleared timers 300 times with varying gaps, and
hung on that kernel within a few runs.

A setter that skips its wake does not leave a timer slept through. The
setter moves `CHANGES` and then reads `NEXT_LOOK`; the thread writes
`NEXT_LOOK` and then its wait reads `CHANGES`; both are sequentially
consistent. So either the wait sees `CHANGES` move and the thread looks
again, or the setter sees the time the thread sleeps until and wakes it
if its timer is due sooner.

**No futex wake is lost.** `futex_wait` compares the word and queues the
waiter in one critical section of the bucket's lock; a waker changes the
word and then takes that lock to wake. If the waker's change came before
the comparison, the comparison fails and the waiter returns at once; if
after, the waiter is on the list when the waker looks, and the waker sets
its flag before it wakes the thread. The waiter reads its flag before
each sleep, and a wake that comes between that read and the sleep makes
the sleep return at once (`sched::wake` notes it as pending), so the
waiter either sees the flag or is woken after it sleeps.

**No lock waits for a release that has happened.** A lock waiter reads
`CHANGES` before it takes `TABLE`; every release and every change of a
file's locks moves `CHANGES` and wakes the file's key with `TABLE`
locked. So a release before the waiter's look is seen by the look, and
one after it moves `CHANGES` past the value the waiter's condition
compares.

**Every lock goes with its owner.** Each kind of owner has exactly one
end: a description's last reference drops once (`FileObject`'s drop
calls `description_gone`), and a process finishes once (`finish` calls
`process_gone` for every file). POSIX's extra rule, that closing any
descriptor of a file lets go of the process's locks on it, is applied by
both ways a descriptor closes: `capability.delete` and `exec`'s emptying
of `close_on_exec` slots. The table's lock is a leaf, so these may run
under any other lock, the store's included.

**A cancel acts at a point that did nothing, and is never lost.**
`pthread_cancel` sets the bit before it sends SIGCANCEL. If the stub
reads the bit set, it makes no call. If the bit is set after the read,
the signal comes before the `syscall` instruction (the context is
between the labels and is sent to act), during the wait (which the
kernel rewinds to the instruction, or ends at the end label, where the
caller reads the bit again), or after the call has done its work (the
context is at the end label or past it, so the call's result stands and
the next point acts). The kernel rewinds a call only when it has done
nothing, so a context between the labels never has work to undo.

**A failed exec leaves the caller as it was.** Everything that can fail
(reading and checking the program, finding the interpreter, making the
space, its regions, its stack and start-up page, and charging them)
happens in a space nothing runs in. The caller is touched only after
the last fallible step.

**A write after fork is seen by one side only.** After `fork_into`
every private page is read-only in both spaces with a count of two. The
first write faults; the writer maps a copy and only then lowers the
original's count. The other space can make the original writable in
place only once the count is one, which is after the writer stopped
mapping it, so no page is writable in two spaces unless its region is
shared.

TLC checks the futex argument with `kernel/radix/tla/Futex.tla`: no
waiter sleeps through its wake, a wait ends as woken exactly when a waker
took it off the list, and every wait ends, with a waiter that may be
interrupted at any moment and wakers that take one waiter or several at a
time. It checks the others with a model each, beside it: `Poll.tla`
(three pollers of one or both of two objects: none sleeps while an
object it looks at is ready with no wake on its way, and every poll
ends), `Timers.tla` (two processes setting and turning off their timers
at any moment of the timer thread's look: a set timer's process is
always listed, and every expired timer fires, also when a setter skips
its wake because the thread plans to look in time), `FileLocks.tla`
(three processes locking one of two files: none sleeps while its lock is
free with no wake on its way, and every lock is taken) and
`EventQueue.tla` (two threads waiting on a queue of two watches, one
level-triggered and one with `clear`, each changed twice, and a delete of
either: no waiter sleeps while a watch is on the ring with no wake on its
way, no watch is on the ring twice, none is reported once its delete has
returned, and every change is looked at in the end). Each fails when
its order is broken: the poller counting itself after it looks, or
`changed` reading the count before the change; the setter letting the
list go before it sets the timer, the race above; a setter reading
`NEXT_LOOK` before it moves `CHANGES`, the thread writing `NEXT_LOOK`
after its wait reads `CHANGES`; a waiter reading
`CHANGES` after it looks, or a release waking before it moves
`CHANGES`; a look reading the object before it clears the watch's queued
mark, or a call letting the registry go between taking a watch off the
ring and reporting it.

## Known limits

- A shared writable mapping of a file that a program serves (FUSE) fails
  with ENODEV: the kernel keeps no pages of it. A read-only one is the
  process's copy, and `mprotect` cannot make it writable (EACCES).
- While a file's dirty pages are written to the disk, a first store to
  one of its clean pages waits, as `read` and `write` of the file do.
- `clock_gettime`, and `gettimeofday` and `time` on it, read the clock
  page through the vDSO, without a call, where the kernel shares its
  counter (ADR 0616); a process's or thread's CPU clock is a call.
- An event queue (`kqueue` and `kevent`) differs from BSD's. The `data`
  of a read or write event is 0, where BSD gives the bytes to read, the
  room to write or the connections waiting. The filters are read, write
  and user: timers, signals, processes and files (`EVFILT_TIMER`,
  `EVFILT_SIGNAL`, `EVFILT_PROC`, `EVFILT_VNODE`) fail with EINVAL. A
  watch ends with its description, not when one of the description's
  descriptors is closed, so a description a child still holds after
  `fork` stays watched until the watch is deleted or another description
  is added with its `ident`. `fork` shares the queue, where BSD's
  children do not inherit it. A delete names the watch by its `ident`
  and `filter`, so one whose descriptor has closed is deleted, where BSD
  says EBADF; if its description has gone too, the delete says ENOENT,
  as for a watch the queue does not hold.
- A directory descriptor's path is the one it was opened by, and one from
  before exec has none (ADR 0089); `getcwd` is the C library's string.
- Hard links, named pipes, device nodes and socket names work on tmpfs
  and Btrfs (ADR 0135); FAT and exFAT have none (EPERM). A device node
  opens only the devices with fixed Linux numbers (`null`, `zero`,
  `random`, `urandom`, `kmsg`, `tty`, `ptmx`); others fail with
  ENXIO. Symbolic links work on tmpfs, Btrfs and in the boot archive.
- Files have owners, groups and modes on tmpfs, Btrfs and ext4 (ADR
  0213), which nothing checks until users come later in Phase 13; FAT
  and exFAT keep none and show user 0's 0755: as Linux's, they take a
  `chmod` of permission bits or a `chown` to user 0, which change
  nothing, and refuse any other (EPERM).
- `st_ctim` is the file's change time on tmpfs and Btrfs, and
  `st_mtim` on FAT and exFAT, which keep none (ADR 0135); reading a file
  never changes `st_atim` (ADR 0076).
- CPU time is split between user mode and the kernel by the timer's
  samples, 100 a second, as Linux splits it (`times`, `getrusage`,
  `wait`'s times; ADR 0092); CPU-time timers fire within a tick (10 ms).
- `AF_UNIX` sockets are streams and datagrams, without sequenced
  packets, abstract names or autobind. No System V message queues, POSIX
  message queues or POSIX asynchronous I/O. `epoll`, `eventfd`,
  `signalfd`, `timerfd`, `pidfd_open`, `inotify` and `memfd_create` are
  there (ADRs 0612 to 0615), but the ports are built without them until
  each has a boot test (docs/deferred.md). Linux's `madvise` is not
  declared; `posix_madvise` is advice only.
- mlibc's hard-coded paths outside `/system` stay as they are until the
  phases that bring them: `/bin/sh` for `system`, `popen` and `wordexp`
  (Phase 9 decides where the shell is), `/etc/localtime`, `/etc/hosts`,
  `/etc/resolv.conf` and `/etc/protocols` (Phase 12), `/etc/passwd`,
  `/etc/group` and `/etc/shadow` (Phase 13).
- A thread cancelled in `getaddrinfo` or another resolver call leaves
  the resolver's socket open, until the resolver is redone with
  networking in Phase 12.
- Rust's standard library cannot catch a stack overflow: it needs
  `pthread_getattr_np` for the guard page's place.
- Library search does not yet know bundles' layout (Phase 13).

mlibc 7.0.0 ends the program (SIGABRT, with a line in the kernel log)
when one of these is called, since it has no code for them:

- POSIX option: `getcontext`, `setcontext`, `makecontext` and
  `swapcontext`; `prlimit`; `remap_file_pages`; `semop`; `recvmmsg` and
  `sendmmsg`; `getdomainname` and `setdomainname`; `inet_makeaddr` and
  `inet_netof`; `fgetln` and `tempnam`;
  `pthread_rwlockattr_setkind_np` and `pthread_rwlockattr_getkind_np`.
- glibc option: `adjtimex`, `clock_adjtime` and `ntp_adjtime`;
  `backtrace_symbols`; `parse_printf_format`; `res_query`, `dn_comp` and
  `dn_expand`; `getsgnam_r`; `__freadable`, `__fwritable`, `__freadptr`,
  `__freadptrinc` and `_flushlbf`.
- BSD option: `ether_aton`, `ns_initparse`, `ns_parserr` and
  `ns_name_uncompress`.

A call whose system layer function Radix does not provide fails with
ENOSYS instead. Each is fixed when a port needs it, upstream where it is
general.
