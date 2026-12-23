<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0632. A user map shows a container's owners and modes from the records its files keep

- Status: Accepted; a user map may be made below another, with its ranges
  set once, since
  [0639](0639-a-namespace-call-only-ever-narrows-what-a-process-sees.md);
  amended by [1157](1157-files-a-user-map-s-maker-makes-as-themselves-keep-no-owner-record.md)
- Date: 2026-11-30

## Context

A rootless container is run by one person, but its files belong to many
users: root owns most of an image, and its other users (a web server's
`www-data`, a database's `postgres`) own theirs. Linux gives such a
container a user namespace, whose `uid_map` makes a range of the
person's subordinate ids each of the container's, and the files really
belong to those ids. Dukovo has one owner for a person's files, the
person: the second gate (ADR 0214) checks the name a capability acts
for, user 0's set-ID calls of the Linux table allow only the caller's
own ids (ADR 0610), and nothing shows a file as owned by anyone but its
real owner.

containers/storage already has the answer for a filesystem that cannot
keep the container's owners: its `force_mask` option keeps every file
the person's, with a mode the person can always read and write, and
writes the owner, group and mode the container sees in the attribute
`user.containers.override_stat`, as `uid:gid:mode:type`. Podman reads
that record back when it runs with such storage.

## Decision

### Maps and the mapped gate

- **A user map.** radix-process(2)'s `make_user_map` (method 73) makes a
  map of the caller's own user from ranges of inside ids, each with the
  outside ids it stands for, as `uid_map` and `gid_map` lines give them:
  at most 340 of each (`RANGES_MAX`, Linux's limit), each of at least one
  id, none reaching 4294967295, and none overlapping inside, which
  Linux refuses too. The outside ids are shown and checked against
  nothing: every inside id is in truth the map's maker. The map is a new
  kind of object, 29 (`user_map`), with the new interface user_map
  (0x0038) version 1: `info` gives its ranges, its maker and its number,
  for linuxd's `/proc/<n>/uid_map` and `gid_map`. Its *read* right asks
  `info`; its *write* right lets `map_owners` give it to a directory.
- **A capability that shows a map's owners.** radix-directory(2)'s
  `map_owners` (method 60, version 16) puts in a slot a capability to
  the directory whose name carries the map. What is opened or made
  through it keeps the map. It has the directory capability's rights but
  *bypass*, which no mapped capability has: what its holder reaches is
  the person's.
- **What a file shows through it.** The owner, group, mode and kind of
  its record, or with none its real owner and group as the map shows
  them (the maker as the inside id the map gives the maker's outside id,
  anyone else as 65534, Linux's overflow id) and its real mode. A record
  is read as containers/storage's `parseOverrideXattr` reads it: three
  parts or more, decimal ids, an octal mode with the set-ID and sticky
  bits, and a type known by how it starts (`file`, `dir`, `symlink`,
  `pipe`, `socket`, `block-MAJ-MIN`, `char-MAJ-MIN`). A record that does
  not parse shows the real values and is logged, once each time it is
  read from the disk. `stat` is rewritten as it is copied out, never in
  the node.
- **The mapped gate.** Every check through a mapped capability is made
  twice. The real gate is unchanged, with the person's name and the
  file's real owner and mode, so a container can never reach what the
  person cannot. Then the same check is made against what the file
  shows, with the caller's credentials inside the map, as Linux's
  `generic_permission` checks a process in a user namespace:
  CAP_DAC_OVERRIDE, CAP_DAC_READ_SEARCH, CAP_FOWNER, CAP_CHOWN and
  CAP_FSETID count only over a file whose shown owner and group the map
  holds (`capable_wrt_inode_uidgid`). Sticky directories, protected hard
  links, `utimensat`, and the owners of extended attributes are checked
  the same way.
- **Changes write the record.** chown and chmod through a mapped
  capability are refused unless the real owner is the person, then
  checked inside by Linux's `chown_ok`, `chgrp_ok` and `setattr_prepare`
  (an id the map does not hold is `EINVAL`), and write the record, never
  the real owner. A new mode sets the real one to containers/storage's
  forced mode: 0700 for a directory, 0600 for a file or 0700 if any
  execute bit is asked for, and a link's stays 0777. A node made through
  a mapped capability gets a record of the caller's file-system ids
  (with a set-group-ID directory's group, as `inode_init_owner` gives
  it) and the mode asked for less the umask, and the forced mode; if the
  record cannot be written the node goes again. A filesystem that keeps
  no attributes keeps no record. A memory filesystem (`fs::shm`: a
  container's `/dev` and `/dev/shm`) keeps the record alone, in memory,
  so that what a container's users make there shows their owners, and
  PostgreSQL's processes open the shared memory segments of their
  postmaster.
- **The record is hidden.** Through a mapped capability `listxattr`
  leaves the record's name out, `getxattr` and `removexattr` of it are
  `ENODATA`, and `setxattr` of it is `EPERM`.
- **Devices open as on `nodev`.** A file whose record shows a block or
  character device fails to open with `EACCES`: containers get their
  devices as bind mounts in `/dev`.
- **A cache of the record.** Btrfs, ext4 and tmpfs keep a node's record
  in an `OwnerCell` beside its access list's `AclCell`: a spin lock over
  a small state and the record, never held across `get_attribute`, which
  is read first, the cell then set if nothing changed the attribute
  meanwhile. Setting or removing the attribute forgets it.
- **Writes.** A change of a file's contents or size through a mapped
  capability first takes from the file what would run it with more than
  its writer has: its record's set-user-ID bit, the set-group-ID bit when
  its group may run it, and its `security.capability`, as Linux's
  `file_remove_privs`. Linux keeps them for a writer with CAP_FSETID in
  the machine's own user namespace, which no process in a map is, so the
  map's root loses them too. Every write, cut, `fallocate`, clone and
  open with O_TRUNC goes through one place in the vfs,
  `Location::contents_change`, which refuses the change if one of them
  cannot be taken, and not if the look for it fails; the `OwnerCell` keeps
  that a file has nothing to take, so a second write does not look, and a
  write through a capability with no map never does.

### Credentials inside a map

- **A process in a map.** A process gains a place in a map, `Inside`:
  the map, and its Linux credentials there (real, effective, saved and
  file-system user and group, up to 32 other groups, the permitted,
  effective, inheritable, bounding and ambient capability sets, and the
  securebits). `fork` gives the child its own; `exec` keeps the map and
  changes the credentials. Joining a map is a later method's; until it
  comes, no process has a place in one.
- **One record of credentials.** A process's place in a map is kept with
  the name it acts for (ADR 0214) in one record on the heap, as Linux's
  `struct cred`: a record never changes once a process has it, a child
  `fork` makes shares its parent's, and a change makes a new record and
  puts it in place of the old one whole. The process holds a pointer to
  it in 16 bytes, under a spin lock held only to copy or replace the
  pointer: a change is made with no lock held, and put in place only if
  no other came first, else made again from that one. The process object
  is built on the stack (ADR 0058), where each field costs its size
  twice; what a process's credentials come to hold joins the record, not
  the object.
- **Linux's rules.** `radix_linux::credentials` holds them, with host
  tests: the `setuid` family and `setgroups` within the map's ids with
  CAP_SETUID or CAP_SETGID, else among the process's own; an id outside
  the map is `EINVAL`; `setgroups` is `EPERM` until the map has groups;
  the capability changes of leaving or becoming root
  (`cap_emulate_setxuid`, `SECBIT_KEEP_CAPS`, and the file-system set
  for `setfsuid`); `capset`'s rules; `PR_CAPBSET_READ`,
  `PR_CAPBSET_DROP`, `PR_SET_KEEPCAPS`, `PR_SET_SECUREBITS` and
  `PR_CAP_AMBIENT`; and exec's, with a set-ID program's record owner as
  its effective id when the map holds it and `no_new_privs` is not set,
  and the file capabilities of a `security.capability` record of
  revision 2, or of revision 3 for the map's root. They are those of the
  file whose code runs: a script's own count for nothing, as its
  interpreter opens it by its path afterwards, when another file may be
  there. A program that gets more than its runner had (Linux's
  `secureexec`) is told so in `AT_SECURE`. The Linux table's
  credential calls use them for a process in a map; outside any map
  nothing changes.
- **Who a mapped check acts for.** The caller's file-system ids, other
  groups and effective capabilities inside the capability's map, from
  the record of its credentials, which a call copies at its first mapped
  check and keeps to its end, as Linux checks with the credentials a
  call began with. A process in no map acts as the inside ids the map
  gives its real user and group, with no capabilities inside, as Linux
  has a caller outside a user namespace use an idmapped mount: the maker
  acts as the inside id its own outside id stands for, and anyone else
  as the overflow id. A process in another map acts as the overflow id
  with none.
- **Setting credentials.** radix-process(2)'s `set_credentials` (method
  71) sets the credentials of the caller's own process, or of one it made
  that has not run, from a `Credentials` block: `invalid_argument` unless
  the process is in a map and every id is the map's, effective is within
  permitted and ambient within permitted and inheritable; for the
  caller's own, and for any process when the caller is in a map,
  `not_permitted` for a change Linux's calls could not make.
- **No native call gives a program in a map more there.** A program in a
  container can make Radix's calls as well as Linux's, so each that
  touches a process's place in a map follows Linux's rule for a caller in
  one. A process it makes with `create` is in the map with its maker's
  credentials, never outside. Its `join` of a user map needs
  CAP_SYS_ADMIN over that map, and the process it puts there is the map's
  root within the caller's bounding set; its `join` of another space needs
  CAP_SYS_ADMIN in its own map, and `namespace_of` gives it only what it
  could join. It may not `restore` a process, whose record names any
  credentials. It is always under `no_new_privs`: a program of Dukovo's
  sets up what the programs it runs start with (their root, descriptors
  and the endpoint their calls are forwarded to), which a program with
  more than its runner could not trust. A caller in no map, as Hull and a
  container's keeper are, acts for the person, whose every process a map
  holds, and is asked for none of this.
- **Two users of one map.** The kernel's checks of a call on another
  process ask for the person each acts for (ADR 0214), who is one person
  for the whole of a container. When both are in maps, Linux's own rule is
  asked too, of the ids they have there, which are compared in the ids
  outside their maps when the maps differ: for `kill` (with SIGCONT's
  exception for a session), the priority and scheduling calls, `prlimit`
  and `trace`, or CAP_KILL, CAP_SYS_NICE, CAP_SYS_RESOURCE or
  CAP_SYS_PTRACE over the target's map. PRIO_USER names the processes of a
  user of the caller's map.
- **The startup slot.** radix-startup's `SLOT_USERS` (60) is where a
  program is given a map, for linuxd; a program's own slots start after
  it.

### What the design asked for and this does otherwise

- The design kept a record cache in "the node's common part", which
  nodes have none of: each filesystem that reads attributes from a disk,
  and tmpfs, keeps an `OwnerCell`; the default reads the attribute each
  time.
- `UserMap` keeps its maker's group too, which mapping a real group back
  needs; `groups_set` is not a flag but whether the map was given groups,
  as a map's ranges never change after it is made. `keep_caps` is the
  securebit `SECBIT_KEEP_CAPS`, as Linux keeps it.
- A record of three parts shows the node's own kind.

## Consequences

- Podman's storage, with `force_mask`, can unpack an image as the person
  and show the container its owners and modes; a container's root can
  chown and chmod within its files without the person's files ever
  belonging to anyone else.
- `stat` through a mapped capability costs a record read, cached after
  the first on Btrfs, ext4 and tmpfs.
- The vfs unit tests check records' parsing and writing, maps'
  refusals, the mapped gate against a table of Linux's answers, and a
  mapped tree; radix-linux's check the credential rules. The posix boot
  test `users` checks a mapped tree on Dukovo, a mapped memory
  filesystem, and what the native calls give a program in the map.
  linux-core's `credentials` and `users` cases run only when named, in
  the container `containers-runtime` makes for them, and pass on Linux in
  a user namespace.
- Until a process can join a map, every mapped check acts for a process
  in no map, with no capabilities inside: the person's processes can
  chown a file through a mapped capability only to their own inside ids
  and read only what the file's shown mode lets them, and
  `set_credentials` answers `invalid_argument`.
- System V IPC objects and snapshots still use the person's name, and a node
  made through a mapped capability gets no access list from its directory's
  default one.
