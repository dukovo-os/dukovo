radix-containers(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-containers - number spaces, user maps, owner records, host names and
the mapped gate, the kernel's parts of a container

# DESCRIPTION

A Linux container is a process whose view of the machine is narrowed by
namespaces, and whose files belong to ids of its own. Radix has no
namespace object. It has the parts a container needs, each a kernel
object that a process holds, and a runtime puts a new process in them
before the process runs. This page is for the programmer who writes that
runtime or reads what a container's programs see. *hull*(1) is the
runtime Dukovo ships, and the Linux table's side is in *radix-linux*(7).

Every part is made by a method of *radix-process*(2) (version 15), is
a capability with its own rights (*radix-capabilities*(7)), and is given
to a process with *join*, which only works on a process the caller made
that has not run. What a Linux container calls:

[[ *Linux*
:[ *Radix*
:[ *Interface*
|  PID namespace
:  number space
:  *radix-number-space*(2), kind 28
|  user namespace
:  user map, with the credentials a process has in it
:  *radix-user-map*(2), kind 29
|  UTS namespace
:  host name
:  *radix-host-name*(2), kind 30
|  mount namespace
:  a view, made by the runtime (*radix-files*(7))
:  none
|  cgroup
:  resource domain
:  *radix-resource-domain*(2)
|  IPC namespace
:  the memory filesystem of the view's _/dev/shm_
:  *radix-linux*(7)
|  network namespace
:  not yet
:  none
|  time namespace
:  none: one clock for every container
:  none

# NUMBER SPACES

Every process and thread has a *machine number*, the kernel's, unique
since boot. The native methods take and give machine numbers everywhere,
inside a number space or not, and so does _/processes_ (*radix-proc*(5)).

A *number space* gives the processes in it numbers of their own, as a PID
namespace does. *make_number_space* makes one below the caller's own,
which is the machine's, level 0, with no object, or the one the caller
was put in. A space is at most 8 levels (*LEVEL_MAX*) deep. Its numbers
run from 1 up, and start again at 1 after 4,194,304 (*NUMBER_LIMIT*,
Linux's PID_MAX_LIMIT), skipping those in use.

A process put in a space before it runs, and every process *fork* makes in
it, has a number there and in each space above it, up to the machine's, so
that the machine's number always exists. So does each thread it starts
after its first. A thread lets its numbers go when it ends, and a
process once nothing holds it, so a zombie keeps its numbers until it is
waited for.

The first process put in a space is its *process 1*:

- the space's orphans go to it, past any subreaper outside the space;
  a subreaper inside the space that is nearer takes them first;
- it is spared every signal it has no handler for, from inside the space
  or outside; SIGKILL and SIGSTOP from inside are dropped, and from
  outside reach it;
- when it ends, every other process of the space and of the spaces below
  it is sent SIGKILL, and no process may join the space or be forked into
  it again (*no_memory*, which Linux calls ENOMEM).

A capability to a space, with the read right, gives *info* (its level, its
process 1's machine number, how many processes have numbers in it and its
id), *local* (a machine number's number in the space), *machine* (the
other way round) and *list* (every pair). Joining it needs the write right.
The space's id is the one a Linux program reads from _/proc/self/ns/pid_.

The native calls stay in machine numbers with one exception: *kill* of -1
from inside a space reaches only the processes the space has numbers for,
past its process 1.

The Linux table translates. *getpid* and *gettid* give the caller's numbers
in its own space, *getppid* gives 0 for a parent outside it, and *kill*,
*tgkill*, *wait4*, *waitid*, *getpgid*, *getsid*, *setpgid*, *prlimit64*,
*pidfd_open* and the other calls that name a process take the caller's
numbers and give them back; a number the space has not given is ESRCH. A
Linux program outside any space sees no change. *linuxd*(8) in a container
shows _/proc_ in the same numbers.

# USER MAPS

A person's files all belong to one user, the person. A container's files
belong to many: root owns most of an image and its other users own
theirs. A *user map* is how the container sees them without any file
belonging to anyone else.

*make_user_map* makes a map of the caller's own user from ranges of users
and of groups, each *inside*, *outside* and *count* as _uid_map_ and
_gid_map_ give them, as triples of 32-bit numbers. There are at most 340
of each (*RANGES_MAX*, Linux's limit), each of at least one id; none
reaches 4294967295, none overlaps another inside, and at least one range
of users is given, as Linux refuses such a file. The outside ids are shown
and checked against nothing. Every inside id is in truth the map's maker,
so a container can never reach what its maker cannot.

*info*, with the read right, gives the ranges, the maker and an id that no
other map has had since boot (the one _/proc/self/ns/user_ shows). The
write right lets *map_owners* give the map to a directory, and *join* give
it to a process.

An id the map gives no inside id for shows as 65534 (*OVERFLOW_ID*, Linux's
overflow id).

## A process in a map

*join* of a map puts the process in it with the map's root and every
capability, as Linux gives the first process of a user namespace. Its
Linux credentials there are a record of its real, effective, saved and
file-system user and group, up to 32 other groups, the permitted,
effective, inheritable, bounding and ambient capability sets, and the
securebits. *set_credentials* narrows them from a *Credentials* block:
every id must be one of the map's inside ids, effective capabilities
within the permitted ones, and ambient within permitted and inheritable
ones. For the caller's own process it also refuses what Linux's
*setresuid*, *capset* and *prctl* could not do (*not_permitted*). A
process in no map is *invalid_argument* to it.

The record is one object on the heap that never changes once a process has
it, as Linux's *struct cred* does: *fork* shares it with the child, *exec*
keeps the map and changes the credentials, and a change makes a new record.
The Linux table's credential calls (the *setuid* family, *setgroups*,
*capset*, *prctl*'s capability and securebits operations, and the file
capabilities and set-ID bits at *exec*) follow Linux's rules for a process
in a map, and are what they were for one outside. The kernel's own checks
of files and processes see the process's real user whatever the record says.

## Seeing another process's spaces

*namespace_of* puts in a slot a capability, with the read and write
rights, to the number space, user map or host name (*numbers*, *users* or
*host*) that process *pid* is in, which is how a runtime joins a running
container. It fails with *invalid_argument* for a process in none of that
kind and *not_permitted* unless the caller's user is the process's real
user, and needs the control right on the caller's own process.

# OWNER RECORDS

Podman's storage keeps a file's owner, group, mode and type, as the
container is to see them, in the extended attribute
_user.containers.override_stat_ of a file that really belongs to the
person (containers/storage's *force_mask* option). The text is
_uid:gid:mode:type_: decimal ids, an octal mode with the set-ID and sticky
bits, and a type that is one of _file_, _dir_, _symlink_, _pipe_,
_socket_, _block-MAJ-MIN_ and _char-MAJ-MIN_, and may be left out.
Radix reads and writes it as containers/storage's *parseOverrideXattr* and
*FormatContainersOverrideXattrDevice* do. A record that does not parse
shows the file's real owner, group and mode, and is logged once each
time it is read from the disk.

The record is only used through a *map_owners* capability. *map_owners*
(*radix-directory*(2)) puts in a slot a capability to the directory whose
name carries a map, with the directory capability's rights but *bypass*:
what is opened or made through it keeps the map, and what its holder
reaches is the person's. Through it:

- *stat* shows the record's owner, group, mode and type; with none, the
  real owner and group as the map shows them (the maker as the inside id
  the map gives it, anyone else as 65534) and the real mode. The node
  itself is never rewritten, only the copy handed out.
- *chown* and *chmod* are refused unless the file's real owner is the
  person, are checked inside the map as Linux's *chown_ok*, *chgrp_ok* and
  *setattr_prepare* check them (an id the map does not hold is EINVAL), and
  write the record, never the real owner. A new mode sets the real one to
  0700 for a directory and 0600 for a file, or 0700 if any execute bit is
  asked for, so that the person can always read and write what a container
  made; a link's stays 0777.
- A node made through it gets a record of the caller's file-system ids (a
  set-group-ID directory's group, as Linux's *inode_init_owner* gives it)
  and the mode asked for less the *umask*. If the record cannot be written
  the node goes again. A filesystem that keeps no attributes keeps no
  record.
- The record's name is hidden: *list_attributes* leaves it out,
  *get_attribute* and *remove_attribute* of it are *no_attribute*
  (ENODATA), and *set_attribute* is *not_permitted* (EPERM).
- A file whose record shows a block or character device does not open
  (EACCES), as on a *nodev* mount; a container's devices are bind mounts
  in its _/dev_.

# THE MAPPED GATE

The second gate (*radix-files*(7)) checks a capability's name against a
file's real owner and mode. Every check through a *map_owners* capability
is made twice:

. The real gate, unchanged, with the person's name and the file's real
  owner and mode, so that a container never reaches what the person
  cannot.
. The same check against what the file shows, with the caller's
  credentials inside the map, as Linux's *generic_permission* checks a
  process in a user namespace. *CAP_DAC_OVERRIDE*, *CAP_DAC_READ_SEARCH*,
  *CAP_FOWNER*, *CAP_CHOWN* and *CAP_FSETID* count only over a file whose
  shown owner and group the map holds (Linux's *capable_wrt_inode_uidgid*).
  Sticky directories, protected hard links, *utimensat* and the owners of
  extended attributes are checked the same way.

The caller acts as the file-system ids, other groups and effective
capabilities of its record in the capability's map, which a call copies at
its first mapped check and keeps to its end, as Linux checks with the
credentials a call began with. A process in no map acts as the inside ids
the map gives its real user and group, with no capabilities, as Linux has
a caller outside a user namespace use an idmapped mount: the maker as the
inside id its own outside id stands for, anyone else as 65534. A process
in another map acts as 65534 with none.

An owner or group the map gives no inside id matches no owner and no group
in the checks, as Linux's unmapped ids match nothing: a caller the map
gives no id owns nothing and gets the others' bits alone. An inside id of
65534 that the map does give, a container's *nobody*, is a real owner like
any other.

A capability without a map checks once, as it always did, at the cost of
one branch.

# HOST NAMES

A *host name* object holds a name and a NIS domain, each at most 64 bytes
(*LENGTH_MAX*, Linux's NEW_UTS_LEN), as a UTS namespace does.
*make_host_name* makes one; *get* needs the read right and *set* the write
right.

A program holds it in *SLOT_HOST* (61, *radix-startup*(2)), given there by
its maker or by *join*, which needs only the read right on the object and
gives the process the rights it has. *fork* copies the slot and *exec*
keeps it, as a Linux child shares its parent's UTS namespace. *uname*
gives the object's name and domain; with the slot empty it gives the
machine's name and _(none)_. *sethostname* and *setdomainname* change it
for every program that holds it, with CAP_SYS_ADMIN inside the program's
user map and the write right on the slot, and are EPERM otherwise.
_/processes/_*n*_/hostname_ shows what a process holds.

# THE SLOTS A CONTAINER'S PROCESSES GET

[[ *Slot*
:[ *Name*
:[ *Holds*
|  56
:  *SLOT_DOMAIN*
:  the resource domain, for a container's *linuxd*(8) to show the cgroup files
|  59
:  *SLOT_NUMBERS*
:  the number space, for *linuxd*(8) to number a container's processes
|  60
:  *SLOT_USERS*
:  the user map, for *linuxd*(8)'s _uid_map_ and owners
|  61
:  *SLOT_HOST*
:  the host name

A program's own slots start after them (*radix-startup*(2)).

# MAKING A CONTAINER

A runtime makes a container's first process in this order, each step
before the process has run:

. A resource domain below the person's own (*radix-resource-domain*(2)),
  with the limits the container asks for. The write right on the person's
  domain is enough to make it.
. A number space, a user map and a host name, with *make_number_space*,
  *make_user_map* and *make_host_name*.
. The process, with *create*, and the view it runs in.
. *join* of the number space, the user map and the host name. The process
  becomes process 1 of the space and the root of the map.
. *set_credentials*, to narrow the map's root to what the container's
  profile gives it.
. *exec_filter*, with the container's seccomp program, and the flag
  *no_new_privs* if the profile says so. The *exec* then installs the
  filter on the program's first thread before its first instruction
  (*radix-linux*(7)).
. *exec* of the container's program.

The tree of domains is at most four deep: *people*, the person, the
container, and one level for the container's own division.

# SEE ALSO

*radix-process*(2), *radix-number-space*(2), *radix-user-map*(2),
*radix-host-name*(2), *radix-directory*(2), *radix-resource-domain*(2),
*radix-startup*(2), *radix-processes*(7), *radix-files*(7),
*radix-linux*(7), *radix-ipc*(7), *linuxd*(8), *hull*(1)
