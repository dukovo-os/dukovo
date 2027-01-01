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
*AT_GID*, *AT_EGID*), in a user map its ids there, the processor's
features as Linux gives them (*AT_HWCAP*, CPUID leaf 1's EDX; *AT_HWCAP2*
0), the largest signal frame (*AT_MINSIGSTKSZ*), *AT_SECURE*, 16 random
bytes, the page size, the path the program was run by, and the vDSO's
address (*AT_SYSINFO_EHDR*, *radix-vdso*(7)). *AT_SECURE* is 1 for a
program that has more than whoever ran it, as on Linux: in a user map, one
whose set-user-ID or set-group-ID bit or file capabilities gave it another
effective user or group, or capabilities; a C library then trusts none of
its environment.

*uname* says *Linux*, release *6.1.0-dukovo*, version *#1 SMP Dukovo*
with Dukovo's version, machine *x86_64*, and the name and NIS domain of
the host name in the program's *SLOT_HOST* (*radix-host-name*(2)), as a
container's are; a program that holds none sees the machine's name as
_/system/settings/hostname_ holds it, and the domain *(none)*.
*sethostname* and *setdomainname* change the host name the program holds,
for every program that holds it, with CAP_SYS_ADMIN over the user map that
owns the host name and the host name's write right, and are EPERM
otherwise (ADR 0634).

# CALLS

The number is in rax and the arguments in rdi, rsi, rdx, r10, r8 and r9;
the result, or a negated error number, comes back in rax, and every other
register as it went in but rcx and r11. A method's error becomes the
error number Dukovo's C library gives for it, unless Linux answers the
call otherwise. A call a signal interrupts fails with EINTR or runs again
as Linux's would, *SA_RESTART* included.

The table has Linux's calls for files and descriptors, paths and
directories, processes and threads, memory, signals, interval timers and
POSIX timers, futexes, clocks and sleeping, System V shared memory and
semaphores, sockets, *poll*, *select* and *epoll*, the kernel's own files, file watches, identities, limits and scheduling,
*seccomp* (below), and *getrandom*. A number it does not know is ENOSYS, as on
a Linux too old for the call, unless the program has linuxd (below).

*sendfile* copies a file to any descriptor through the kernel's memory, 64
KiB at a time, as the program's own reads and writes would, from the
offset it is given or from the file's; a source that is no file (a pipe, a
socket) and a destination that appends are EINVAL. *splice*, *tee*,
*vmsplice* and *copy_file_range* are ENOSYS.

*fallocate* with mode 0 makes a file at least as long as the range, and
with *FALLOC_FL_KEEP_SIZE* leaves it as it is; no filesystem of Dukovo
keeps room ahead of writes, so a later write into the range can still run
out of space. Its other modes, holes and zeroed, collapsed, inserted and
unshared ranges, are EOPNOTSUPP, as a filesystem without them answers, so
musl's *posix_fallocate*, which has no fallback of its own, works as
glibc's does.

Some calls are refused for good, as Linux refuses a program without the
privilege: *io_uring_setup*, *bpf*, *perf_event_open*, *ptrace*,
*kexec_load* and the module calls are ENOSYS; *reboot*, *swapon*,
*swapoff*, *settimeofday* and *clock_settime* are EPERM, and so are
*sethostname* and *setdomainname* for a program that may not change a host
name (above). The calls that make and join namespaces and change the tree
are answered below (NAMESPACES AND MOUNTS).

A directory's descriptor that a process of another user was sent reads
beneath the directory and changes nothing there (EACCES), as
*radix-posix*(7) says under USERS.

# CALLS LINUXD ANSWERS

A program that *linux*(1) runs has, in its slot 57 (*SLOT_LINUX*), an
endpoint that linuxd receives on (*linuxd*(8), ADR 0618). A call the
table does not know, a *socket* of a family the kernel does not have
(*AF_NETLINK*), a socket call on a descriptor that is no socket of
the kernel's (a netlink socket, which is a file of linuxd's), and an
interface *ioctl* (*SIOCGIFFLAGS* and the four others, which linuxd answers
from the links its netlink sockets list) go there as a call: its number and
its six arguments. The thread that receives it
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

A path that ends in a link to one of these, or in a chain of links that
does, as a log file linked to _/dev/stderr_ does (ADR 0648), leads where
that one does when the walk fails through linuxd's link of a descriptor
with no path: linuxd answers ENXIO there, and the kernel then reads the
chain itself, at most 40 links. A descriptor with a path is reached by
its path through linuxd's link.

The links of _/proc/self/ns_ (ADR 0634, 0638, 0639) read
*kind:[*_id_*]*: *pid* gives the process's number space's id, and
*pid_for_children* its children's, which an *unshare* of *CLONE_NEWPID*
changes; *user* gives its user map's, *uts* its host name's, *ipc* the id
of the memory filesystem its System V calls reach, *mnt* the id of its
mount namespace, which is the view that is its root, as under *linux run*
and in a container, or the one *unshare*, *setns* or *pivot_root* gave it,
*cgroup* its resource domain's or the cgroup namespace it was given, and
*net* the id of its network space (*radix-network-space*(2)); each is
Linux's fixed id of the machine's namespace when the process has none of
its own, as *time* and *time_for_children* always are. An *open* of one
gives a file whose inode number is the id, read only; its *ioctl*s
*NS_GET_NSTYPE*, *NS_GET_OWNER_UID*, *NS_GET_USERNS* and *NS_GET_PARENT*
answer as Linux's for a namespace whose parent is out of sight, and
*setns* takes it (NAMESPACES AND MOUNTS).

The same links, and _uid_map_, _gid_map_ and _setgroups_, of another
process are the kernel's too when the process is in the caller's number
space or below it and has the caller's real user (EACCES for another real
user's, ENOENT for a number no process has there), whether or not linuxd
serves _/proc_. Any other link of another process, and these met part way
through a path, are linuxd's _/proc_'s.

A container's _/proc_ and _/sys/fs/cgroup_ are linuxd's too, from
*linuxd serve --container* (*linuxd*(8)): _/proc_ lists the processes in
the container's number space by the numbers the Linux table gives its
programs, *status*'s *Uid*, *Gid*, *NStgid*, *NSpid* and *NSpgid* are
the container's, the folder of a process has *uid_map*, *gid_map* and
*setgroups* from its user map and a *net* folder of the files of the
network space it is in, _/proc/sys/kernel/hostname_ and _domainname_ are
the host name object's, _/proc/sys/net/ipv4_ has the four settings of the
reader's network space, and the cgroup files are the container's resource
domain.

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
*prlimit64*, *getpriority*, *setpriority*, the *sched_* calls, *capget* and
*capset*, the CPU-time clocks of a process or thread,
*pidfd_open*, the thread of a timer's *SIGEV_THREAD_ID*, the process of
*SO_PEERCRED* and *SCM_CREDENTIALS*, *F_GETLK*'s *l_pid* and a signal's
*si_pid* take and give the caller's numbers. A number its space has not
given is ESRCH (EINVAL for *SIGEV_THREAD_ID* and EPERM for a sent
*SCM_CREDENTIALS*, as on Linux), and a process outside the space reads
as 0. Orphans go to process 1,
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
with SIGCHLD and waited for as its parent would have. A process that
becomes another user or group or gains capabilities, by a call or by
*exec*, has no such signal any longer.

*getcpu* gives the CPU the thread runs on and that CPU's NUMA node, as
_/sys/devices/system/node_ numbers them.

# SIGNALS

Signals, masks and actions are Linux's numbers and records, and a
handler runs on Linux's *rt_sigframe*, which *rt_sigreturn* restores.

# IDENTITIES

A process acts for the user and the group it was started with, and for
the other groups the account has, and keeps them. In no user map no
program is run as another user: a set-user-ID bit gives nothing.
*setuid*, *setresuid*, *setgid*, *setgroups* and the others succeed when
they would change nothing and fail with EPERM when they would. *capget*
gives root every capability, effective and permitted, and another user
none, and *capset* may only set them to what they are; the bounding set
that *prctl*'s *PR_CAPBSET_READ* reads has every capability.

In a user map, as in a container, a process has Linux credentials of its
own, and these calls, the set-ID bits and file capabilities at *exec* and
the checks of files follow Linux's rules for them (*radix-containers*(7),
A process in a map). As on Linux a script's own set-ID bits and file
capabilities count for nothing, and its interpreter's do. *access* and
*faccessat* ask for the real user and group, and *faccessat2* with
*AT_EACCESS* for the effective ones.

# SOCKETS, POLL AND TERMINALS

*AF_UNIX* and *AF_INET*/*AF_INET6* sockets end in the socket's own
methods. The kernel reads a call's records, such as an address, the
descriptors of *SCM_RIGHTS* and a *poll* array, into its own memory and
gives the program's buffers to the socket as they are: the buffers of
one *sendmsg* or *recvmsg* are one send or one receive, so a datagram is
never cut in pieces, and no call maps memory into the program. A Unix
socket's *SCM_CREDENTIALS* is the sender's process number and real user
and group: on a datagram socket as they were when it sent, and on a
stream or sequenced packet socket as the other end's were when the
connection was made, whatever it changed since, where Linux gives those
of each send. *SO_PEERCRED* is the peer's number and effective ones as
they were when it connected or listened, as on Linux. The ids read
through the reader's user map, and as the overflow id, 65534, when it
holds none of them. Outside the user map the peer had,
a reader in no user map sees the person the peer acts for, and one in
another map the overflow id (*radix-containers*(7)).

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
descriptor can watch another, up to five deep (ELOOP past that, and for a
loop, ADR 1402), but not a file or directory (EPERM). A signal ends *epoll_wait* with EINTR (ADR 0612).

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
(ADR 0615); a watch is of the file, not its path, as on Linux, and a
process, rather than a user, may have made 128 that are still open.

A terminal's *ioctl* requests have Linux's numbers and go to the
terminal's native *control*. *TCGETS* and the *TCSETS* calls move the
first 36 bytes of the native settings, which are Linux's *struct
termios*; the speeds follow *c_cflag*'s baud bits. *TCGETS2* and the
*TCSETS2* calls, with which glibc asks since 2.42, move Linux's *struct
termios2*: the same 36 bytes, then the input and output speed in bits per
second, which count where *c_cflag* says *BOTHER*. So a program sets a
serial line to any speed.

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

A filter needs *PR_SET_NO_NEW_PRIVS* first (EACCES without it), but in a
process with *CAP_SYS_ADMIN* in the user map it is in, as on Linux. Threads,
*fork* and *execve* keep a thread's filters; *SECCOMP_FILTER_FLAG_TSYNC* gives
every thread of the process the caller's chain, or answers the number of a
thread that cannot take it (ESRCH with *SECCOMP_FILTER_FLAG_TSYNC_ESRCH*). A
chain holds at most 32,768 instructions, counted as Linux counts them (ENOMEM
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

# NAMESPACES AND MOUNTS

*unshare*, *setns*, *clone*, *clone3*, *mount*, *umount2*, *pivot_root* and
*chroot* follow Linux's rules (ADR 0639). A namespace other than a user
namespace needs CAP_SYS_ADMIN in the user map the process is in, and is
owned by the map the process was in when it made it; a mount needs
CAP_SYS_ADMIN over the map that owns the process's mount namespace, and
*chroot* needs CAP_SYS_CHROOT. A call changes nothing unless every part of
it succeeds. A process that makes a namespace never holds more than its
maker did: a namespace is made below the process's own, and a join needs
the capability over the namespace's owner (*radix-containers*(7)).

*unshare*(_flags_) makes the namespaces *CLONE_NEWUSER* first, so that the
process holds every capability in the new map when the others are made,
then *CLONE_NEWNS*, *CLONE_NEWUTS*, *CLONE_NEWIPC*, *CLONE_NEWPID*,
*CLONE_NEWCGROUP* and *CLONE_NEWNET*.

- EINVAL: a flag that is not *CLONE_FILES*, *CLONE_FS*, *CLONE_SYSVSEM*,
  *CLONE_THREAD*, *CLONE_SIGHAND*, *CLONE_VM* or a *CLONE_NEW\** one;
  *CLONE_NEWTIME* (the machine has one clock); and any flag in a process of
  several threads, where Linux refuses *CLONE_THREAD*, *CLONE_SIGHAND*,
  *CLONE_VM* and *CLONE_NEWUSER* and gives the calling thread alone what the
  others name: here the namespaces, the root, the working directory and the
  descriptors are the process's, so no thread can have its own.
- EPERM: *CLONE_NEWUSER* from a process whose root is not its mount
  namespace's (a *chroot*) or whose user or group its map has no id for,
  and any other *CLONE_NEW\** flag without CAP_SYS_ADMIN.
- ENOSPC: a user map 32 deep, a number space 8 deep (*LEVEL_MAX*, where
  Linux allows 32), or a network space made in one that is 32 deep already,
  where Linux keeps no count.
- ENOMEM.

*CLONE_FILES*, *CLONE_FS* and *CLONE_SYSVSEM* alone return 0 in a process of
one thread: no two processes share what they would unshare. A new number space
is the process's children's, so its next *fork* is process 1 of it. A new
network space has its *lo* down and no place on a segment, as Linux's has; *ip
link set lo up* brings it up (*linuxd*(8), NETLINK).

*clone* and *clone3* with *CLONE_NEW\** flags do as *unshare* does for the
child before it runs; with *CLONE_NEWPID* the child is process 1 of the new
space. Linux's EINVALs stay: *CLONE_FS* with *CLONE_NEWNS* or
*CLONE_NEWUSER*, and *CLONE_THREAD* with *CLONE_NEWUSER* or *CLONE_NEWPID*.

*setns*(_fd_, _nstype_) takes a file of a namespace, as an *open* of a link
in _/proc/N/ns_ gives, or a process file (*pidfd_open*) with
*CLONE_NEW\** flags in _nstype_, which joins each of those namespaces of
that process, all or none, as Linux 5.8 does. An _nstype_ of 0 takes the
file's own kind.

- EBADF: _fd_ is not open.
- EINVAL: _fd_ is neither a namespace file nor a process file; _nstype_ is
  not the file's kind; the file is the process's own user map; a number
  space is neither the process's own nor below it; any join in a process of
  several threads, where Linux moves the calling thread alone; a process file
  with flags that are none, are not *CLONE_NEW\** ones, or include
  *CLONE_NEWTIME*.
- EPERM: no CAP_SYS_ADMIN over the map that owns the target and in the map
  the process is in (the one it joins, for a user join in the same call); a
  mount join also needs CAP_SYS_CHROOT; and a namespace of the machine's is
  owned by no map a process holds the capability over.

After a user join the process holds every capability in the map, and after a
mount join its root and working directory are the new mount namespace's
root.

*mount*(_source_, _target_, _fstype_, _flags_, _data_) takes:

- *MS_BIND*, and *MS_BIND* with *MS_REC*, which attach what _source_ leads to
  over _target_. EINVAL for no _source_ and, for a plain bind, a place with a
  locked attachment beneath it, a hidden one included; *MS_REC* copies them
  with their locks.
- *MS_REMOUNT* with *MS_BIND*, with or without *MS_RDONLY*, which makes the
  attachment at _target_ read-only or writable. EINVAL if it is none; EPERM
  for a locked read-only one made writable, and, unlike on Linux, for one
  that was bound from a read-only place. *MS_REMOUNT* without *MS_BIND*,
  which changes a filesystem's own flags, is EPERM.
- *MS_MOVE*, which moves the attachment at _source_, with what is attached
  beneath it, to _target_. EINVAL for the root of the view and for one that
  is locked or has a locked one on top of it; ELOOP for a _target_ within
  _source_.
- *MS_SHARED*, *MS_SLAVE*, *MS_PRIVATE* and *MS_UNBINDABLE*, with *MS_REC*,
  at the root of the view or of an attachment, which are taken and change
  nothing, as no mount propagates (EINVAL for any other place).
- A new mount of _fstype_ *tmpfs*, a memory filesystem of its own, and of
  *proc*, *sysfs* and *cgroup2*, which show the process's own _/proc_,
  _/sys_ and _/sys/fs/cgroup_ as its view shows them, served by linuxd:
  EPERM when the view shows none, and when attachments over it are locked
  that a new mount would show past (Linux's *mount_too_revealing*). EINVAL
  for no _fstype_. EPERM for any other type, *mqueue* and every block device
  among them. The _data_ is not read.

Every _target_ and _source_ is looked up as Linux looks a path up, with the
links on the way followed (ELOOP past 40), ENOENT or ENOTDIR as a walk gives
them, and ENOTDIR for a _target_ that is no directory. A mount at the root of
the view itself is EBUSY. EPERM without CAP_SYS_ADMIN over the owner of the
mount namespace, after the lookup of _target_ and *MS_NOUSER*'s EINVAL.

*umount2*(_target_, _flags_) takes away the top attachment at _target_, and
what is attached on top of it too with *MNT_DETACH*; *UMOUNT_NOFOLLOW* does
not follow a final link, and *MNT_FORCE* is taken.

- EINVAL: _target_ is no attachment's, or is locked, as Linux's *MNT_LOCKED*
  mounts are; and *MNT_EXPIRE*, which Linux answers by expiring a mount on
  the second call.
- EBUSY: attachments lie on top of it, without *MNT_DETACH*.
- EPERM: no CAP_SYS_ADMIN over the mount namespace's map, and *MNT_FORCE*
  without CAP_SYS_ADMIN in the machine's own map.

*pivot_root*(_new_root_, _put_old_) copies the tree at _new_root_ into a view
of its own, attaches the old root at _put_old_ in it, and makes it the
process's root and mount namespace, and puts its working directory where
Linux does. Other processes keep their own roots.

- EPERM: no CAP_SYS_ADMIN over the mount namespace's map, before any lookup.
- ENOENT, ENOTDIR, ELOOP: the paths, which must be directories.
- EBUSY: _new_root_ is the root, or the old root of a *pivot_root(".", ".")* is
  still on top of the root.
- EINVAL: _new_root_ is no attachment's or is locked, _put_old_ is not at or
  beneath it, or the process's root is not the root of its mount namespace.

With _put_old_ the same place as _new_root_, as runc and crun call it, the old
root is attached nowhere: it lies on top of the new one, no name reaches it,
and *umount2*(*"."*, *MNT_DETACH*) lets go of it.

*chroot*(_path_) makes the directory at _path_ the process's root and leaves
its mount namespace as it is: ENOENT, ENOTDIR, ELOOP and EACCES as a walk,
and EPERM without CAP_SYS_CHROOT in the user map the process is in.

The files _/proc/N/uid_map_ and _gid_map_ set the ids of a user
namespace the process made with *unshare* or *clone*, once each, by Linux's
rules (*radix-containers*(7)): at most 340 lines in 4095 bytes; EINVAL for
text Linux refuses; EPERM for a second write, for an outside range that is
not within the parent map's ids, and, unless the writer and the process that
opened the file both have CAP_SETUID (CAP_SETGID) in the parent map, for more
than one line that maps the opener's own id, which for _gid_map_ needs *deny*
in _setgroups_ first. Until they are written every id
inside the map is 65534.

# NOT YET

Some of Linux's namespace and mount behavior is left out, each with a row of
_docs/deferred.md_: mount propagation, so that *MS_SHARED* and *MS_SLAVE* do
nothing; *pivot_root* of any process's root but the caller's; *CLONE_NEWTIME*;
mounting block devices and any filesystem but the four above; a *proc* mount
that shows the processes of a nested number space, where it shows the
container's; joining a namespace by a file bind-mounted from its link;
namespaces, a working directory and descriptors of one thread (*unshare* and
*setns* in a process of several threads are EINVAL); *MS_NOSUID*, which is
taken and changes nothing; an exit signal of *clone* other than SIGCHLD;
set-user-ID, set-group-ID and file capabilities
for a program reached from a user map made by a program; and Linux's check
that mapping the parent's id 0 needs CAP_SETFCAP. The other gaps are rows of
_docs/deferred.md_.

# SEE ALSO

*radix-posix*(7), *radix-processes*(7), *radix-containers*(7), *radix-files*(7),
*radix-vdso*(7), *radix-address-space*(2), *radix-event-queue*(2),
*radix-file*(2), *radix-jit*(2), *radix-linux-call*(2), *radix-process*(2),
*radix-network-space*(2), *radix-user-map*(2), *linux*(1), *linuxd*(8),
*hull*(1), *ob*(1)
