radix-posix(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-posix - POSIX programs on the Radix kernel: the C library, fork and
exec, signals, terminals, pipes, timers, locks and Rust's standard library

# DESCRIPTION

Radix runs two kinds of program. A *native* program is built by its
starter from outside and holds only the capabilities it was given
(*radix-processes*(7)). A *POSIX* program is a C or Rust program written
for Unix: it is linked with the C library, mlibc, and may *fork*, *exec*,
take signals, read a terminal, wait for its children and resolve paths
from a working directory. Both are processes of the same kind, and a
POSIX program holds capabilities too: its file descriptors are
capability slots, and its root directory is the one it was given.

The kernel keeps what must outlive a process or be shared between
processes: the process tree, signals, pipes, pseudo-terminals, timers,
file locks and limits (radix-process(2)'s methods from 11 on,
*radix-signal*(2), *radix-terminal*(2)). The C library's system layer,
_ports/mlibc/sysdeps/radix_, turns each C library call into capability
methods. Radix takes Linux's numbers wherever programs see them: errno
values, signal numbers and frames, *struct stat*, *termios* and *ioctl*
requests, clock numbers and the auxiliary vector.

This page describes the POSIX layer as of Phase 8 of the roadmap. Its
design, with the arguments that no wake-up is lost and that every lock
goes with its owner, is in _docs/design/posix.md_; the decisions are ADRs
0060 to 0075.

# BUILDING PROGRAMS

*ob build* builds the C library and every port (*ob*(1), PORTS) with the
build host's Clang 20, LLD and LLVM tools. It writes a toolchain to
_out/toolchain_:

*x86_64-radix-cc*
	Compiles C for Radix (Linux's x86-64 ABI, with *\_\_radix\_\_* and
	*\_\_dukovo\_\_* defined and Linux's own macros taken away) against
	the C library's headers only, and links a static
	position-independent program by default. *-dynamic* links a program
	whose interpreter is _/system/libraries/ld.so_, on the shared C library;
	*-shared* links a shared library.

_out/toolchain/meson/radix.ini_
	A Meson cross file for programs; the C library has one of its own,
	_radix-libc.ini_.

*x86\_64-radix-ar*, *-ld*, *-nm*, *-objcopy*, *-ranlib*, *-readelf*, *-strip*
	LLVM's tools, under the names build systems look for.

*x86\_64-unknown-radix*
	The Rust target (_userspace/targets/_), with the standard library
	built from the pinned toolchain's *rust-src* into
	_out/toolchain/rust_. Programs on it live in _userspace/programs/_,
	a Cargo workspace of their own.

System programs are static, one file each with nothing to resolve at
start. Bundles may ship private libraries and load plugins with *dlopen*
(see *DYNAMIC LINKING*).

Every program these tools link carries Dukovo's ELF note, in a *PT_NOTE*
segment: a note named "Dukovo" of type 1, whose description is the
version of the system interface. *exec* reads it to tell which system a
program is written for. A program with the note, or whose interpreter is
_/system/libraries/ld.so_, gets Dukovo's system calls; every other
x86-64 program runs as a Linux program, with Linux's (*radix-linux*(7),
ADR 0610). The C
library's start files, _crt1.o_ and _Scrt1.o_, write the note, so
*x86_64-radix-cc* and the Rust target need nothing more; programs in Go
name the dynamic linker; and programs on *libradix*, which has no C
library, get the note from it, which _userspace/link.ld_ keeps.
*ob build* stops, naming each program of the system image or of a bundle
it packs that has neither the note nor the dynamic linker.

# STARTING A PROGRAM

A POSIX program starts from radix-process(2)'s *exec*: in its own
process, which it replaces, or in a process *create* made and nobody has
started, which becomes the caller's child (*posix\_spawn*'s way; Spark
starts POSIX programs so, with *--posix*, see *spark*(8)). *exec* takes a
file capability and a block of arguments, environment and extra strings,
the first of which is the working directory.

The program gets:

- its segments mapped from the file and filled as they are touched, an
  interpreter (*PT_INTERP*) mapped at a random place if it names one,
  or, for a script that starts with *#!*, its interpreter run with the
  script's path, one level deep;
- a stack of *RLIMIT_STACK* bytes (8 MiB by default, 128 KiB to 1 GiB)
  below a random top, laid out as the System V ABI and Linux lay it out:
  arguments, environment and the auxiliary vector;
- the start-up page and the slots every program has (*radix-startup*(2)),
  its root directory in *SLOT_ROOT* (7) and its file descriptors from
  slot 64.

The auxiliary vector has Linux's entries (*AT_PHDR*, *AT_ENTRY*,
*AT_RANDOM*, *AT_EXECFN*, *AT_PAGESZ* and the rest) and two of Radix's:
*AT_RADIX_CWD* (0x52440001), the working directory, and
*AT_RADIX_STARTUP* (0x52440002), the start-up page's address.

Spark gives every POSIX program it starts the environment
*PATH=/system/commands*, *HOME=/*, *TERM=dumb*, *LANG=C.UTF-8* and
*EDITOR=nano*, the root with the read and write rights, and a new
pseudo-terminal as descriptors 0, 1 and 2, whose output it copies to the
kernel log.

# PROCESSES

Each process has a number, which *getpid* returns, and a place in one
process tree: its parent, its process group and its session. A thread's
number comes from the same count, so a process's first thread has the
process's number.

*fork* makes a child that holds its own capability, so it outlives its
parent, with:

- a capability space of the caller's size, with a copy of every
  capability that has the *copy* and *transfer* rights, in the same slot
  with the same slot flags: so every file descriptor, sharing its open
  file description;
- the caller's memory, copy-on-write;
- the caller's signal actions, controlling terminal, limits and file
  mode mask, and the calling thread's signal mask, alternate signal
  stack and scheduling;
- one thread, going on from the call;
- no pending signals, no timers and none of the caller's record locks.

*exec* replaces the program: the caller's other threads stop, the new
address space takes the old one's place, descriptors with *FD_CLOEXEC*
close, handled signals go back to their defaults, POSIX timers are
deleted (interval timers stay) and limits, the mask, the process number
and the working directory carry over. Everything that can fail is done
before the caller is touched, so a failed *exec* returns to a caller
that has lost nothing.

*wait*, *waitpid* and *waitid* take Linux's options and return Linux's
status words, with the CPU time the child used. A process whose parent
has gone, or never had one, is reaped as it ends: there is no process
that adopts orphans. A child is reaped at once too while its parent
ignores SIGCHLD or has *SA_NOCLDWAIT*.

*setpgid*, *setsid*, *getpgid* and *getsid* follow POSIX: a group's
members share a session, a session leader leads its own group, and
process groups exist while they have members. *posix\_spawn* is the C
library's, on *fork* and *exec*; *vfork* is *fork*.

# SIGNALS

Signals have Linux's numbers: SIGHUP 1 to SIGSYS 31, then real-time
signals 32 to 64. A process has one action per signal; each thread has a
mask, its pending signals and an alternate stack (*sigaltstack*). A
signal sent to a process goes to a thread that does not block it.

A thread takes pending signals on its way back to user mode, after any
system call, interrupt or fault. A handler gets the frame Linux's x86-64
handlers get: a *ucontext_t* with every register, the mask and the
alternate stack, the *siginfo_t*, and the extended state (x87, SSE, AVX)
in XSAVE form; returning from it restores what the handler left in the
context. SIGKILL and SIGSTOP cannot be caught, blocked or ignored.

A call that waits fails with EINTR when a signal's handler runs, and is
run again instead when the handler has *SA_RESTART* or no handler ran.
Calls that wait for a time or for a signal (*poll*, *select*,
*nanosleep*, *sigsuspend*, *sigtimedwait* and timed futex waits) are run
again only when no handler ran, as on Linux.

Faults are signals for the thread that faulted: SIGSEGV for memory it may
not touch, SIGBUS for a misaligned access or a file page that cannot be
read, SIGILL, SIGFPE and SIGTRAP. A read of memory that went bad, which
a machine check reports, is SIGBUS with *si_code* *BUS_MCEERR_AR*,
*si_addr* the page and *si_addr_lsb* 12, as on Linux; the page has left
the program's memory, so reading it again is SIGBUS once more. A fault whose signal has no handler or
is blocked ends the process, killed by that signal. A page that finds no
memory ends the process as SIGKILL would.

Real-time signals queue with their values, up to 1,024 per process
(what *RLIMIT_SIGPENDING* says), and are taken lowest number first and
in order within a number. *kill* may signal the caller, its descendants and the
processes that act for the same user and share its session or its resource
domain, which a service's processes do, as do the processes of a
person's sign-ins (EPERM otherwise, ADR 0526). An app's processes signal
only those of the same run of it, and a person's other programs may signal
them; to an app every other call that takes a process's number, such as
*getpgid* and *getpriority*, answers ESRCH for the others (ADR 1481);
*kill(-1, ...)* signals all of those but the caller and process 1.
Tracing (*rtrace*(1)) reaches only the caller's descendants, as Linux's
Yama has it at level 1 (ADR 0214).

Spark, process 1, takes only the signals it has a handler for, as Linux's
init does: the others, SIGKILL and SIGSTOP included, are dropped, and a
write of Spark's to a pipe or socket nobody reads fails with EPIPE
without ending it. A fault it has no handler for still ends it, and with
it the system.

# FILE DESCRIPTORS AND PATHS

File descriptor _n_ is capability slot 64 + _n_. A file capability is an
open file description, with its offset and status flags, so *dup*,
*dup2* and *F_DUPFD* copy the capability and the copies share both;
*FD_CLOEXEC* is the slot's *close_on_exec* flag. The capability space
grows as descriptors are opened, up to the soft *RLIMIT_NOFILE* (1,024 by
default) and never past 4,032 descriptors.

A new descriptor is the lowest free one, which the C library chooses and
the kernel fills once the call has done its work: an *open* that makes a
file makes it first. So that two threads opening at once never choose
the same descriptor, the thread that chose one holds it until the kernel
has filled it, and other threads choose the next.

The C library keeps which descriptors are taken itself, a bit each, so
an *open* makes one system call (ADR 0403). It reads them from the
kernel when the program starts and in a child after *fork*, and marks
them as it opens and closes descriptors. A capability that reaches a
free slot some other way is found when the kernel answers *occupied* to
the call that would fill it, and the C library marks that descriptor
taken and chooses the next. An *open* with *O_CREAT*, or of a named
pipe, can't be done twice, so the kernel keeps its slot from the start,
and a descriptor that another thread receives goes in the next free one
(ADR 1456). A slot emptied some other way, such as by a capability
revoked from outside the program, stays taken until the program closes
it: a new descriptor is then the lowest free one after it, never the
same one twice. A program with the dynamic linker shares
one table between it and the C library, since both open files. Beside
it the C library notes which family each descriptor's socket is of, as
*socket*, *socketpair* and *accept* make them and *dup* and *dup2* copy
them, so that the calls that differ for network and Unix sockets, such
as *connect* and *getsockopt*, ask the kernel at most once for a
descriptor (ADR 0801).

The C library keeps the working directory as a canonical string. It
hands the kernel an absolute path, or a relative one joined to the
working directory, as a path beneath the root directory, and the kernel
works out *.*, *..* and symbolic links; *..* never climbs above the
root. A path relative to a directory descriptor (*openat* and the rest)
goes to the kernel with that directory's capability, beneath which *..*
cannot climb. So the C library notes the path each directory descriptor
was opened by, and a path with *..* in it goes from the root by that
path instead (ADR 0089). *chdir* and *fchdir* check the directory,
learn its canonical path and have the kernel note it for _/processes_
in one call, *radix-directory*(2)'s *enter* (ADR 0800), and keep the
path.

A symbolic link with an absolute target, met beneath a directory
descriptor, goes on from the root as on Linux. The C library opens every
directory with *absolute_links_leave*, so the kernel fails such a walk
with EXDEV; the call is then made again from the root, by the path the
directory was opened by (ADR 0498). A descriptor whose path the C library
does not know keeps EXDEV, and so does an *at* call that fails with it
for another reason, a *rename* or *link* across mounts, which costs one
more system call on that error path. *O_NOFOLLOW*, *AT_SYMLINK_NOFOLLOW*
and the link that is the last name of *unlinkat*, *renameat* and
*readlinkat* are not followed, so they are as they were.

*fstat* of a named pipe opened by its path says what *lstat* of the path
says: *st_dev*, *st_ino*, the mode, owner, group, times and number of
names, and 0 for *st_size*. An anonymous pipe's two ends share one
*st_ino*, and its own size. *fdopendir* of a named pipe's descriptor and
the first *readdir* fail with ENOTDIR. *open* with *O_CREAT* of a path
that ends in */* fails with EISDIR before it looks anything up, whether or
not the name is there; without *O_CREAT* the slash is as before.

*close_range*(first, last, flags) closes each open descriptor from _first_
to _last_, whatever *RLIMIT_NOFILE* says, or with *CLOSE_RANGE_CLOEXEC*
sets *FD_CLOEXEC* on them. *CLOSE_RANGE_UNSHARE* is taken and does
nothing, as no other process shares a program's descriptors. A _first_
above _last_ or any other flag is EINVAL. It goes by the C library's
record of taken descriptors, takes no lock and allocates nothing, so a
child can call it between *fork* and *exec*. A slot filled other than
through the C library, which it has not yet found taken, is left open.

*stat* fills in Linux's *struct stat*: the kind of file, its size, the
blocks it has, its number (*st_ino*), the number of the mount it is on
(*st_dev*), when its contents last changed (*st_mtim*) and when it was
last read (*st_atim*). Reading a file does not change *st_atim*, as with
Linux's *noatime*: it is when the file was made, or what a program set.
*st_ctim* is when the file's names, times or contents last changed on
tmpfs and Btrfs, and *st_mtim* on FAT and exFAT. *st_birthtim* is when the
file was made, or 0 where that is not known (ADR 1452): Linux's *struct
stat* has no such time, and its name, with *st_birthtime* for the seconds,
is FreeBSD's. Rust's *Metadata::created* gives it. *st_nlink* is its number
of names (1 for a directory), and *st_rdev* a device node's number.
*st_mode*'s permission bits, *st_uid* and *st_gid* are what tmpfs, Btrfs
and ext4 keep (ADR 0213). FAT and exFAT keep none, so their files and
directories are user 0's with mode 0755, as Linux's vfat shows them with
its default umask; the boot archive's are user 0's with the modes *ob*
gave them; and the kernel's own trees (*/devices*, */processes*,
*/kernel*) show Linux's usual modes: 0755 for a directory, 0644 for a
file, 0660 or 0666 for a device, 0600 for a pipe and 0777 for a socket;
a terminal's are its own (TERMINALS).

*utimensat*, *futimens* and the older *utime* and *utimes* set a file's
times on tmpfs and FAT, which keeps them in two-second steps and the
last read only to the day, as Linux's vfat does. Times before 1970 fail
with EINVAL, and devices and pipes, which keep no times, with EPERM.
*futimens*, and Rust's *File::set_times*, take a descriptor open to read
too, in the process that opened it; one it was passed or inherited must be
open for writing (EACCES otherwise), where Linux lets the file's owner.

_/devices/fd/_*N* names descriptor _N_, and _/devices/stdin_,
_/devices/stdout_ and _/devices/stderr_ name 0, 1 and 2, as do the same
names in _/dev_, for *open*, *stat* and *access* and their *at* forms;
the shell passes pipes by these names. The C library
gives them: opening one copies the descriptor, as *dup* does, as on the
BSDs, so the copy shares its offset, never has more access than it
(EACCES), and *O_TRUNC* does nothing. A descriptor not open has no name
(ENOENT). _/devices/fd_ itself cannot be listed.

An absolute path goes on from the name of a directory's descriptor, for
every call that takes a path: _/devices/fd/5/data_ is what
*openat*(5, "data") finds. A process that has let go of its root
(*confine*, radix-process(2)) gives such a path to a library that opens
files by name; it finds nothing by any other (ENOENT). *realpath* gives
the path back by the same name (ADR 1403).

*statvfs* and *fstatvfs* say the filesystem's block size and blocks,
and how many files and directories it can hold: a tmpfs one for every
two pages of memory, as on Linux, and the boot filesystem the ones it
has. FAT keeps no count of files, so *f_files* is 0 for it, as for
Linux's vfat. *fstatvfs* takes the descriptor of any file or directory,
and of a pipe, as Linux's does.

*fcntl*'s *F_SETOWN* and *F_SETOWN_EX* name an owner of an open file
description, and *F_GETOWN* and *F_GETOWN_EX* tell it: a thread, a
process, or with a negative number given to *F_SETOWN* a process group,
none at first. Every descriptor that shares the description shares the
owner. It has to be there when it is set (ESRCH), and reads as none
once it has gone. The owner is kept and never signalled. On a directory
descriptor all four fail with EINVAL, and so does *F_SETOWN* of
INT_MIN, which names no process group.

*fopen*, *fdopen*, *freopen*, *fmemopen* and *fopencookie* fail with
EINVAL, before they open or make anything, for a mode that does not
start with *r*, *w* or *a*. Characters after the first that the C
library does not know are left out, as glibc leaves them. *freopen*
keeps the stream's descriptor, as glibc's does: a program that reopens
standard output onto a file gives a program it starts that file as its
descriptor 1. A stream whose descriptor *dup2* replaces with a pipe goes
on reading and writing it, as in glibc: *fflush* does not fail on it, and
*fseek*'s ESPIPE does not set its error indicator.

# PIPES AND POLL

*pipe* and *pipe2* make a kernel pipe of 64 KiB. Writes of up to
*PIPE_BUF* (4,096) bytes go in whole, never mixed with other writers';
longer ones go in as room comes. With no writer left, an empty pipe
reads as its end; a write with no reader left raises SIGPIPE and fails
with EPIPE. *O_NONBLOCK* makes either end fail with EAGAIN instead of
waiting.

A pipe holds 64 KiB until *fcntl*'s *F_SETPIPE_SZ* changes it. The size
is rounded up to a power of two, to a page at least and to 1 MiB at
most (EPERM past that), and a pipe does not shrink below the bytes it
holds (EBUSY). What it holds stays in order, and a writer that waited
for room, and *poll*, see the room a larger pipe gives. *F_GETPIPE_SZ*
says the size, of either end and of a named pipe; any other descriptor
is EBADF. A pipe's buffer is kernel memory that no resource domain is
charged for (ADR 0497).

*poll* and *ppoll* take *struct pollfd* as it is. Pipes, sockets and
terminals say when they can be read or written, or have hung up; other
files are always ready. *select* and *pselect* are the C library's, on *poll*.
*POLLRDHUP* says a stream socket's reading side has been shut, by its
peer or itself.

*epoll_create1*, *epoll_ctl* and *epoll_wait* (_<sys/epoll.h>_) are
Linux's, on the kernel's event queue: an epoll descriptor is a queue, and
each registration its *poll* watch of a descriptor (ADR 0612). *EPOLLET*,
*EPOLLONESHOT* and *EPOLLEXCLUSIVE* work as on Linux; an epoll descriptor
can watch another, up to five deep (ELOOP past that, and for a loop, ADR
1402), but not a file or directory (EPERM). At most 32 watch the same one, or 4
if that one watches another itself (EINVAL).

The kernel's own files are Linux's too, each a descriptor that *read*,
*poll* and *epoll* take (ADR 0613): *eventfd* (_<sys/eventfd.h>_), a
counter that 8-byte writes add to and reads take; *timerfd_create*,
*timerfd_settime* and *timerfd_gettime* (_<sys/timerfd.h>_), a timer on
*CLOCK_REALTIME*, *CLOCK_MONOTONIC* or *CLOCK_BOOTTIME* whose reads count
its expiries, with *TFD_TIMER_CANCEL_ON_SET*; *signalfd* (_<sys/signalfd.h>_),
whose reads take the calling thread's pending signals of its mask as
*struct signalfd_siginfo*; and *pidfd_open*, *pidfd_send_signal* and
*waitid*'s *P_PIDFD* (_<sys/pidfd.h>_), a process's file, readable once it
has exited. *memfd_create* makes a file in memory that no directory holds,
which *fcntl*'s *F_ADD_SEALS* seals (ADR 0614). *inotify_init1*,
*inotify_add_watch* and *inotify_rm_watch* (_<sys/inotify.h>_) watch files
and directories, as on Linux (ADR 0615); a process may have made 128 that
are still open, and *inotify_init1* is EMFILE past that.

*kqueue* and *kevent* (_<sys/event.h>_, as the BSDs declare them, with
*struct kevent* and *EV_SET*) watch many descriptors at once on the
kernel's event queue (*radix-event-queue*(2)), which radix-process(2)'s
*create* makes. *kqueue* returns a queue in the lowest free descriptor.
*kevent* makes its changes in order, then waits up to its timeout (as
long as it takes for NULL, not at all for {0, 0}) for events; it is a
cancellation point when it may wait, and a caught signal ends the wait
with EINTR. A watch is named by its _ident_ and _filter_ (a queue holds
one for each pair): *EVFILT_READ* and *EVFILT_WRITE* watch a descriptor
that *poll* can wait for, and *EVFILT_USER* an event of the program's
own, which *NOTE_TRIGGER* makes ready. The flags are those the BSDs'
manual pages for *kqueue* give: *EV_ADD*, *EV_DELETE*, *EV_ENABLE*,
*EV_DISABLE*, *EV_ONESHOT*, *EV_CLEAR*, *EV_DISPATCH* and *EV_RECEIPT*,
with *EV_ERROR* in an event for a change that failed (its error number
is _data_) and *EV_EOF* for a descriptor that has hung up or failed. A
wait costs the watches that changed or are ready, not the ones that only
wait, however many there are. Radix differs from the BSDs in these ways:

- The _data_ and _fflags_ of a read or write event are 0, where the BSDs
  give the bytes to read, the room to write or the connections waiting.
- The filters are those three. *EVFILT_TIMER*, *EVFILT_SIGNAL*,
  *EVFILT_PROC* and *EVFILT_VNODE* fail with EINVAL.
- A watch belongs to the open file description its descriptor named when
  it was added, and ends when that description goes, which is when the
  last descriptor of it in every process is closed. Closing one of
  several descriptors of it (after *dup* or *fork*) does not end the
  watch, as with Linux's *epoll*, where the BSDs end it. A watch also ends
  when it is deleted, when a oneshot watch is reported, and when its
  _ident_ is added again for a descriptor that holds another description.
- *EV_DELETE* removes a watch whether or not its descriptor is still
  open, where the BSDs fail with EBADF for a closed one. It fails with
  ENOENT when the queue holds no such watch, and when the description
  has gone.
- A file or a directory, which is always ready, cannot be watched:
  *EV_ADD* fails with EPERM, as Linux's *epoll_ctl* does. Another event
  queue can, for reading alone: it can be read while *kevent* on it would
  return an event. At most five queues stand one above the other, and none
  watches itself through others (ELOOP, ADR 1402). At most 32 watch the same
  one, or 4 if that one watches another itself (EINVAL).
- *fork* shares the queue, as it shares an *epoll* descriptor on Linux;
  the BSDs do not inherit a kqueue. *kqueue* sets no close-on-exec flag:
  *fcntl* does.
- A user event with *EV_CLEAR* forgets its flags and value when it is
  reported, as it forgets that it was triggered.

# SOCKETS

Sockets are *AF_UNIX* stream, datagram and sequenced packet sockets and
*AF_INET* stream (TCP) and datagram (UDP) sockets (*NETWORK SOCKETS*,
below), as *socket*, *socketpair* and *accept* make them, with
*SOCK_NONBLOCK* and *SOCK_CLOEXEC* if asked.
Each connection is a pipe's buffer each way (*radix-process*(2)'s
*socket_pair*). *read*, *write*, *send*, *recv*, *sendto*, *recvfrom*,
*sendmsg* and *recvmsg* move bytes, with *MSG_DONTWAIT*, *MSG_NOSIGNAL*
and *MSG_WAITALL*; *MSG_MORE* is taken and does nothing. Up to
*PIPE_BUF* bytes of one send go in whole. *shutdown* shuts one way or
both, for every descriptor of the socket. *fstat* says *S_IFSOCK*.

*bind* gives a socket a name, a file of the socket kind on tmpfs, which
lasts until it is removed (EADDRINUSE if a file has the name; EPERM on
FAT, which keeps no such files); opening it fails with ENXIO. *listen*
has a named socket take connections, with a backlog of up to 4,096, and
*connect* connects to the name: it waits while the backlog is full, or
fails with EAGAIN on a non-blocking socket, and fails with ECONNREFUSED
once no socket listens there. *accept* and *accept4* take the
connection that has waited longest. *getsockname*, *getpeername*,
*recvfrom* and *accept* give a socket's name as it was bound, or an
unnamed *AF_UNIX* address. *getsockopt* answers *SO_TYPE*, *SO_DOMAIN*,
*SO_PROTOCOL*, *SO_ERROR*, *SO_ACCEPTCONN*, *SO_RCVBUF*, *SO_SNDBUF*,
*SO_RCVTIMEO*, *SO_SNDTIMEO*, *SO_PASSCRED* and *SO_PEERCRED*, which gives the process at the other
end, and the user and group it acted for, as they were when the
connection was made: for the connecting end, when the other began to
listen. A pair of datagram sockets has the process that made it at each
end. A datagram socket that is not of a pair has no process to give: it
answers process 0 and, as Linux does, no user and no group (the largest
*uid_t* and *gid_t*), never user 0. *SO_RCVTIMEO* sets the most time a
receive or an *accept* of a local socket of any kind waits, and
*SO_SNDTIMEO* the most a send or a *connect* does: one that waits longer
fails with EAGAIN, or returns what it sent, and one that a signal handler
interrupts fails with EINTR, *SA_RESTART* or not, as on Linux (ADR 1449).

*AF_UNIX* datagram sockets keep each datagram whole (*SOCK_DGRAM*,
protocol 0). *socketpair* makes two, each connected to the other. A
named one is made with *bind*, as a stream socket is, and sent to by name
with *sendto* and *sendmsg*, from a socket with a name or none; *connect*
to a name sets where *send* goes and the only socket the datagrams are
taken from, may be done again, and with *AF_UNSPEC* as the address
forgets the peer. Either throws away the datagrams that wait. A name
that is a stream socket's fails with EPROTOTYPE, one with no file with
ENOENT, and a file that is no socket's name, or a socket that has gone,
with ECONNREFUSED; a socket connected to another is sent to with EPERM.
A connected socket whose peer has gone is told with ECONNREFUSED once,
and then is not connected (ENOTCONN). A datagram is 0 to 212,960 bytes
(EMSGSIZE above that). A socket's queue takes up to 512 datagrams and
212,992 bytes of them, one datagram always going into an empty queue;
a send to a full one waits, a signal ends the wait, and with
*O_NONBLOCK* or *MSG_DONTWAIT* it fails with EAGAIN. A receive takes
one datagram, whatever the buffers and *MSG_WAITALL* say: what they have
no room for is lost, which *recvmsg* says with *MSG_TRUNC* in the
message's flags, and a receive given *MSG_TRUNC* returns the datagram's
whole size. *MSG_PEEK* leaves the datagram. *recvfrom* and
*recvmsg* give the sender's name, or an address of length 0 if it has
none. *FIONREAD* is the size of the next datagram. *poll* says a socket
is readable while a datagram waits and once it is shut for reading, and
a connected one writable while its peer's queue has room for another
datagram and at most a quarter of its bytes taken, as Linux says while a
socket has sent at most a quarter of its buffer. A datagram socket's
*SO_RCVBUF* and *SO_SNDBUF* are 212,992.
*shutdown* works on a socket that is not connected: a send on one shut
for writing, or to one shut for reading, fails with EPIPE and raises no
SIGPIPE, and a receive on one shut for reading, once its datagrams are
gone, returns 0, or fails with EAGAIN if it does not wait. A datagram
socket neither listens nor accepts (EOPNOTSUPP), and its peer closing
does not end its receives.

*AF_UNIX* sequenced packet sockets (*SOCK_SEQPACKET*, ADR 0633) are
stream sockets that keep the bounds of each send: they are made, named,
connected and accepted as stream sockets are, and give *SO_PEERCRED* as
they do; *SO_TYPE* says *SOCK_SEQPACKET*. A stream socket and a
sequenced packet socket do not connect to each other (EPROTOTYPE).
Each send is one record of 0 bytes or more, which goes whole or waits:
a send waits for room for the whole record, or fails with EAGAIN, and a
record of more than 65,536 bytes, what each way of the connection holds,
fails with EMSGSIZE (Linux takes up to 212,960). Each way holds at most
512 records. A receive takes one record, whatever the buffers and
*MSG_WAITALL* say: what they have no room for is lost, which *recvmsg*
says with *MSG_TRUNC* in the message's flags, and a receive given
*MSG_TRUNC* returns the record's whole size. *MSG_PEEK* leaves the
record. A receive into no bytes takes a record; *read* of no bytes takes
none. An empty record is received as 0 with the connection still open,
and the end of the connection is 0 too, even without waiting, as on
Linux: *POLLRDHUP* tells them apart. Descriptors passed with
*SCM_RIGHTS* ride with their record, an empty one too, and come with it
even when it is cut short. A send to an end that is gone or shut for
reading fails with EPIPE and, as on Linux, raises no SIGPIPE; one with
no connection fails with ENOTCONN. *sendto*'s address is not asked, and
*MSG_EOR* changes nothing. *FIONREAD* is every byte that waits. *poll*
says a socket is readable while a record waits, an empty one too, and
writable while what waits for its peer is at most a quarter of 65,536
bytes and fewer than 512 records, as Linux says while a socket has sent
at most a quarter of its buffer. *SO_RCVBUF* and *SO_SNDBUF* are 65,536.

*SO_PASSCRED*, on a socket of either kind, has each *recvmsg* put a
*SCM_CREDENTIALS* message of a *struct ucred* first in its control
buffer: the process that sent a datagram, and its user and group, as
they were at the send; a stream's is the connection's peer, as
*SO_PEERCRED* gives it. Descriptors have the room it leaves, as on
Linux. A control buffer with no room for it loses it, and *MSG_CTRUNC*
says so.
*sendmsg* accepts a *SCM_CREDENTIALS* message of the caller's own
process, user and group, and fails with EPERM for any other, and with
EINVAL for one of another size; the receiver gets the kernel's record of
the sender either way.

*sendmsg* passes up to 253 descriptors of files and directories with
*SCM_RIGHTS*, which ride on the first byte it sends; one with no bytes
sends nothing. A receive stops before a byte that brought descriptors,
so the receive that starts there gets them, in the lowest free
descriptors, closed by exec with *MSG_CMSG_CLOEXEC*. *recvmsg* closes
those its control buffer has no room for and says so with
*MSG_CTRUNC*; *read* and *recv* close them all. At most 1,024
descriptors are on their way each way at once (ETOOMANYREFS). Sockets
are passed, of either family and kind, listening ones too; a datagram
carries its descriptors with it, even with no bytes. A socket that
could hold itself open, which no process could then close, is not
passed (ETOOMANYREFS, ADR 0525): one with a socket not yet received in
a queue it reads, and one sent into a queue it reads, as the other end
of a connection over that connection. *MSG_PEEK* leaves the bytes it
gets for the next receive, and the descriptors riding on them come to
it as copies, as on Linux (ADR 0341).

*AF_INET* sequenced packet sockets fail with ESOCKTNOSUPPORT, as Linux's
do without SCTP, Linux's abstract names and *MSG_OOB* with EOPNOTSUPP,
and control messages other than *SCM_RIGHTS* and *SCM_CREDENTIALS* with
EINVAL. Families other than *AF_UNIX*, *AF_INET* and *AF_INET6* fail
with EAFNOSUPPORT.

## NETWORK SOCKETS

*AF_INET* sockets are the kernel's TCP and UDP (ADR 0183). A program
reaches the network only through the network capabilities it was given
(*radix-network*(2)), in the eight slots from *SLOT_NETWORK*, which last
through *fork* and *exec*; Spark gives a service those its file asks for
(*spark*(8)). *socket*, *bind*, *connect*, *sendto* and *sendmsg* to an
address try each capability in turn, and fail with EACCES when none
allows the call: one with the send right connects out to any address
and sends datagrams anywhere, one with the receive right binds to the
ports of its range and listens there. A program given none fails to
make a network socket at all. A socket that connects or sends unbound
is bound to a port the kernel picks, from 49152 to 65535; one that
listens unbound is bound to such a port through a capability with the
receive right first, as Linux binds it. A *bind* of a TCP socket to port
0 goes through a capability with the receive right too, one whose range
holds every port the kernel may pick if there is one, so *listen* after
it works. Listening on a picked port needs the receive right on that
port, as on a named one (ADR 0415).

*connect* waits for the connection, or on a non-blocking socket fails
with EINPROGRESS, after which *poll* says the socket is writable once
it is made and *SO_ERROR* says how it went; connecting again says
EALREADY until then, and EISCONN once connected. A connection to a port
no one listens on fails with ECONNREFUSED. *connect*, *sendto* and
*sendmsg* to all zeros, 0.0.0.0 or ::, reach this machine, as on Linux:
the address the socket is bound to, else 127.0.0.1 or ::1. A connected
UDP socket bound to any address is named by *getsockname* with the
address it sends to its peer from (ADR 0355). A listening socket holds as
many connections as its backlog on each interface, up to 128, being made
or waiting for *accept*; a SYN that comes when it holds that many, or
faster than it makes room, is not answered, so its client sends it again
a second later, as when a Linux listener's queue is full (ADR 0494).
Each TCP socket has 64 KiB each way as it is made. Each of the two buffers
doubles, up to 4 MiB, when the connection goes faster than it lets it, and
goes back to 64 KiB once the connection was quiet for a minute, or for a
second when memory is short. All longer buffers take an eighth of memory at
most (ADR 0679). Each UDP socket has 64 KiB and 16 datagrams each way. Each interface holds up to 16,384 sockets, and
ENOBUFS says it holds that many. A TCP connection closed by its program
holds no buffers in TIME-WAIT. A TCP connection over the loopback interface passes
its bytes straight into the other end's buffer, so while it does, it
holds 64 KiB each way, the receiver's, and a writer waits for the
reader once that is full. A datagram is sent and received whole: *sendmsg*
gathers its buffers into one, *recvmsg* spreads one over its buffers,
and what has no room is lost: *recvmsg* says so with *MSG_TRUNC* in
_msg_flags_, and *MSG_TRUNC* as a flag of *recv*, *recvfrom* or
*recvmsg* returns the datagram's whole size, as on Linux (ADR 0496).
*recvfrom* and *recvmsg* give a datagram's
sender, and no address for a stream. *MSG_PEEK* leaves a stream's bytes
or a datagram where they were, for the next receive (ADR 0341); with
*MSG_WAITALL* it waits for some bytes, not for all. *getpeername* on a
socket whose non-blocking *connect* is still waiting finds the
connection once the other end has accepted it, and one whose connection
was reset or closed both ways fails with ENOTCONN, as on Linux.
*MSG_OOB* fails with EOPNOTSUPP: urgent data is not sent.

*getsockopt* and *setsockopt* take *SO_REUSEADDR* (kept, changing
nothing), *SO_KEEPALIVE*, *SO_BROADCAST*, *SO_BINDTODEVICE*, *SO_RCVBUF*
and *SO_SNDBUF* (the sizes now, which cannot be set), *SO_RCVTIMEO*, *SO_SNDTIMEO*,
*TCP_NODELAY*, *TCP_KEEPIDLE*, *TCP_KEEPINTVL*, *TCP_KEEPCNT* and
*IP_TTL*, and since ADR 0496 *SO_LINGER*, *TCP_QUICKACK* and
*SO_OOBINLINE*. A *close* with *SO_LINGER* on and 0 seconds resets the
connection, sending RST and throwing away what was not sent, as on
Linux; with more seconds the linger is kept and read back, but *close*
returns at once and the connection ends in the background, as with it
off. A *close* of a stream socket with bytes received and not read
resets the connection too, as does a byte that reaches a connection
after its *close*: no one is left to read it. The other end's writes
then fail with EPIPE at once, and its reads with ECONNRESET unless the
reset came after the end of the stream, as on Linux (ADR 0355).
*TCP_QUICKACK* acknowledges at once instead of up to 10 ms later,
and stays set until it is turned off. *SO_OOBINLINE* is kept and read
back: urgent data always comes inline, as with it set on Linux. A datagram to a broadcast address, 255.255.255.255 or its
network's, fails with EACCES unless *SO_BROADCAST* is set, as on Linux.
*SO_BINDTODEVICE* takes an interface's name, or an empty one for none,
and keeps the socket's packets on that interface (ADR 0190); set it
before a stream socket connects or listens, or it fails with EINVAL. A
datagram socket bound to a card with no address sends from 0.0.0.0 and
receives what is broadcast to the card, as a DHCP client needs. Sockets
bound to different interfaces before their *bind* may share its port,
one an interface, as on Linux, where one bound to none holds the port
alone (ADR 0191); one that shares its port cannot then change its
interface (EINVAL). At most 64 sockets share ports at once, across the
machine.
*if_nametoindex*, *if_indextoname* and *if_nameindex* read the
interfaces' names and numbers from _/kernel/class/net_
(*radix-sysfs*(5)); *getifaddrs* is not there yet. Keep-alive
probes go as on Linux: after 7,200 seconds of quiet, then 75 seconds
apart, and 9 unanswered reset the connection. TCP's congestion control
is CUBIC, its loss recovery uses SACK, and PAWS drops segments with old
timestamps. *getsockopt* also answers *SO_TYPE*, *SO_DOMAIN*, *SO_PROTOCOL*,
*SO_ERROR* and *SO_ACCEPTCONN*. *SOCK_RAW* fails with EPERM, and control
messages with EOPNOTSUPP.

The ICMP and ICMPv6 errors that come back about what a UDP or ping
socket sent reach it as on Linux (ADR 0345): a router's "time exceeded"
(EHOSTUNREACH), a machine's "port unreachable" (ECONNREFUSED), and the
other "destination unreachable", "packet too big" and "parameter
problem" errors, each to the socket whose port, address, interface and
peer match it best. A connected socket without *IP_RECVERR* learns of
the hard ones, as "port unreachable": its next *recv* or *send* fails
with that error, once, *poll* says *POLLERR* until then, and
*SO_ERROR* takes it too. With *IP_RECVERR*, or *IPV6_RECVERR* for an
IPv6 socket, every error is kept too, up to 32, for *recvmsg* with
*MSG_ERRQUEUE*: it gives what the error quotes of the datagram past its
UDP header, or of the echo request from its ICMP header, where it was
sent as the address, *MSG_ERRQUEUE* in *msg_flags*, and a control
message *IP_RECVERR* (*IPV6_RECVERR*) holding a *struct
sock_extended_err* of _<linux/errqueue.h>_ and the address of the
router or machine that said it (*SO_EE_OFFENDER*). Turning the option
off throws away the errors kept. *IP_TOS* and *IPV6_TCLASS* take only
0, the type of service every packet has.

# TERMINALS

Opening _/devices/ptmx_, or the same device at _/devices/pts/ptmx_, as
Linux's devpts has it, makes a pseudo-terminal and gives the opener its
master side; *grantpt*, *unlockpt* and *ptsname* give the terminal side,
_/devices/pts/N_, which lasts until the master goes and hangs it up. The
terminal belongs to the user and group the opener acts for, with mode
0600, as devpts makes one with no *gid=*: Dukovo has no *tty* group. Its
owner changes the mode, as *mesg*(1) does, and root gives it away, by its
name or through either side. So nobody else opens it by its name, and
*authd*(8) gives the terminal a service made for a session to who signed
in. A PC's serial ports, _/devices/ttyS_*N*, and a virtio console's are
root's with mode 0600, until someone signs in there; the serial ports of
USB, _/devices/ttyUSB_*N* and _/devices/ttyACM_*N*, are anyone's (0666).
Between
the two is POSIX's general terminal interface as Linux's N_TTY line
discipline behaves: canonical lines with their editing characters, echo,
the signal characters (^C SIGINT, ^\\ SIGQUIT, ^Z SIGTSTP), *IXON* flow
control, CR and NL translation both ways, *VMIN* and *VTIME*, and window
sizes with SIGWINCH. Settings are Linux's *struct termios*, and the
requests are Linux's *ioctl* numbers for what POSIX's terminal calls do:
*TCGETS* to *TCSETSF*, *TCXONC*, *TCFLSH*, *TIOCSCTTY*, *TIOCNOTTY*,
*TIOCGPGRP*, *TIOCSPGRP*, *TIOCGSID*, *TIOCGWINSZ*, *TIOCSWINSZ*,
*FIONREAD*, *TIOCGPTN* and *TIOCSPTLCK* (*radix-terminal*(2)).

As on Linux, typing the terminal has no room for waits: a write to the
master blocks, or with *O_NONBLOCK* stops short or fails with EAGAIN,
until a read makes room, and the master polls writable only while typing
would be taken. The signal, flow and editing characters need no room.
In canonical mode only typing past a line that fills the input, with no
complete line before it, is dropped, since no read could take it.

A terminal may be the controlling terminal of one session: the first one
its leader opens without *O_NOCTTY* while it has none, or one it asks for
with *TIOCSCTTY*. A background process of the session that reads it gets
SIGTTIN, and one that writes it with *TOSTOP* set, or changes its
settings, SIGTTOU, as job control needs. _/devices/tty_ opens the caller's
controlling terminal. When the session leader ends, or the master goes,
the foreground group gets SIGHUP and SIGCONT.

There is no terminal for the console in the kernel: *consoled*, in
Phase 9, holds a master for each virtual terminal.

# CLOCKS, SLEEPING AND TIMERS

*clock_gettime* reads Linux's clocks by Linux's numbers: *CLOCK_REALTIME*
from the hardware's wall clock, *CLOCK_MONOTONIC* and *CLOCK_BOOTTIME*
from the scheduler's clock, their *\_COARSE* and *\_RAW* forms, and
*CLOCK_PROCESS_CPUTIME_ID* and *CLOCK_THREAD_CPUTIME_ID*. While the
machine sleeps (*power*(8)) *CLOCK_MONOTONIC* stands still with every
sleep and timer on it, as on Linux, and *CLOCK_BOOTTIME* and
*CLOCK_REALTIME* go on; what fell due on those ends at the wake. Every clock
counts in nanoseconds. Nobody may set the clock yet (*clock_settime*
fails with EPERM). The real-time, monotonic and boot-time clocks are read
without a system call, through the vDSO that *exec* maps into every
program (*radix-vdso*(7)), and so are *gettimeofday* and *time*.

*nanosleep* and *clock_nanosleep* sleep as timed futex waits, and tell
how long was left when a signal ends them. *alarm* and *setitimer*'s
three timers (*ITIMER_REAL*, *ITIMER_VIRTUAL* and *ITIMER_PROF*) send
SIGALRM, SIGVTALRM and SIGPROF; *timer_create*'s timers run on the
real-time, monotonic, boot-time and process CPU clocks, signal the
process or one thread, or start a thread (*SIGEV_THREAD*), and count
overruns while their signal waits. One kernel thread runs every timer. A
CPU-time timer fires within 10 ms of when it is due.

*pthread_getcpuclockid* and *clock_getcpuclockid* give the ids of a
thread's and a process's CPU-time clocks, which *clock_gettime* and
*clock_getres* take like those above. The ids are glibc's:
*(~number << 3) | 2* for a process and *(~number << 3) | 6* for a thread,
negative numbers, for a number below 2^28 (ENOENT otherwise); number 0
is the calling process or thread. *clock_gettime* reads the clock of a thread of the
calling process and of any process that is there, and fails with EINVAL
for a thread of another process, one that has ended, and a process that
has been waited for. *clock_getcpuclockid* of a process that is not
there is ESRCH. The resolution is 1 ns (ADR 0497).

# THREADS

*pthread_create* starts a thread in the same process
(radix-process(2)'s *start*), with its thread-local storage set up by the
C library. Locks, condition variables and *pthread_join* sleep on
futexes (radix-address-space(2)'s *futex_wait* and *futex_wake*). A
futex in memory several processes map, such as a *MAP_SHARED* mapping
from before a *fork*, is the same futex in each, so process-shared
mutexes, condition variables and semaphores (*PTHREAD_PROCESS_SHARED*,
*sem_init* with _pshared_ set) work across processes. *pthread_setname_np* names a thread in up to
15 bytes, as Linux allows, and the kernel log and the debugger show the
name. *gettid* returns the thread's number.

*pthread_cancel* is deferred, as POSIX has it: the thread ends at the
next cancellation point it waits in or comes to, before the call there
has done anything, and nowhere else; its cleanup handlers run, last
pushed first, then its keys' destructors. The points are POSIX's: the
calls that may wait (*read*, *write*, their vector and positioned forms,
*send*, *recv* and their kin, *accept*, *connect*, *poll*, *ppoll*,
*select*, *pselect*, the sleeps, *pause*, *sigsuspend*, *sigwait*,
*sigtimedwait*, *sigwaitinfo*, the waits for children, *sem_wait*,
*sem_timedwait*, *pthread_cond_wait*, *pthread_cond_timedwait*,
*pthread_join*, *F_SETLKW* and *F_OFD_SETLKW*, *tcdrain* and *system*),
*open*, *openat*, *creat*, *close*, *fsync*, *fdatasync*, *msync* and
*pthread_testcancel*. As on musl, stdio, *popen*, *pclose*, *opendir*,
*closedir* and the mutexes are none. A cancel that comes while a signal
handler runs ends the wait the handler interrupted once it returns there.
A *system* whose thread is cancelled kills its command and waits for it;
SIGINT and SIGQUIT stay ignored while any thread's command runs, as on
glibc. *PTHREAD_CANCEL_ASYNCHRONOUS* ends the thread wherever it runs.

# SCHEDULING AND LIMITS

*nice*, *setpriority*, *sched_setscheduler* and *sched_setparam* set a
thread's policy (*SCHED_OTHER*, *SCHED_BATCH*, *SCHED_IDLE*, *SCHED_FIFO*,
*SCHED_RR*), real-time priority (1 to 99) and nice level (-20 to 19),
which the scheduler carries out (*radix-scheduling*(7)). As on Linux
they belong to threads, and a process's number names its first thread.
*PRIO_USER* names the threads of every process that acts for a user.
A thread starts with its maker's scheduling. Changing another process
needs what *kill* needs; asking for more of the CPU follows Linux's rules
for a process without privileges: a nice level down to 20 less
*RLIMIT_NICE*, and real-time policies up to *RLIMIT_RTPRIO*. Both are 0
by default, so a process can only lower itself.

*setrlimit* and *getrlimit* keep Linux's sixteen limits with Linux's
defaults; *fork* copies them and *exec* keeps them. A hard limit can
only be lowered. The kernel enforces *RLIMIT_STACK*, *RLIMIT_NICE*,
*RLIMIT_RTPRIO* and *RLIMIT_FSIZE*, and the C library *RLIMIT_NOFILE*.
The others are kept for programs to read, and enforce nothing yet.
*umask* is kept and inherited, and applied by the kernel (see USERS).

A write that would make a file longer than the soft *RLIMIT_FSIZE* goes
in as far as the limit, and one that starts at the limit sends the
caller SIGXFSZ, which ends it unless it ignores or catches the signal,
and fails with EFBIG. So does *ftruncate* to a size past it. Pipes,
sockets and terminals have no size and are not limited. A write that
appends reads the end of the file just before it writes (ADR 0497).

*prlimit* reads and sets the limits of any process the caller may
signal, which is what *kill* needs (EPERM otherwise, and ESRCH for a
process that is not there, or for an app one that is not of the same run
of it). Another process's *RLIMIT_NOFILE* can be
read and not set (EPERM): the C library keeps that limit in the process
itself. *sched_getaffinity* and *sched_setaffinity* of a negative
number are ESRCH.

# FILE LOCKS

*flock* locks a whole file for an open file description. *fcntl*'s
*F_SETLK*, *F_SETLKW* and *F_GETLK* lock ranges of bytes for the process,
and *F_OFD_SETLK*, *F_OFD_SETLKW* and *F_OFD_GETLK* for an open file
description, as Linux's do; *lockf* is built on them. Whole-file locks
meet only each other, and range locks of both kinds meet each other.
Locks are advisory: they never stop a read or a write.

A process's range locks go when it closes any descriptor of the file or
ends, and a fork's child has none of them; a description's locks go with
its last descriptor. A lock in the way fails with EAGAIN, or with
*F_SETLKW* and *flock* without *LOCK_NB* is waited for until it goes or a
signal comes. A process lock that would wait in a cycle of processes
waiting for each other's locks fails with EDEADLK instead.

# MEMORY

*mmap* of anonymous memory makes a region whose pages are made, zeroed,
the first time the program touches them, and charged to its process's
resource domain. After a *fork* private pages are shared copy-on-write
and *MAP_SHARED* ones stay shared, including those first touched after
the *fork*. A private *mmap* of a file gives the process its own copy of
the file's pages, filled as they are touched; a shared one is described
below. *mprotect* and *munmap* work as on Linux, and
*posix_madvise* takes advice. Linux's *madvise* takes Linux's: with
*MADV_DONTNEED* or *MADV_FREE* the pages go, and a page of private
anonymous memory reads as zeros when touched again (*radix-address-space*(2)'s
*forget*); the rest is advice. There is no program break:
*malloc* maps memory, and *sbrk* fails. Each thread keeps a few freed
blocks of each size up to 4 KiB for its next *malloc*, as glibc's
tcache does, and, as glibc, ends the process with SIGABRT on a double
*free* of a block it keeps or on a write to a kept block's link to the
next. A block above 32 KiB is a mapping of its own. The last four of
those that were freed, of up to 16 MiB together, are kept with their
pages for the next *malloc* of their size or a little less, so *free*
does not give their memory back at once. There are no huge pages, and
<sys/mman.h> has no *MAP_HUGETLB*; *mmap* given Linux's number for it
fails with ENOMEM, or EINVAL for a file, as on Linux when none is
reserved.

## SHARED MAPPINGS OF FILES

A *MAP_SHARED* mapping of a file is the file's own pages in memory, which
*read*, *write* and every other shared mapping of the file, in any
process, use too: each sees at once what another stored. Writing needs a
descriptor open for writing, and *mprotect* cannot add it later (EACCES).
What a program stores goes to the disk by itself within seconds, in no
order between pages, and is safe from a power failure once *msync* with
*MS_SYNC*, or *fsync* of the file, has returned 0; *MS_ASYNC* and
*MS_INVALIDATE* have nothing to do, as on Linux. If a page could not be
written, it is kept, and each *msync* and *fsync* fails until it could.

The first store to a page since the page was last written to the disk
sets the file's modification time and takes the room the page needs, as
*write* does, so a store can get SIGBUS where *write* would fail with
ENOSPC, EDQUOT or EROFS. A page past the file's end gets SIGBUS too, and
the rest of its last page reads as zeros and never reaches the disk. A
mapping keeps the file, and its filesystem mounted, after the descriptor
is closed and the name removed. Its pages are not charged to the
process's resource domain, as they can go from memory at any time and
come back from the file.

A file of a filesystem that a program serves (FUSE) has no such pages: a
shared mapping that may be written fails with ENODEV, and another is a
private copy.

## SHARED MEMORY

*/dev/shm* (*/devices/shm*) is a memory filesystem, as Linux's tmpfs
there, with room for half the machine's memory. *shm_open* opens a file
in it, and every *MAP_SHARED* mapping of that file, in any process, is
the same memory, which *read* and *write* reach too. A mapping past the
file's end gets SIGBUS, page by page as on Linux; *ftruncate* to a
smaller size takes the pages past the new end from every mapping, and
growing the file again gives zeros. A file opened for reading alone maps
for reading alone. The filesystem holds files and hard links, not
folders or symbolic links.

Each *open* of */devices/memory/new* makes a memory file with no name
(ADR 0851), as Linux's *memfd_create* does: a file as those of
*/dev/shm*, which only the descriptor the open returned reaches, and the
processes it is handed to, and which takes seals as one *memfd_create*
makes with MFD_ALLOW_SEALING does. It belongs to the user that opened it, with
mode 0600, and is gone with its last descriptor and mapping. Its pages
are charged to the resource domain of the program that made it, not to
the room of */dev/shm*: a *write* that its limit refuses fails with
ENOSPC, and a page touched through a mapping gets SIGBUS, in whichever
process touched it. A service has the file, and a bundle's program in
its sandbox too, which has no */dev/shm*; a service that holds a class
of devices in place of _/devices_ has neither (*service.toml*(5)).

Named semaphores (*sem_open*, *sem_close*, *sem_unlink*) are files
*sem.*_NAME_ there, which each process maps once however often it opens
them.

System V shared memory (*shmget*, *shmat*, *shmdt*, *shmctl*) and
semaphores (*semget*, *semop*, *semtimedop*, *semctl*) are Linux's: keys,
numbers, permissions, *IPC_RMID* while attached, *SEM_UNDO*, and their
errors. The memory filesystem on */devices/shm* keeps them, so a
program whose root has none, in a view, gets ENOSYS. *shmctl* and
*semctl* take *IPC_STAT*, *IPC_SET* and *IPC_RMID*, and *semctl* every
per-semaphore command and *GETALL* and *SETALL*; *IPC_INFO*, *SHM_INFO*,
*SEM_INFO*, and *SHM_STAT* and *SEM_STAT*, which take an index, fail
with EINVAL. A *semop* waiting when a signal is handled fails with EINTR,
whatever *SA_RESTART* says, as on Linux. *radix-directory*(2) has the
calls under them.

# LOCALE

Programs start in the C locale, as POSIX says. *setlocale(LC_ALL, "")*
with Spark's *LANG=C.UTF-8* gives the C.UTF-8 locale: UTF-8 characters
with Unicode 16's classes and case mappings, compiled from glibc's locale
data into _/system/libraries/locale/C.utf8_. Asking for any other locale fails
until Phase 12 brings named locales and time zones; until then local
time is UTC.

# DYNAMIC LINKING

mlibc's dynamic linker is _/system/libraries/ld.so_ and the shared C library
_/system/libraries/libc.so_; LLVM's C++ runtime, with libc++abi and libunwind
in it, is _/system/libraries/libc++.so.1_ (ADR 0919). A dynamically linked program's libraries are
looked for in the run path of the object that needs them, where
*$ORIGIN* is that object's directory, then in *LD_LIBRARY_PATH* and
_/system/libraries_. *dlopen*, *dlsym*, *dlclose*, constructors, and
thread-local storage in libraries opened later, all work. System
programs never use it; bundles (Phase 13) may.

# RUST

Rust programs build with plain Cargo for *x86\_64-unknown-radix*
(*target_os = "radix"*, *target_family = "unix"*,
*target_env = "mlibc"*) and use the whole standard library: files and
their locks, directories, threads, processes and pipes, time,
environment, panics that unwind, and backtraces with symbols. The
*libc* crate's Radix module is checked against the C library's headers
after every build: every type's size and alignment, every field's
offset, every constant, and every function, which the C library must
define and declare with the same parameters and result.

# USERS

Files have owners, groups and permission bits (ADR 0213). *open*,
*mkdir*, *mknod*, *mkfifo* and *bind* give what they make the mode asked
for less the *umask*, which the kernel keeps for each process and applies
itself; it belongs to the caller's user and group, or to the directory's
group if the directory has the set-group-ID bit, which a new directory
takes too. *chmod*, *fchmod*, *fchmodat*, *chown*, *fchown*, *lchown* and
*fchownat* change them, and a *chown* takes a file's set-user-ID bit away,
and its set-group-ID bit if its group may run it, as Linux does.
*fchmodat* with *AT_SYMLINK_NOFOLLOW* on a symbolic link fails with
EOPNOTSUPP. On FAT and exFAT, which keep none, a change of permission
bits alone, or to user 0 and group 0, is taken and changes nothing, as
on Linux, so that *cp -p* and *tar* can copy to them; any other fails
with EPERM.
*fchmod*, *fchown* and *fsetxattr* take a descriptor open to read as
*futimens* does, in the process that opened it (EACCES otherwise).

Every process acts for a name: a user, a group and other groups
(*radix-names*(2), ADR 0214), which *getuid*, *geteuid*, *getgid*,
*getegid* and *getgroups* give. A process gets it from the one that made
it, by *fork* or *posix_spawn*, and keeps it through *exec*; only a holder
of the names capability starts a process with another, as sign-in will
(Phase 13b.5). There is no setuid: *setuid*, *setgid*, *setgroups* and
their kin succeed when they change nothing and fail with EPERM
otherwise. Everything Spark starts acts for root, user 0 and group 0.

The kernel checks owners, groups and modes as Linux does (the second
gate): searching a directory needs its execute bit, reading or writing
a file its read or write bit, listing a directory its read bit, and
making, removing or renaming in a directory its write and execute bits
(in a sticky one, only the owner of the file or of the directory removes
or renames a file); a hard link needs the file's owner, or its read and
write bits, as Linux's *fs.protected_hardlinks* has it. Each fails with
EACCES. Only the owner changes a file's mode or sets its times to given
values, and to its own groups its group (EPERM otherwise); giving a file
to another user needs the bypass right. *exec* needs an execute bit,
and, unlike on Linux, a file the caller may read. *access* and
*faccessat* ask the same through *check_access* (*radix-directory*(2)).
A process whose root has the bypass right, as everything Spark starts
has, passes all of it but for running a file with no execute bit, as
Linux's root does. *opendir* and *chdir* need the directory's read and
execute bits, as on Linux; a directory opened with *O_PATH* needs
neither. A directory's descriptor sent to a process that acts for another
user reads beneath the directory as who opened it, and *openat* to write,
*mkdirat*, *unlinkat*, *renameat* and the like through it are EACCES,
though that process might do so by the path.

A file may have an access list too (ADR 0256), which gives other users
and groups by name their own permissions, as Linux's POSIX ACLs do:
the kernel reads it for anyone but the owner, while the mode's group
bits are not all zero, and the group bits are the list's mask. A
directory's default list is what a file or directory made in it takes,
in place of the umask. *setxattr*, *getxattr*, *listxattr*,
*removexattr* and their *l* and *f* forms keep Linux's extended
attributes: *user.* names on files and directories, changed with write
permission (in a sticky directory, by its owner); *trusted.* names,
which need the bypass right to see or change; *security.* names,
changed with it; and the lists, *system.posix_acl_access* and
*system.posix_acl_default*, in Linux's *posix_acl_xattr* form, changed
by the owner. Linux's limits and errors hold: ENODATA for a name a file
has not, ERANGE for a buffer too short or a name past 255 bytes, E2BIG
for a value past 64 KiB, EOPNOTSUPP for another namespace or a
filesystem that keeps none, as FAT and exFAT. tmpfs, Btrfs and ext4
keep them, Btrfs and ext4 as Linux keeps them on the disk;
*getfacl*(1) and *setfacl*(1) show and change the lists.

A process's root may be a view (*radix-directory*(2), ADR 0215): a
directory the kernel makes, with directories, files and device nodes
attached at its names, as a mount namespace of bind mounts is on Linux.
Each is at its real path, and nothing past them is there. *..*, *getcwd*,
*realpath* and symbolic links work across its entries as in any tree, and
*..* at its root stays there. What was attached without the write right,
and the view's own directories, fail writes with EROFS, and *statvfs*
says *ST_RDONLY* there; *mount* beneath a view fails with EOPNOTSUPP, and
*sync* syncs each attached place's filesystem. A session's view will give
it a */tmp* of its own (Phase 13b.5).

There are no login records yet, so *getlogin* fails and *logname* finds
no login name.

# TESTS

The *posix* boot test (*ob*(1)) boots with *--posix --network
/system/tests/posix/run*: Spark runs the test runner on a
pseudo-terminal, with Spark's own network capability. The runner makes
a session of its own with the terminal as the controlling one and runs
each test as a shell runs a job, in a process group of its own, in the
foreground. The tests are:

*hello*, *fork*, *exec*, *signal*, *pipe*, *socket*, *datagram*, *seqpacket*, *inet*, *poll*, *events*, *tty*, *job*, *time*, *files*, *locks*, *shm*, *thread*, *cancel*, *spawn*, *limits*, *format*, *strings*
	C programs in _userspace/posix_, one per area. *inet* runs TCP and
	UDP over the loopback interface, makes 300 connections in a row, more
	than the interface has sockets, and checks that a child with no
	network capability cannot make a network socket (EACCES), one that
	may only connect out cannot bind or listen, and one that may only
	listen on a range of ports cannot connect out. *format* holds
	*printf*, *strtod*, *scanf*, *strftime* and the time conversions to
	1,461 answers generated with glibc 2.39. *datagram* makes *AF_UNIX*
	datagram sockets as pairs and by name, checks their limits, how they
	shut down, the descriptors, sockets and credentials that ride on a
	datagram, and that sockets in flight leave nothing behind when
	closed. *seqpacket* makes *AF_UNIX* sequenced packet sockets and
	checks that each record is kept whole, cut short with *MSG_TRUNC*,
	empty, or too large, the descriptors that ride with a record, a
	named one that listens and accepts, the end, and *poll*. *shm*
	shares memory across processes: files in _/dev/shm_
	opened by name, their sizes and SIGBUS, files with no name from
	_/devices/memory/new_, process-shared and named
	semaphores, and System V segments and semaphore sets with their
	counts, waits, undos and removals. *events* makes event queues and
	checks the descriptors they take and refuse, a change's errors and
	receipts, level, edge, oneshot, dispatch and disabled watches on pipes
	and sockets, user events, the threads and signals that end a wait,
	timeouts, what a watch holds across *close*, *dup2* and *fork*, *poll*
	on a queue, and a thousand watches at once. *strings* checks the
	C library's string functions at every alignment and length against
	plain loops, with each buffer against pages that fault on any
	access, so that a read or write past its end is caught.

*library*
	The C library's corners, as glibc 2.39 has them: allocations near
	the top of memory and on large alignments, a null *environ*,
	*popen*, message catalogs, the functions mlibc had left
	unfinished, stacks a thread's creator gives it, new threads'
	signal masks, and those CPython's test suite found: *writev* and
	*readv* with no buffers, the signals' descriptions, *pathconf*'s
	errors, the log mask of *syslog*, *fma*'s signed zero, *dladdr* in
	a static program, service names and IPv6 scopes in *getaddrinfo*,
	and the semaphore and terminal name limits of *sysconf*.

*dynamic*
	A program with a private library found through *$ORIGIN*, and a
	plugin it opens with *dlopen*.

*std-test*
	The test of Rust's standard library.

*utilities*
	The ported utilities as scripts use them, through the links in
	_/bin_: uutils' core utilities, *find* and *xargs*, GNU grep, sed,
	diff and patch, awk, bc, the compressors and their scripts, the
	archivers, *file*, *jq*, mandoc's tools and ncurses', each given
	text on its standard input and checked for what it writes and its
	exit status; the editors and the terminal tools typed at on a
	pseudo-terminal; *tmux*; *git*, in repositories on this computer;
	the shell by each of its names; and every
	program's manual page and completion file.

*admin*
	The native administration tools (*systools*(1)) as administrators
	and their scripts use them: ps, top, pgrep, pkill and kill on
	children it starts and stops; who, w, users and uptime; free,
	vmstat and df; renice, ionice and taskset, set on children and
	inherited through *exec*; lsof on a file it holds; rtrace on a
	command, its children and a running process; dmesg and
	_/devices/kmsg_; xxd, hexdump, hd, column and tree against what the
	Linux tools write; script, watch and pidstat; shutdown and service
	through Spark; and the _/processes_ files they read (*radix-proc*(5)).

*commands*
	Every program in _/system/commands_ was run by *utilities* or *admin*,
	which note each program they run in _/tmp/posix-commands_; Spark
	and consoled, which other boot tests run, are the exceptions. A
	new program fails this test until a test runs it.

*shell*
	The shell, *nukesh*(1): the scripts of its test suite, each giving
	what bash gives, or dash for those run as _/bin/sh_; then the shell
	at a pseudo-terminal, with its plain line reader and with its line
	editor, typed at: commands, completion, history, *^C*, and jobs
	stopped with *^Z* and brought back with *fg*.

*libc*
	mlibc's own test suite: every one of its 135 tests that apply to
	Radix (_ports/mlibc-tests/build.sh_ says why each other is left
	out). *libc:*_name_ runs only test _name_, with its output.

*libc-test*
	The musl project's tests of C libraries: every one of its 114
	functional and regression tests that apply to Radix
	(_ports/libc-test/build.sh_ says why each other is left out).
	*libc-test:*_name_ runs only test _name_, with its output.

*lua*
	Lua 5.4.7's own test suite, run as its *all.lua* runs it for users.

*libuv*
	libuv 1.53.0's own test suite: its 472 tests, those of what Radix
	does not do skipped, each with its reason
	(_ports/libuv/patches/0002-radix-tests.patch_).
	_/system/tests/libuv/run_ _name_ runs only test _name_.

*tree-sitter*
	The tree-sitter 0.27.3 library with its JSON grammar: whole, piecewise
	and incremental parses, a text with a mistake in it, and a query.

*libgit2*
	libgit2 2.0.0's own test suite: the 468 tests of its utility code and
	the 3,400 of the library that need no network. It skips, as on Linux,
	those of other systems, of files of gigabytes, and of what root is
	never refused. _/system/tests/libgit2/run_ *-s*_suite_ runs only the
	library's suites whose names begin with _suite_, as *-scheckout*.

A test prints *<name>: every check passed* and exits with 0, or prints
each check that failed and exits with how many did. The runner prints
*posix: <test> passed* or *FAILED* for each and *posix: N of M tests
passed*; the boot test fails on any failure.

# LIMITS

- *AF_UNIX* sockets are streams and datagrams, with no sequenced
  packets, abstract names or autobind, and a socket is not passed when
  that could make it hold itself open; network sockets are TCP, UDP and
  ping sockets, without *MSG_OOB*. Hard links, named pipes (*mkfifo*),
  device nodes (*mknod*) and socket names work on tmpfs and Btrfs, not
  on FAT or exFAT (EPERM); a device node opens only the devices with
  fixed Linux numbers (*radix-files*(7)). Symbolic links work on tmpfs,
  Btrfs and in the boot archive, not on FAT or exFAT.
- A directory descriptor from before exec has no path: *..* above it
  and an absolute symbolic link beneath it fail with EXDEV, and *fchdir*
  to it with ENOSYS. One whose directory was moved while it was open
  still goes by the old path for all three.
- An ICMP error keeps at most 128 bytes of what it quotes. TCP sockets
  do not hear ICMP errors yet, and redirects and source quenches are
  the stack's, never a socket's.
- A shared writable mapping of a file that a program serves (FUSE) fails
  with ENODEV.
- On NTFS a store into a hole of a sparse or compressed file takes no room
  for the page at once, so a full disk shows at the next *msync* or *fsync*
  (ENOSPC). On a full ext4 disk a store to a page that is written back
  already fails (SIGBUS), and a *write* over it (ENOSPC), also where the
  file has its blocks.
- A *poll* waits for a change anywhere, so many pollers on a busy system
  wake for each other's changes. An event queue does not: a change
  reaches only the queues that watch it.
- No System V message queues, POSIX message queues or POSIX
  asynchronous I/O
  (Radix's own is its rings, *radix-ring*(2)).
- The ports are built without *epoll*, *eventfd*, *signalfd*, *timerfd*
  and *memfd_create* until each has a boot test of its path over them.
- CPU time is split between user mode and the kernel by the timer's
  samples, 100 a second, as on Linux, so a program that runs for less
  than a tick may show all its time as one or the other.
- Rust's standard library cannot catch a stack overflow yet (it does not
  ask *pthread_getattr_np* where the stack is); the program ends with
  SIGSEGV instead.
- Calls mlibc leaves "not implemented" end the program with a message
  in the kernel log. _docs/design/posix.md_ keeps the list.

# SEE ALSO

*radix-process*(2), *radix-signal*(2), *radix-terminal*(2),
*radix-file*(2), *radix-directory*(2), *radix-address-space*(2),
*radix-startup*(2), *radix-errors*(2), *radix-processes*(7),
*radix-files*(7), *radix-linux*(7), *radix-scheduling*(7),
*radix-vdso*(7), *spark*(8), *ob*(1)
