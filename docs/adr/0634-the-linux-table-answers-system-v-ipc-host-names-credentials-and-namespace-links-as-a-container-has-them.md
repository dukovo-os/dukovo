<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0634. The Linux table answers System V IPC, host names, credentials and namespace links as a container has them

- Status: Accepted; `net` shows a network space's id since
  [0638](0638-a-network-space-gives-containers-addresses-and-ports-of-their-own-on-the-machine-s-sockets.md),
  and `setns` takes any namespace, `unshare` and `clone` make them, and the
  links of the other processes are the kernel's, since
  [0639](0639-a-namespace-call-only-ever-narrows-what-a-process-sees.md); `join` takes a terminal too since [1158](1158-a-process-s-maker-gives-it-a-session-on-a-terminal-before-it-runs.md)
- Date: 2026-12-01

## Context

A container's programs are Linux programs, run by the kernel's Linux
table (ADR 0610), and a Linux container gives them namespaces: an IPC
namespace of their own System V objects, a UTS namespace whose host name
they may change, a user namespace in which they are root, and links in
`/proc/<n>/ns` that tools read to tell namespaces apart. Dukovo has
numbers of a container's own (ADR 0631) and its owners and credentials
(ADR 0632), but a process could not be put in a map or a number space,
the Linux table had no System V calls, `uname` gave the machine's name
and `sethostname` was EPERM, and nothing answered `/proc/<n>/ns`. A
container's first process is made by a native helper, which must run
the program with the OCI profile's seccomp filter already in force,
and a Linux filter could be installed only by a Linux thread (ADR 0623).

## Decision

### Host names

- **A host name object.** A new kind of object, 30 (`host_name`), holds
  a name and a NIS domain of at most 64 bytes each (`LENGTH_MAX`,
  Linux's `__NEW_UTS_LEN`), behind a spin lock held only to copy them.
  The new interface host_name (0x0039) version 1 has `get` (read right)
  and `set` (write right). radix-process(2)'s `make_host_name` (method
  74) makes one.
- **Where a program holds it.** In radix-startup's `SLOT_HOST` (61),
  given by its maker or by `join` (below); `fork` copies the slot and
  `exec` keeps it, as a Linux child shares its parent's UTS namespace.
- **The Linux table.** `uname` gives the name and domain of the object
  in `SLOT_HOST`, and with none, the machine's name from the settings
  file and `(none)`, as before. `sethostname` and `setdomainname` change
  it with CAP_SYS_ADMIN inside the process's user map and the write
  right on the slot, and are EPERM otherwise, as before; a length over
  64 is EINVAL, a bad buffer EFAULT. `/processes/<n>/hostname` shows the
  name and domain a process holds.

### Joining

- **`join`.** radix-process(2)'s `join` (method 70) puts a process the
  caller made, which has not run, in the number space, user map or host
  name in a slot: invalid_argument once it has run.
  - A number space, with the write right, must be the caller's own or
    below it, and gives the process its numbers then (ADR 0631).
  - A user map, with the write right, must be of the caller's user, and
    gives the process the map's root with every capability, as Linux
    gives the first process of a user namespace, which `set_credentials`
    then narrows (ADR 0632). A process in no map is invalid_argument to
    `set_credentials`, as before.
  - A host name, with the read right, goes in the process's `SLOT_HOST`
    with the rights it has: occupied if that slot holds anything. Its
    programs change the name only if those include the write right and
    they have CAP_SYS_ADMIN inside their user map.
  - Anything else is wrong_kind.

### The exec filter

- **`exec_filter`.** radix-process(2)'s `exec_filter` (method 72) sets
  a seccomp filter, checked by radix-bpf as `seccomp(2)`'s are, for the
  `exec` of a process the caller made that has not run, with the control
  right on it (invalid_argument for one that has run): the exec installs
  it on its Linux program's first thread before its first instruction,
  as a container's init installs the OCI profile's before it runs the
  container's program. `ExecFilterFlags`: `log`; `spec_allow`, taken
  and ignored, as on a Linux machine with no speculation controls; and
  `no_new_privs`, which gives the process `no_new_privs` with the filter,
  as OCI's `process.noNewPrivileges` asks.
- **The exec checks it.** Its `exec` is EACCES (missing_rights) unless
  the program is a Linux one, as a filter speaks Linux's numbers. Linux
  asks `no_new_privs` or CAP_SYS_ADMIN of the thread that installs a
  filter, so that a set-ID program cannot be run under a filter that
  misleads it into keeping privileges it should drop. A process in no
  user map, which holds no CAP_SYS_ADMIN, keeps that rule: its `exec` is
  EACCES unless it has `no_new_privs`, from the flag or from the thread
  that calls `exec`. A process in a map needs neither: a set-ID program
  it runs changes only its ids inside the map, and the caller of
  `exec_filter`, which holds the control right on the unstarted process,
  could give it those ids itself with `set_credentials`. So a container
  whose `process.noNewPrivileges` is false, Podman's default, runs its
  set-ID programs under its profile, as on Linux, where runc installs
  such a profile before its init drops the capabilities it holds as the
  user namespace's root (`standard_init_linux.go`). With the flag, the
  exec gives no program's set-ID bits, as Linux's with `no_new_privs`. A
  refused exec leaves the filter waiting.
- **Waiting.** A second call replaces the waiting filter. The waiting
  filters are kept beside the processes, by machine number, not in them,
  as a process object has no room left on the stack it is built on (ADR
  0058): at most 64 at once (`EXEC_FILTERS_MAX`, radix-linux's
  `ExecFilters`), past which the call is would_block. The exec takes its
  process's for the first thread, and a process's end drops it, so none
  outlives its process. The first thread installs it only when it starts
  with no filter of its own, which is the case for a thread a native
  program started.

### System V IPC

- **The calls.** `shmget`, `shmat`, `shmdt`, `shmctl`, `semget`, `semop`,
  `semtimedop` and `semctl` are answered by the native core of ADR 0490
  on the memory filesystem that `/dev/shm` of the process's root leads
  to: under `linux run` and in a container, the view's own, so that each
  has its own keys, as an IPC namespace does. A root with no `/dev/shm`,
  as a Linux program run by its name has, gives the machine's
  `/devices/shm`, where Dukovo's C library finds the same objects; a root
  with neither has no System V IPC, and the calls are ENOSYS, as on a
  Linux built without it. The objects' permissions are checked as the
  native methods check them, for the name the root's capability acts
  for.
- **Linux's records.** radix-linux's `ipc` module lays out `ipc64_perm`,
  `shmid64_ds`, `semid64_ds`, `shminfo64`, `shm_info` and `seminfo`; the
  owners show as the inside ids the process's user map gives them, and
  the processes by their numbers in its number space. `IPC_INFO`,
  `SHM_INFO` and `SEM_INFO` give the limits, the counts and the highest
  place in use, and `SHM_STAT`, `SEM_STAT` and their `_ANY` forms take a
  place. `IPC_64`, which musl adds to every command, is dropped, as Linux
  drops it.
- **Segments.** `shmat` attaches and maps through the code of
  radix-directory(2)'s `ipc_attach`, with `SHM_RDONLY`, `SHM_RND`,
  `SHM_REMAP` and `SHM_EXEC`; `SHM_EXEC` without `SHM_RDONLY` is EACCES,
  as memory both writable and executable is (ADR 0624), and an address
  already mapped without `SHM_REMAP` is EINVAL. `shmdt` is
  radix-address-space(2)'s `detach`. `SHM_LOCK` and `SHM_UNLOCK` lock
  nothing, as no segment is ever swapped out; for the segment's owner or
  maker they set and clear the `SHM_LOCKED` bit its status shows.
- **Semaphores.** `semop` and `semtimedop` are the native operation,
  with the native timeout; `semctl`'s commands are the native control,
  values and status.
- **Owners in a map.** The core keeps an object's real owner and group,
  and every inside id is in truth the map's maker (ADR 0632), so it has
  nowhere to keep an inside id that would show. `IPC_SET` in a map is
  EINVAL for an id the map does not hold and EPERM for an owner or group
  other than the object shows, rather than taking a change it would not
  show, and changes the mode; deferred.md holds the rest. Out of any map
  it gives the object to the ids given, as the native `ipc_set` does.
- **Message queues** stay out: they have no native core.

### Namespace links

- **Ids.** A number space, a user map, a host name, a memory filesystem
  of a view's own, a view and a resource domain below the root take
  their ids from one count, which starts past Linux's first two dynamic
  `nsfs` inode numbers, so that an id looks like a Linux namespace's and
  no two spaces show the same. A number space's id moves to that count,
  and a user map's, which radix-user-map(2)'s `info` gives, from its own
  count to it; a view (ADR 0215) and a domain keep theirs for as long as
  they live.
- **The links.** A Linux program's own `/proc/self/ns/{pid,
  pid_for_children, user, uts, ipc, mnt, net, cgroup, time,
  time_for_children}`, beneath `/proc/thread-self` and its own number
  too, are the kernel's, through the magic of ADR 0620, and read
  `kind:[id]`: its number space's, user map's and host name's ids, the id
  of the memory filesystem its System V calls reach when it is a view's
  own, for `mnt` the id of the view that is its root, as under `linux
  run` and in a container, and for `cgroup` its resource domain's, and
  otherwise Linux's fixed ids of the machine's namespaces (time
  4026531834, cgroup 4026531835, pid 4026531836, user 4026531837, uts
  4026531838, ipc 4026531839, and mnt and net the next two): a root that
  is no view's, the root domain, and `net` and `time` always. `net` shows
  a container's own once Phase 18 PR 5b gives it a network of its own.
- **Namespace files.** `open` of a link gives a file (`fs/namespace_file`)
  whose inode number is the id, read only (EACCES otherwise), and
  `stat` and `access` follow the link to it. Its `ioctl`s:
  `NS_GET_NSTYPE` gives the `CLONE_NEW*` flag; `NS_GET_OWNER_UID`, of a
  user namespace, the map's maker as the caller sees it, or 0 for the
  machine's; `NS_GET_USERNS` a file of the caller's own user namespace,
  and EPERM of a user namespace; `NS_GET_PARENT` EPERM of a PID or user
  namespace and EINVAL of any other, as Linux answers for a namespace
  whose parent is out of the caller's sight. `setns` with one is 0 for a
  namespace the caller is in, and EINVAL for any other.
- **`namespace_of`.** radix-process(2)'s `namespace_of` (method 75) puts
  in a slot a capability, with the read and write rights, to the number
  space, user map or host name (`NamespaceKind`: `numbers`, `users`,
  `host`) process `pid`, as the caller numbers it, is in:
  no_such_process, invalid_argument for a process in none of that kind,
  and not_permitted unless the caller's user is the process's real user.
  It needs the control right on the caller's own process, as every
  method of a process that gives a capability does.

### Ids a map gives none

- **They match nothing.** An owner or group a user map gives no inside
  id shows as 65534, Linux's overflow id, and in the mapped gate's checks
  (ADR 0632) it matches no owner and no group, as Linux's unmapped ids
  match nothing: a caller the map gives no id owns nothing and gets the
  others' bits alone, and a file whose real owner the map gives none is
  no caller's. An inside id of 65534 that the map does give, a
  container's `nobody`, is a real owner and group like any other, and so
  is 65534 in a file's record.

### What the design asked for and this does otherwise

- radix-process(2)'s `make_host_name` raises missing_rights besides the
  design's list: it needs the control right on the caller's process, as
  every method of a process that changes it does.
- The design names no rights for `join`'s `what`. A number space and a
  user map need the write right, which the design asks of their other
  changes, and a host name the read right, as the child gets no more
  than the slot has.
- The design asks for `no_new_privs` on the target. Dukovo keeps it per
  thread, as Linux does, and a process that has not run has no thread:
  `exec_filter`'s `no_new_privs` flag gives it to the target's first
  thread when the caller asks, and the target's exec asks for it only of
  a process in no user map, as above.
- The design names `/dev/shm` alone. A Linux program run by its name has
  no `/dev`, so the machine's `/devices/shm` answers for it, as it does
  for Dukovo's C library.
- The design takes `SHM_LOCK` and ignores it. LTP's `shmctl07` reads the
  `SHM_LOCKED` bit back, so the segment keeps it.
- The design has the calls answered "as `user/ipc.rs` does"; that file
  holds endpoints. They call the core that radix-directory(2)'s methods
  call (`fs/shm/ipc.rs`), with the path in the kernel's memory, and
  `shmat` shares the methods' mapping code.
- The design has linuxd serve `/proc/<n>/ns`. The kernel answers a
  program's own links, as it answers `exe` and `fd`; another process's
  stay unserved, with their row in deferred.md.
- The design gives `net` the network capability's interface set's id. An
  interface set has no id a program could see, so `net` shows the
  machine's until Phase 18 PR 5b gives a container a network of its own;
  its row in deferred.md holds it. `mnt` and `cgroup` show the view's and
  the domain's, as the design has them, from ids each takes when it is
  made.
- The design gives `ipc` the memory filesystem's device id. It is an id
  from the same count as the other spaces', given to a memory filesystem
  a view makes, so that the machine's shows Linux's fixed id.
- The design lets the bypass right on the caller's process capability
  stand in for the real user `namespace_of` asks for. A process
  capability has no bypass right, so there is none: it needs the control
  right on the caller's own process, and the caller's user must be the
  process's real user.

## Consequences

- A container's programs can be given a host name of their own, which
  `hostname`, `uname -n` and their own `sethostname` see and change for
  the container alone; a program given none sees the machine's, as
  before. radix-linux's host tests check `struct utsname` with a domain,
  and linux-core's `uts` case, run only when named, in a container,
  checks it on Dukovo and passes on Linux in a UTS namespace.
- Slot 61 is the host name's; a program's own slots start at 62.
- A container runtime can make a container's first process in its
  number space, user map and host name before it runs; users.c checks
  `join` and `set_credentials` in a map, and numbers.c, which waited for
  `join`, now runs its process 1 case.
- A container's first program starts under its profile, with nothing
  unfiltered run in between. radix-linux's host tests check the table of
  waiting filters (one a process, replaced, taken, and at most 64) and
  the rule of who may take one. users.c checks `exec_filter`'s refusals,
  its flags, an exec of a Dukovo program refused while one waits, the
  exec of a Linux program refused in no map without `no_new_privs` and
  run with it, and run in a map without it by a process with no
  capabilities, and the table filled and emptied by its processes' ends;
  linux-core's `exec_filter` case, run only when named, with
  `--no-files`, under a profile that refuses `mkdir`, checks it on
  Dukovo and passes on Linux.
- Linux programs have System V shared memory and semaphores, which
  PostgreSQL needs; a container's and a `linux run`'s keys are their own.
  linux-core's `sysv` case checks segments, attachments, undo and
  timeouts on Dukovo and passes on Linux. Of LTP's 15 skips for them, 11
  are taken off; `futex_waitv03` and `shmctl05` wait on `futex_waitv` and
  `remap_file_pages`, and `shmctl03` and `shmget03` on
  `/proc/sys/kernel`'s `shm` files, whose rows they now quote.
- Tools that tell namespaces apart by `/proc/self/ns` see a container's
  number space, user map, host name, view and domain, and the machine's
  elsewhere. radix-vfs's host tests check that a view keeps its id.
  linux-core's `ns_links` case checks the links, a child's, `fstat` of
  an open one and `setns` on Dukovo and passes on Linux; numbers.c
  checks `namespace_of` on a process 1 of a number space. LTP's
  `ioctl_ns02`, `ioctl_ns03` and `ioctl_ns04` are taken off the skips.
