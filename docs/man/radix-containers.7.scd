radix-containers(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-containers - number spaces, user maps, owner records, host names,
network spaces and the mapped gate, the kernel's parts of a container

# DESCRIPTION

A Linux container is a process whose view of the machine is narrowed by
namespaces, and whose files belong to ids of its own. Radix has no
namespace object. It has the parts a container needs, each a kernel
object that a process holds, and a runtime puts a new process in them
before the process runs. This page is for the programmer who writes that
runtime or reads what a container's programs see. *hull*(1) is the
runtime Dukovo ships, and the Linux table's side is in *radix-linux*(7).

The parts are made by methods of *radix-process*(2) (version 16),
*radix-network*(2) and *radix-directory*(2), are capabilities with their
own rights (*radix-capabilities*(7)), and are given to a process with
*join*, which only works on a process the caller made that has not run.
A Linux program in a container makes more of them for itself with the
namespace calls of the Linux table (NAMESPACE CALLS, below). What a Linux
container calls:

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
:  a view (*radix-files*(7)), made by the runtime or copied by the Linux table
:  *radix-directory*(2)
|  cgroup
:  resource domain
:  *radix-resource-domain*(2)
|  IPC namespace
:  the memory filesystem of the view's _/dev/shm_
:  *radix-linux*(7)
|  network namespace
:  network space
:  *radix-network-space*(2), kind 31
|  time namespace
:  clock offsets of a number space, set by a restore alone
:  *radix-number-space*(2)

The pages of a memory filesystem's files, of its System V segments and of a
memory file count against the memory limit of the container's resource
domain, and each once more for every process that maps it, as all a process
maps does. Linux counts such a page once, so a container whose programs map
much shared memory needs a higher limit here.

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
ones. For the caller's own process, and for any process when the caller is
in a map, it also refuses what Linux's *setresuid*, *setgroups*, *capset*
and *prctl* could not do (*not_permitted*). A process in no map is
*invalid_argument* to it.

A process that one in a map makes with *create* is in the map too, with its
maker's credentials: no native call gives a program in a map more there than
Linux's calls would. Its *join* of a number space, a host name, a network
space or a namespace file needs CAP_SYS_ADMIN in its map (for a file, over the
map that owns the namespace too), and its *join* of a user map CAP_SYS_ADMIN
over that map, whose root the process then is within the caller's bounding set;
it may not *restore* a process; it changes a host name only as *sethostname*
would; and it is always under *no_new_privs*, as a program of Dukovo's sets
up what the programs it runs start with. Each is *not_permitted* otherwise. A
runtime and a container's keeper are in no map, and none of this holds for
them.

Every process of a container acts for the one person who runs it. Between two
processes in maps Linux's own rules are asked as well, of the ids they have
there: *kill* needs the sender's real or effective user to be the target's real
or saved one, or CAP_KILL (SIGCONT reaches the sender's session);
*setpriority* and the *sched_* calls the effective user or CAP_SYS_NICE;
*prlimit* of another process and *trace* every id the same, or CAP_SYS_RESOURCE
and CAP_SYS_PTRACE. Calls from outside a container are judged by the person
alone.

The record is one object on the heap that never changes once a process has
it, as Linux's *struct cred* does: *fork* shares it with the child, *exec*
keeps the map and changes the credentials, and a change makes a new record.
The Linux table's credential calls (the *setuid* family, *setgroups*,
*capset*, *prctl*'s capability and securebits operations, and the file
capabilities and set-ID bits at *exec*) follow Linux's rules for a process
in a map, and are what they were for one outside. The kernel's own checks
of files and processes see the process's real user whatever the record says.

A write, a cut or an *fallocate* of a file through a capability with a map
takes from what the file shows the set-user-ID bit, the set-group-ID bit of
one its group may run, and its _security.capability_, whoever inside
writes, the map's root among them, as Linux does in a user namespace.

## A map a program makes

A Linux program's *unshare(CLONE_NEWUSER)* makes a map with
*user_map_pending* (*radix-process*(2), version 16): a map of the caller's
own user below the map the caller is in (the machine's, if it is in
none), with no ranges. A map is at most 32 deep (*invalid_argument*).
Every id inside it shows as 65534 until its ranges are set, once for each
kind, by *set_ranges* (*radix-user-map*(2), version 2) or by a write to
_/proc/N/uid_map_ and _gid_map_, which the kernel serves for a process
in the caller's number space or below it that has the caller's real user.
Its outside ids are ids of the map below which it is made, and each range
must lie within that map's inside ids. A write is Linux's: at most 340
lines in 4095 bytes, EINVAL for text Linux refuses, EPERM for a second
write of a kind, and, unless the writer and the process that opened the file
both hold CAP_SETUID (CAP_SETGID) in the parent map, one line that maps the
opener's own id, for groups only after _setgroups_ holds *deny*.

A process in a map it made acts for the ids that its map and the maps
above it compose. It owns the files those ids stand for, sees a file's
owner and group by its own ids (65534 for one it has none for), and names
the ids a *chown* gives by them (EINVAL for one it has none for). Its
capabilities count only over a file whose owner and group it has ids for,
and it is never given a set-user-ID or set-group-ID program's ids. The
kernel's own checks still see the real user alone.

## Seeing another process's spaces

*namespace_of* puts in a slot a capability, with the read and write
rights, to the number space, user map, host name or network space
(*numbers*, *users*, *host* or *network*) that process *pid* is in, which
is how a runtime joins a running container. For *ipc*, *mount* and
*cgroup*, which no capability stands for, it puts in the slot a read-only
file that is the process's namespace of that kind, as opening
_/proc/PID/ns/NAME_ gives, which *join* (an *ipc* or *cgroup* file,
version 16) and the Linux table's *setns* take. It fails with
*invalid_argument* for a process in none of that kind and *not_permitted*
unless the caller's user is the process's real user and, for a caller in a
user map, it has CAP_SYS_ADMIN over the map that owns the namespace, as the
join it is for needs. To such a caller a network space comes with the control
right, which changes the space and publishes ports for it, only if it has
CAP_NET_ADMIN over the map that owns the space. It needs the control right on
the caller's own process.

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
  write the record, never the real owner (but see the maker, below). A new mode sets the real one to
  0700 for a directory and 0600 for a file, or 0700 if any execute bit is
  asked for, so that the person can always read and write what a container
  made; a link's stays 0777.
- The map's maker standing as themselves makes their own files (ADR 1157):
  a caller whose file-system user and group are the inside ids the map gives
  the maker's real ones, where that user is not 0 and it acts from no map
  below. What it makes keeps no record and gets the mode asked for, less the
  *umask*, as outside, and its *chmod* of a node with no record sets the
  real mode. Podman's *keep-id* puts a person there (*devbox*(1)).
- A node made through it by anyone else gets a record of the caller's file-system ids (a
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
for every program that holds it, with CAP_SYS_ADMIN over the user map that
owns the object and the write right on the slot, and are EPERM otherwise.
_/processes/_*n*_/hostname_ shows what a process holds.

# NETWORK SPACES

A *network space* (*radix-network-space*(2), kind 31, ADR 0638) is the
network a container's programs have: a loopback of its own, *lo* with
127.0.0.1/8 and ::1; tables of ports of its own, so that a port a socket
of the space holds is free to every other space and to the machine; at
most one place on a *segment*; the ports it publishes; and four settings.
*make_space* (*radix-network*(2), version 8) makes one from a network
capability, up, with no place on a segment, and keeps that capability's
rights and ports as what its sockets and published ports may use of the
machine. A Linux program's *unshare(CLONE_NEWNET)* makes one below the
caller's with *lo* down, as Linux's is, at most 32 one below another.

A program finds its space in *SLOT_NETWORK* (24, *radix-startup*(2)),
which a socket made through it is made in. *join* of a space (with the
read right) puts the process in it and empties the process's other
network slots, so that it holds no network capability of the machine's;
*fork* copies it. Its id is the one _/proc/self/ns/net_ shows.

A *segment* is a small network of the person's own, found by a name of 1
to 15 letters, digits, *.*, *-* and *\_* (*open_segment*, *radix-network*(2)),
that goes with its last member. A new one is 10.88.0.0/16 and fd00:88::/64
unless it is given prefixes, its gateway is the first host of each, and it
holds at most 1024 spaces. The spaces on one reach one another by the
addresses the segment gives them, directly, never through the machine's
cards or its firewall. A space on no segment has its loopback alone, and a
space has no multicast and no broadcast.

A socket of a space that connects or sends to an address outside the
segment goes out through the machine's stacks with a port the machine's
tables give it, taken through the rights and ports the space was made with:
the machine's address, routes, firewall rules and connections carry it, and
nothing is copied. Its _getsockname_ still shows the space's address. The
gateway is the machine: port 53 goes to its resolver at 127.0.0.53, and any
other port to its own address, the first card's, so that a service bound to
every address or to the card answers and one bound to 127.0.0.1 alone does
not. The machine's own addresses, the resolver aside, are reached only from a
space made with the local right (*radix-network*(2)), as a session's is; one
made with the send right alone reaches the internet and not the machine
(ADR 1311). A segment may have a name server, a space of the segment's person
that took the gateway's addresses with *serve_names* (ADR 0643): port 53 of
the gateway, UDP and TCP, then goes to its sockets, which answer from the
gateway's address and are on the segment at that port alone, and goes to
the machine's resolver again once that space leaves or is gone. A space
that leaves its segment has its listening and bound sockets let go of it.
*publish* has the machine's interfaces give a port of the machine to
a port of a socket of the space, which sees the real client's address; it
needs the receive right for the machine's port, which any of the network
capabilities the space was made with may give, and other machines reach it
as the firewall's rules allow (*firewall*(8)).

The Linux table's side is in *radix-linux*(7): _/proc/self/ns/net_ shows the
space's id, *linuxd*(8) answers a program's netlink sockets and
_/proc/sys/net/ipv4_ from its space, and the kernel's _/processes/N/net_
shows each process the network it is in (*radix-proc*(5)).

# NAMESPACE CALLS

A Linux program makes and joins namespaces with *unshare*, *setns* and the
*CLONE_NEW\** flags of *clone* and *clone3*, and changes its tree with
*mount*, *umount2*, *pivot_root* and *chroot* (ADR 0639). The calls
and their errors are in *radix-linux*(7). They follow Linux's rules: a
namespace other than a user namespace needs CAP_SYS_ADMIN in the user map
the caller is in, a mount needs it over the map that owns the caller's
mount namespace, and *chroot* needs CAP_SYS_CHROOT.

Each call only ever narrows what a process sees. A user map, number space,
host name, memory filesystem, view, cgroup namespace or network space it
makes is below the caller's own and owned by the user map the caller was in
when it made it, and a join needs the capability over the namespace's owner,
which a process has only for its own map and the maps below it. A call
changes nothing unless every part of it succeeds.

A mount namespace is a view (*radix-files*(7)). Its names keep a stack of
what is attached, so that a place may be attached over another
(*attach_over*) and taken away (*detach*), as a mount lies over a mount,
and a view is copied (*copy_view*) for *CLONE_NEWNS*. An attachment may be
*locked*, as Linux's mounts are in a mount namespace copied into a new user
namespace: no *detach* takes it away, and *umount2* of it is EINVAL. A copy
made by a caller in another user map than the view's owner locks every
attachment it holds, and Hull attaches everything it attaches locked, so
that no process of a container, privileged or not, detaches a mask or a
read-only place. A plain bind of a path with a locked attachment beneath
it, one hidden by a later attachment too, is EINVAL, and *rbind* copies
them with their locks. *make_view_as* makes the view of a container with no
mount namespace of its own, which shows its maker's.

Nothing a program does with these calls reaches a place a mask hides, a
read-only place made writable, or another container's namespaces and files.
The TLA+ specification _kernel/radix/tla/Narrowing.tla_ checks it, and ADR
0639 has what TLC found.

# THE SLOTS A CONTAINER'S PROCESSES GET

[[ *Slot*
:[ *Name*
:[ *Holds*
|  24
:  *SLOT_NETWORK*
:  the network space, for the sockets of the container's programs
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
  *make_user_map* and *make_host_name*; and, for a network of its own, a
  network space with *make_space*, put on a segment, given its settings and
  its published ports.
. The process, with *create*, and the view it runs in.
. *join* of the number space, the user map, the host name and the network
  space. The process becomes process 1 of the space and the root of the
  map.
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
*radix-host-name*(2), *radix-network*(2), *radix-network-space*(2),
*radix-directory*(2), *radix-resource-domain*(2), *radix-startup*(2),
*radix-processes*(7), *radix-files*(7), *radix-linux*(7), *radix-ipc*(7),
*radix-proc*(5), *firewall*(8), *linuxd*(8), *hull*(1)
