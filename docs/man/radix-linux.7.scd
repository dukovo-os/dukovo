radix-linux(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-linux - Linux programs on the Radix kernel: which programs run as
Linux programs, the calls they are given, and how each is served

# DESCRIPTION

Radix runs x86-64 programs built for Linux unchanged: a program linked
with glibc or musl, a Rust program for a Linux target, a Go program for
_linux/amd64_. A static one runs anywhere; a dynamically linked one runs
where its loader and libraries are, as in the view *linux*(1) gives it,
which has glibc and the common libraries from the Linux base bundle. Such
a program makes its system calls with Linux's numbers, and the kernel
serves them with a table of Linux's calls (ADR 0610).

Each Linux call ends in a method the program could call itself, on a
capability in its own slots: a file's *read*, a directory's *open*, its
process's *fork*, its address space's *map_anonymous*. The table finds
the slot a call means, turns Linux's arguments into the method's, and
turns the method's answer into Linux's. A Linux program therefore has the
same authority, and meets the same checks, as a Dukovo program started
in its place with the same slots.

# WHICH PROGRAMS RUN AS LINUX PROGRAMS

*exec* decides from the main program's ELF file. The program gets
Radix's own system calls if a *PT_NOTE* segment holds Dukovo's note (the
name "Dukovo", type 1, the interface version 1 as its description) or if
its interpreter is _/system/libraries/ld.so_. Every other x86-64 program
runs as a Linux program. Dukovo's toolchain writes the note into every
program it links (*radix-posix*(7), BUILDING PROGRAMS), and *ob build*
fails if a program of the system image or of a bundle would run as Linux.

The choice is the process's, made at each *exec* and kept by *fork*. A
Linux program may run a Dukovo program and the other way round; each
gets its own calls.

# STARTING

A Linux program starts as Linux starts one: its arguments, environment
and auxiliary vector on the stack, with no start-up page. The auxiliary
vector gives the process's user and group numbers (*AT_UID*, *AT_EUID*,
*AT_GID*, *AT_EGID*), the processor's features as Linux gives them
(*AT_HWCAP*, CPUID leaf 1's EDX; *AT_HWCAP2* 0), the largest signal frame
(*AT_MINSIGSTKSZ*), *AT_SECURE* 0, 16 random bytes, the page size, the
path the program was run by, and the vDSO's address (*AT_SYSINFO_EHDR*,
*radix-vdso*(7)).

*uname* says *Linux*, release *6.1.0-dukovo*, version *#1 SMP Dukovo*
with Dukovo's version, machine *x86_64*, and the name and NIS domain of
the host name in the program's *SLOT_HOST* (*radix-host-name*(2)), as a
container's are; a program that holds none sees the machine's name as
_/system/settings/hostname_ holds it, and the domain *(none)*.
*sethostname* and *setdomainname* change the host name the program holds,
for every program that holds it, with CAP_SYS_ADMIN inside its user map
and the host name's write right, and are EPERM otherwise (ADR 0634).

# CALLS

The number is in rax and the arguments in rdi, rsi, rdx, r10, r8 and r9;
the result, or a negated error number, comes back in rax, and every other
register as it went in but rcx and r11. A method's error becomes the
error number Dukovo's C library gives for it, unless Linux answers the
call otherwise. A call a signal interrupts fails with EINTR or runs again
as Linux's would, *SA_RESTART* included.

The table has Linux's calls for files and descriptors, paths and
directories, processes and threads, memory, signals and interval timers,
futexes, clocks and sleeping, System V shared memory and semaphores,
sockets, *poll*, *select* and *epoll*, the kernel's own files, file watches, identities, limits and scheduling,
*seccomp* (below), and *getrandom*. A number it does not know is ENOSYS, as on
a Linux too old for the call, unless the program has linuxd (below).

Some calls are refused for good, as Linux refuses a program without the
privilege: *io_uring_setup*, *bpf*, *perf_event_open*, *ptrace*,
*kexec_load* and the module calls are ENOSYS; *mount*, *umount2*,
*pivot_root*, *reboot*, *swapon*, *swapoff*, *settimeofday* and
*clock_settime* are EPERM, and so are *sethostname* and *setdomainname*
for a program that may not change a host name (above), as is a
*clone* that asks for a new namespace.

# CALLS LINUXD ANSWERS

A program that *linux*(1) runs has, in its slot 57 (*SLOT_LINUX*), an
endpoint that linuxd receives on (*linuxd*(8), ADR 0618). A call the
table does not know, a *socket* of a family the kernel does not have
(*AF_NETLINK*), and a socket call on a descriptor that is no socket of
the kernel's (a netlink socket, which is a file of linuxd's) go there as
a call: its number and its six arguments. The thread that receives it
takes a capability to the call with the process's *forwarded_call*
(*radix-process*(2)), reads and writes the caller's memory and gives and
takes its descriptors through it (*radix-linux-call*(2)), and replies
with the call's result. The capability reaches the caller only while the
call lasts. A signal cuts short a call still waiting to be received, as
any call that waits; one linuxd has taken runs to its answer. A program
without the endpoint gets what the table answers.

# PATHS AND THE WORKING DIRECTORY

The kernel keeps a Linux program's working directory, as an absolute path
with no links (ADR 0611). An absolute path is resolved from the process's
root directory capability, a relative one from the working directory, and
one given with a directory descriptor from that directory. *exec* keeps
the working directory when a Linux program runs a Dukovo program, and the
other way round.

The kernel answers a process's own links in _/proc_ itself (ADR 0620):
_/proc/self/exe_, _cwd_, _root_, _fd/_*n* and _ns/_*name*, the same beneath
_/proc/thread-self_ and _/proc/_*its number*, and _/dev/fd/_*n*,
_/dev/stdin_, _/dev/stdout_ and _/dev/stderr_, when the path is absolute
and ends with the link. *readlink* gives the program's path as *exec* was
given it, the working directory, _/_, or a descriptor's path, *pipe:[*_n_*]*,
*socket:[*_n_*]* or *anon_inode:[*_kind_*]*. A call that follows the link
(*open*, *stat*, *access*, *execve*) goes to the program, the working
directory or the root by its path, and to a descriptor as the descriptor
itself: an *open* of one is a copy of its capability with the access the
open asks for, which it must have (EACCES), sharing its description, as
Linux shares a pipe's. Any other process's links, and these met part way
through a path, are linuxd's _/proc_'s.

The links of _/proc/self/ns_ (ADR 0634) read *kind:[*_id_*]*: *pid* and
*pid_for_children* give the process's number space's id, *user* its user
map's, *uts* its host name's, *ipc* the id of the memory filesystem its
System V calls reach, *mnt* the id of the view that is its root, as under
*linux run* and in a container, and *cgroup* its resource domain's, when
it has one of its own, and Linux's fixed id of the machine's namespace
otherwise, as *net*, *time* and *time_for_children* always do: *net*
until a later step of Phase 18 gives a container a network of its own. An *open* of one gives a file whose inode
number is the id, read only; its *ioctl*s *NS_GET_NSTYPE*,
*NS_GET_OWNER_UID*, *NS_GET_USERNS* and *NS_GET_PARENT* answer as Linux's
for a namespace whose parent is out of sight, and *setns* with one takes
only a namespace the process is in.

A container's _/proc_ and _/sys/fs/cgroup_ are linuxd's too, from
*linuxd serve --container* (*linuxd*(8)): _/proc_ lists the processes in
the container's number space by the numbers the Linux table gives its
programs, *status*'s *Uid*, *Gid*, *NStgid*, *NSpid* and *NSpgid* are
the container's, the folder of a process has *uid_map*, *gid_map* and
*setgroups* from its user map, _/proc/sys/kernel/hostname_ and
_domainname_ are the host name object's, and the cgroup files are the
container's resource domain.

# DESCRIPTORS

Descriptor _n_ is the process's slot 64 + _n_, as for a Dukovo program,
and a new descriptor is the lowest free one below *RLIMIT_NOFILE*.
*O_CLOEXEC* and *FD_CLOEXEC* are the slot's close-on-exec flag. A
directory's listing cursor is its open description's offset: *getdents64*
gives "." and ".." first, and *lseek* moves the cursor.

# MEMORY

*mmap*, *munmap*, *mprotect* and *brk* map, unmap and protect through the
address space's methods; a page may not be both writable and executable,
and asking for both is EACCES, but for the private anonymous memory of a
program given memory.jit, as *linux run --allow-jit* gives it (ADR 0624,
*radix-jit*(2)): there a JIT compiler, such as Node.js's V8, writes and
runs its code. A file's pages and shared memory are never writable and
executable, memory.jit or not. A process keeps memory.jit through *fork*
and *execve*. *madvise* with *MADV_DONTNEED* or
*MADV_FREE* lets go of private anonymous pages, which read as zeros when
touched again (*radix-address-space*(2)'s *forget*). *mremap* is the
address space's *remap* (ADR 0629): it shrinks a mapping, grows it where
the pages after it are free, and with *MREMAP_MAYMOVE* moves it, to the
place *MREMAP_FIXED* names or one of its own, taking its pages with it
without copying them, so that the C libraries' *realloc* of a large block
copies nothing. *MREMAP_DONTUNMAP* leaves the old place of private memory
mapped and empty, and an old size of 0 maps shared memory a second time.
*memfd_create* makes a file in memory that no directory
holds, which *fcntl*'s *F_ADD_SEALS* seals (ADR 0614).

*shmget*, *shmat*, *shmdt*, *shmctl*, *semget*, *semop*, *semtimedop* and
*semctl* are System V IPC's, kept by the memory filesystem of the
program's _/dev/shm_, or of the machine's _/devices/shm_ when its root has
no _/dev/shm_, as Dukovo's C library keeps them (ADR 0490, ADR 0634):
under *linux run* and in a container the run's own, so that its keys
are its own, as an IPC namespace's are. A root with neither has none,
and the calls are ENOSYS. *shmctl* and *semctl* show the owners as the
program's user map shows them, and the processes by the numbers it
knows them by; in a user map, *IPC_SET* changes the mode alone, and a
change of owner or group is EPERM.
*SHM_LOCK* locks nothing, as no segment is ever swapped out, and sets
the *SHM_LOCKED* bit alone; *SHM_EXEC* without *SHM_RDONLY* is EACCES.
Message queues (*msgget*, *msgsnd*, *msgrcv*) are ENOSYS.

# PROCESSES AND THREADS

A thread's number is the kernel's, and a process's first thread has the
process's number. In a number space (*radix-number-space*(2), ADR 0631),
as a container's processes are, a process and its threads have the
numbers the space gave them, and the first process there is 1: *getpid*,
*gettid*, *getppid* (0 for a parent outside the space), *kill*, *tgkill*,
*rt_sigqueueinfo*, *wait4*, *waitid*, *getpgid*, *getsid*, *setpgid*,
*prlimit64*, *getpriority*, *setpriority*, the *sched_* calls,
*pidfd_open* and a signal's *si_pid* take and give the caller's numbers,
and a number its space has not given is ESRCH. Orphans go to process 1,
which takes only the signals it has a handler for, and SIGKILL and
SIGSTOP only from outside; when it ends, the rest of the space is killed.
*clone* makes a thread when it shares memory, files,
the file system's state and signal handlers, and a process when it shares
none of them; *CLONE_SETTLS* and the three thread-number words work as on
Linux. *vfork* gives the child a copy of the memory, and the parent waits
until the child has run *exec* or begun to end.

*futex* waits and wakes with bit sets and absolute deadlines on the
monotonic or the real-time clock, and requeues (*FUTEX_CMP_REQUEUE*) and
wake-ops (*FUTEX_WAKE_OP*) as Linux does; the priority inheritance
operations are ENOSYS. When a thread ends or runs *exec*, the kernel walks
the robust list *set_robust_list* named and marks each lock the thread
held *FUTEX_OWNER_DIED*, waking a waiter, so the next locker of a robust
mutex gets EOWNERDEAD (ADR 0617).

*prctl*'s *PR_SET_PDEATHSIG* and *PR_SET_CHILD_SUBREAPER* are kept in the
kernel's process tree, as on Linux: a process gets its signal when its
parent ends, sent as *kill* from the parent would be, and the orphans of
a subreaper's descendants become its children, an ended one told to it
with SIGCHLD and waited for as its parent would have.

# SIGNALS

Signals, masks and actions are Linux's numbers and records, and a
handler runs on Linux's *rt_sigframe*, which *rt_sigreturn* restores.

# IDENTITIES

A process acts for the user and the group it was started with, and for
the other groups the account has, and keeps them: Radix has no
set-user-ID. *setuid*, *setresuid*, *setgid*, *setgroups* and the others
succeed when they would change nothing and fail with EPERM when they
would. *capget* gives root every capability, effective and permitted, and
another user none, and *capset* may only set them to what they are; the
bounding set that *prctl*'s *PR_CAPBSET_READ* reads has every capability.

# SOCKETS, POLL AND TERMINALS

*AF_UNIX* and *AF_INET*/*AF_INET6* sockets end in the socket's own
methods. The kernel reads a call's records, such as an address, the
descriptors of *SCM_RIGHTS* and a *poll* array, into its own memory and
gives the program's buffers to the socket as they are: the buffers of
one *sendmsg* or *recvmsg* are one send or one receive, so a datagram is
never cut in pieces, and no call maps memory into the program. A Unix
socket's *SCM_CREDENTIALS* is the sender's process number and identity,
and *SO_PEERCRED* is the peer's.

*SOCK_SEQPACKET* makes an *AF_UNIX* sequenced packet socket, a stream
socket whose connection keeps the bounds of each send (ADR 0633), with
Linux's rules: a send is one record, of 0 bytes or more, and a receive
takes one, whatever *MSG_WAITALL* says, losing what the buffers have no
room for, which *recvmsg* says with *MSG_TRUNC* in *msg_flags*; with
*MSG_TRUNC* asked for, it returns the record's whole length. An empty
record and the end of the connection both read as 0. *read* of no bytes
takes no record, and *recv* of none takes one. *SCM_RIGHTS* descriptors
ride with their record. A record larger than 65,536 bytes, what each way
holds, fails with EMSGSIZE (Linux's limit is 212,960 bytes), and a send
to an end that is gone or shut fails with EPIPE and raises no SIGPIPE.
The address *sendto* and *sendmsg* are given is not asked, as Linux's
*unix_seqpacket_sendmsg* drops it. *SO_TYPE* says *SOCK_SEQPACKET*, and
*connect* to a stream socket's name, or a stream socket's to its name,
fails with EPROTOTYPE. *AF_INET* and *AF_INET6* sequenced packet sockets
fail with ESOCKTNOSUPPORT, as on Linux without SCTP. *radix-posix*(7)
says the rest.

*poll* and *select* wait in the native *poll*; *ppoll* and *pselect6*
take a signal mask for the wait.

An epoll descriptor is an event queue (*radix-event-queue*(2)), and each
registration its *poll* watch of a descriptor: *EPOLLET*, *EPOLLONESHOT*
and *EPOLLEXCLUSIVE* are the watch's options, and *EPOLLWAKEUP* is
dropped, as for a program without *CAP_BLOCK_SUSPEND*. An epoll
descriptor cannot watch another (EINVAL), nor a file or directory
(EPERM). A signal ends *epoll_wait* with EINTR (ADR 0612).

# THE KERNEL'S OWN FILES AND WATCHES

*eventfd2*, *timerfd_create*, *signalfd4* and *pidfd_open* (and
*clone*'s *CLONE_PIDFD*) give files of the kernel's own, which *read*,
*write*, *poll*, *epoll* and *close* take as any file (ADR 0613). A timer
file runs on *CLOCK_REALTIME*, *CLOCK_MONOTONIC* or *CLOCK_BOOTTIME*; the
alarm clocks are EPERM, as for a program without *CAP_WAKE_ALARM*.
*pidfd_send_signal* and *waitid*'s *P_PIDFD* name a process by its file,
and *pidfd_send_signal* and *rt_sigqueueinfo* queue a record's value as
*sigqueue* does, with the caller as its sender;
*pidfd_getfd* is EPERM, as *ptrace* is. *inotify_init1*,
*inotify_add_watch* and *inotify_rm_watch* watch files and directories
(ADR 0615); a watch is of the file, not its path, as on Linux.

A terminal's *ioctl* requests have Linux's numbers and go to the
terminal's native *control*. *TCGETS* and the *TCSETS* calls move the
first 36 bytes of the native settings, which are Linux's *struct
termios*; the speeds follow *c_cflag*'s baud bits.

# SECCOMP

A Linux program may limit its own calls with *seccomp*(2) or *prctl*'s
*PR_SET_SECCOMP* (ADR 0623). A filter is a classic BPF program, checked
as Linux checks it, that runs on each call of the thread before the call
is made, the calls linuxd answers included; of a chain of filters the
strictest value wins. *ALLOW* and *LOG* make the call; *ERRNO* fails it
with the data as its errno, at most 4095; *TRAP* sends SIGSYS with
*si_code* SYS_SECCOMP, *si_errno* the data and *si_call_addr*,
*si_syscall* and *si_arch*, and ends the process if SIGSYS is blocked,
ignored or has no handler; *USER_NOTIF* and *TRACE* fail the call with
ENOSYS; *KILL_THREAD* ends the thread with SIGSYS (the process, if it is
the last), and *KILL_PROCESS* or an unknown action ends the process.
Strict mode allows *read*, *write*, *exit* and *rt_sigreturn*, and ends
the thread with SIGKILL for any other call.

A filter needs *PR_SET_NO_NEW_PRIVS* first (EACCES without it), as for a
Linux program without *CAP_SYS_ADMIN*. Threads, *fork* and *execve* keep
a thread's filters; *SECCOMP_FILTER_FLAG_TSYNC* gives every thread of the
process the caller's chain, or answers the number of a thread that
cannot take it (ESRCH with *SECCOMP_FILTER_FLAG_TSYNC_ESRCH*). A chain
holds at most 32,768 instructions, counted as Linux counts them (ENOMEM
past that). A listener for *USER_NOTIF* is not made: the flags that ask
for one, and *SECCOMP_GET_NOTIF_SIZES*, are EINVAL. A filtered program
may not *execve* a Dukovo program (EACCES), as the filter would not
follow it. A Dukovo program that starts a Linux one, such as a container
runtime's helper, gives it a filter with *radix-process*(2)'s
*exec_filter* (ADR 0634): the program's first thread starts under it,
before its first instruction. The exec is EACCES for a Dukovo program,
and for a process in no user map without *no_new_privs*, which
*exec_filter* can give it, as *seccomp*(2) asks. A process in a user map
needs neither *no_new_privs* nor CAP_SYS_ADMIN: a set-ID program it runs
changes only its ids inside the map, which the process's maker could set
itself with *set_credentials*. Refusals are logged on the kernel log's
*seccomp:* lines, at most ten in five seconds.

# NOT YET

A later step of Phase 18 brings the rest of the namespaces: a program
makes none of its own and joins no other's, so those calls are ENOSYS or
EPERM, as above, and *setns* takes only its own. The other gaps are rows of
_docs/deferred.md_.

# SEE ALSO

*radix-posix*(7), *radix-processes*(7), *radix-containers*(7), *radix-files*(7),
*radix-vdso*(7), *radix-address-space*(2), *radix-event-queue*(2),
*radix-file*(2), *radix-jit*(2), *radix-linux-call*(2), *radix-process*(2), *linux*(1),
*linuxd*(8), *ob*(1)
