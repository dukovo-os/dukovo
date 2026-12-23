<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0639. A namespace call only ever narrows what a process sees

- Status: Accepted
- Date: 2026-12-04

## Context

A Linux program in a container could not make a namespace of its own.
`unshare` and `chroot` answered ENOSYS, `mount`, `umount2` and
`pivot_root` EPERM, and `clone` refused every `CLONE_NEW*` flag with EPERM
(ADR 0634). `setns` took only the namespace the process was in, a link
under another process's `/proc/<n>/ns` was linuxd's and linuxd served none
outside `linux run`, and a user map was made whole by radix-process(2)'s
`make_user_map`, with no `uid_map` to write (ADR 0632). A view (ADR 0215)
attached a place at a free path only, never detached it, and had no copy.
So the programs that sandbox themselves with namespaces, bubblewrap,
Chromium's sandbox, `unshare -r` and a nested Podman, could not run in a
container, and Hull (ADR 0635) refused every namespace path in a bundle,
which runtime-tools' `linux_ns_*` tests give.

Linux's namespaces nest by one rule: a process that makes or joins a
namespace needs the capability in the user namespace that owns it, so a
process in a container, whose user map is its own, can make namespaces
below its container's and join none outside it. Dukovo's namespaces are
its own objects (number spaces, user maps, views, host names, network
spaces, resource domains), and a capability is what holds one. The calls
can be written so that they only ever make an object below the caller's
or join one the caller already holds, and then the rule is a property of
the objects that TLA+ states and TLC checks.

## Decision

- **Linux's privilege rules for every call**, not "open to all". Making a
  namespace other than a user namespace needs CAP_SYS_ADMIN in the user map
  the caller is in; `mount`, `umount2` and `pivot_root` need it over the map
  that owns the caller's mount namespace; `chroot` needs CAP_SYS_CHROOT.
  Opening the calls to everyone would be safe on Dukovo, as a set-user-ID
  program gains no real right from a changed tree, but programs and LTP
  check Linux's EPERM, and the programs that matter make a user namespace
  first and then hold the capability.
- **Every namespace is below the caller's and owned by its map.** A
  namespace made, or joined, is owned by the user map the caller was in
  when it made or joined it, whatever map it enters later, and a join needs
  the capability over that owner, which a process holds only for its own
  map and the maps below it. Nothing changes unless every part of a call
  succeeds: a step that fails leaves the process as it was.
- **`unshare(flags)`.** `CLONE_NEWUSER` first, so that the program holds
  every capability in the new map when the rest are made. EINVAL for a flag
  that is not one of `CLONE_FILES`, `CLONE_FS`, `CLONE_SYSVSEM`,
  `CLONE_THREAD`, `CLONE_SIGHAND`, `CLONE_VM` and the `CLONE_NEW*` ones, for
  `CLONE_NEWTIME` (one clock), and for any flag in a process of several
  threads: Linux refuses `CLONE_THREAD`, `CLONE_SIGHAND`, `CLONE_VM` and
  `CLONE_NEWUSER` there and gives the calling thread alone what the others
  name, but the namespaces, the root, the working directory and the
  descriptors are the process's here, and an answer of 0 would leave the
  thread sharing what it takes for its own, or move the others. EPERM for
  `CLONE_NEWUSER` from a chrooted process or one whose user or group its
  map has no id for, and for any other `CLONE_NEW*` without CAP_SYS_ADMIN.
  ENOSPC for a user map 32 deep, a number space 8 deep (Linux allows 32;
  ADR 0631's limit stays) or a network space 32 deep. `CLONE_FILES`,
  `CLONE_FS` and `CLONE_SYSVSEM` alone are 0. `CLONE_NEWNS` copies the mount
  namespace (below), `CLONE_NEWUTS` and `CLONE_NEWIPC` copy the host names
  and the System V place, `CLONE_NEWPID` makes a number space for the
  process's children, `CLONE_NEWCGROUP` a cgroup namespace of its resource
  domain, and `CLONE_NEWNET` a network space (ADR 0638).
- **`clone` and `clone3`** with `CLONE_NEW*` do as `unshare` for the child
  before it runs; with `CLONE_NEWPID` the child is process 1 of the new
  number space. Linux's EINVALs stay: `CLONE_FS` with `CLONE_NEWNS` or
  `CLONE_NEWUSER`, and `CLONE_THREAD` with `CLONE_NEWUSER` or
  `CLONE_NEWPID`.
- **`setns(fd, nstype)`** takes a namespace file, from opening
  `/proc/<n>/ns/<name>` or from radix-process(2)'s `namespace_of`, or a
  process descriptor with `CLONE_NEW*` flags, which joins each namespace of
  that process, all or none (Linux 5.8). EBADF; EINVAL for a descriptor that
  is neither, for an `nstype` that is not the file's kind, for the process's
  own user map, for a number space that is neither its own nor below it,
  and for any join in a process of several threads; EPERM
  without CAP_SYS_ADMIN over the owner of the target and in the map it is
  in, and for a mount join without CAP_SYS_CHROOT too. After a user join the
  process has every capability in the map; after a mount join its root and
  working directory are the view's root. The kernel finds the target by a
  namespace file that holds the object itself (a number space, user map,
  host name, memory filesystem, view, resource domain or network space),
  and takes it before it lets the old one go.
- **Other processes' links.** `/proc/<n>/ns/<name>` and `uid_map`,
  `gid_map` and `setgroups` are the kernel's for every `n` in the caller's
  number space or below whose real user is the caller's (EACCES for
  another's, ENOENT for no such number), whether or not linuxd serves
  `/proc`. radix-process(2)'s `namespace_of` gives the kinds `network`,
  `ipc`, `mount` and `cgroup` too (version 16), the last three as files
  that `join` and `setns` take. The process's record holds what a
  namespace call changes and a `chroot` must not: its network space, its
  System V place, its mount namespace, the number space of its children and
  its cgroup namespace.
- **User maps** (radix-user-map(2), version 2). `user_map_pending`
  (radix-process(2), method 78) makes a map of the caller's own user below
  the map the caller is in, with no ranges, as `unshare(CLONE_NEWUSER)`
  does; every id inside it shows as the overflow id until `set_ranges` or a
  write to `/proc/<n>/uid_map` and `gid_map` sets them, once for each kind.
  A write is Linux's `map_write`: at most 340 lines of `inside outside
  count` in 4095 bytes, no overlaps, EINVAL for text it refuses, EPERM for a
  second write of the kind and for an outside range that is not within the
  parent's ids, and, unless the writer and the process that opened the file
  both hold CAP_SETUID (CAP_SETGID) in the parent (Linux's
  `file_ns_capable`), only one line of one id, the opener's own, and for
  `gid_map` only after `setgroups` holds `deny`. A process in a map it made
  below the person's acts for the ids that the maps compose, owns what they
  stand for, sees a file's owner by its own ids (the overflow id for one it
  has none for) and names the ids it gives by them (EINVAL for one it has
  none for); its capabilities count only over a file whose owner and group
  it has ids for, and it is never given a set-user-ID or set-group-ID
  program's ids. The kernel's own checks see the real user alone (ADR 0632).
- **The view stack** (radix-directory(2), version 18). A name of a view
  keeps a stack of what is attached to it. `attach_over` puts a place on top
  of what is there, as a mount lies over a mount, making the folders on the
  way (and turning an attached place on the path into a folder with the
  place under it, ADR 0640, so that a mount may go anywhere); `detach` takes
  the top away, which shows what lay beneath it again; `copy_view` copies a
  view, with every stack, for `CLONE_NEWNS`; `make_view_as` makes an empty
  view that shows its maker's mount namespace id, for a container with no
  mount namespace of its own. A walk crosses onto the top of a stack, so a
  name with one attachment costs what it did. A view belongs to the user map
  of its maker.
- **Locked attachments.** An attachment may be locked, as Linux's
  `MNT_LOCKED`: no `detach` takes it away (`not_permitted`; EINVAL from
  `umount2`), and `MS_MOVE` of it is EINVAL. `attach`, `attach_names`,
  `attach_under` and `attach_over` take the flag. A copy of a view made by a
  caller in another user map than the view's owner locks every attachment
  of the copy, as the mounts of a mount namespace copied into a new user
  namespace are locked; any other copy keeps each lock it had. **Hull
  attaches everything it attaches locked**, so no process of a container,
  privileged or not, detaches a mask or a read-only place. Linux leaves
  them unlockable for a container with CAP_SYS_ADMIN, but Podman's
  `--privileged` sets no masks, so nothing that works on Linux needs the
  gap.
- **The bind rule.** A plain bind of a path is refused (EINVAL) when any
  locked attachment lies beneath the path, on the attachment the path is
  on, including one hidden by a later attachment over its path; the path
  need not be an attachment's own. An `rbind` copies every attachment
  beneath it, hidden ones included, in their order and with their locks. A
  check of the visible attachments alone shows a masked place in two
  different ways ("What TLC found", below).
- **`mount`** takes `MS_BIND` and `MS_BIND | MS_REC`; `MS_REMOUNT |
  MS_BIND`, with or without `MS_RDONLY`, which makes the attachment at the
  target read-only or writable again (EINVAL if it is none, EPERM for a
  locked read-only one made writable, as Linux's `can_change_locked_flags`);
  `MS_MOVE`; the types `tmpfs`, which is a memory filesystem of its own, and
  `proc`, `sysfs` and `cgroup2`, which are the process's own `/proc`, `/sys`
  and `/sys/fs/cgroup` as its view shows them from linuxd (EPERM when it
  shows none, or when locked attachments over it a fresh mount would show
  past, as Linux's `mount_too_revealing`); and `MS_SHARED`, `MS_SLAVE`,
  `MS_PRIVATE` and `MS_UNBINDABLE`, which are taken and do nothing, as no
  mount propagates. EPERM for any other type, `mqueue` and every block
  device among them, for `MS_REMOUNT` without `MS_BIND` (a filesystem's own
  flags), and for a caller without CAP_SYS_ADMIN over the owner of its mount
  namespace; EINVAL for a plain bind with a locked attachment beneath it, a
  bind with no source, no type, and `MS_MOVE` of a locked attachment; EBUSY
  for a mount over the view's own root; ELOOP for a move into itself.
- **`umount2(path, flags)`** takes away the top attachment at `path`. EINVAL
  when `path` is no attachment's or is locked, and for `MNT_EXPIRE`
  (Linux expires on the second call); EBUSY when attachments lie on top of
  it, unless `MNT_DETACH`, which takes them too; `MNT_FORCE` is taken, and
  needs CAP_SYS_ADMIN in the machine's own map; EPERM as `mount`.
- **`pivot_root(new, old)`** copies the subtree at `new` into a new view,
  attaches the old root at `old` in it and makes it the caller's root and
  mount namespace; other processes keep theirs. EINVAL unless `new` is an
  attachment's and not locked and `old` is at or beneath `new`, and when the
  caller's root is not the root of its mount namespace; EBUSY when `new` is
  the root. With `old` the same place as `new`, as runc and crun call it
  (`chdir(rootfs)`, `pivot_root(".", ".")`), the old root stays on top of
  the new one until `umount2(".", MNT_DETACH)` lets go of it.
- **`chroot(path)`** makes the place or folder at `path` the caller's root
  and leaves its mount namespace as it is: ENOENT, ENOTDIR, ELOOP and
  EACCES as a walk, EPERM without CAP_SYS_CHROOT.
- **Hull** takes `/proc/PID/ns/NAME` and `/proc/self/ns/NAME` for the
  `network`, `pid`, `user`, `uts`, `ipc` and `cgroup` types, and joins that
  process's namespace, found through `namespace_of`, for the person's own
  processes alone. A `mount` path is refused: Hull builds a container's root
  in the mount namespace it has, and cannot do that inside another
  process's; a path of another form is refused. A mount namespace left out
  of `linux.namespaces` is the maker's, as a Linux container's is, through
  `make_view_as`. `hull features` lists the types in the annotation
  `org.dukovo.hull.namespace-paths`, and the `linux.sysctl` keys it takes,
  the four of ADR 0638, in `org.dukovo.hull.sysctls`.
- **A cgroup namespace** left out of a container is its maker's:
  `share_namespace` (radix-resource-domain(2), version 5) has the
  container's domain show its parent's or an ancestor's cgroup namespace
  id, and the domains made below it afterwards too.
- **What TLC found.** `kernel/radix/tla/Narrowing.tla` models the calls:
  `unshare` (user, space and mount), `open` of a path and of the namespace
  links, `bind` and `rbind` from a path or a descriptor, `umount` and its
  lazy form, `chroot` (`pivot_root` reaches nothing `chroot` does not),
  `setns`, `fork`, and passing descriptors. Container A's processes are root
  with every capability in A's map, the worst case. A's maker attached the
  root filesystem at `/` and masked `/u/l`, both locked. A process of
  container B, the same person's, hands A's processes descriptors of B's
  map, space and view. Two invariants hold in every state: `MaskHolds`, that
  no process of A reaches the masked place or B's root, and `StayInside`,
  that every map, space and view of A's processes is A's or below it.

  | Config | Bounds | Distinct states | Time |
  | --- | --- | --- | --- |
  | `Narrowing.cfg` (CI) | 4 maps, 3 spaces, 3 views, 4 mounts, seq 3, 2 descriptors | 18,604 | 7 s |
  | `NarrowingSpaces.cfg` (CI) | 4 maps, 5 spaces, 2 views, no new mounts | 1,044 | 2 s |
  | `NarrowingDeep.cfg` | 4 maps, 3 spaces, 3 views, 4 mounts, seq 4 | 328,032 | 1 min 53 s |
  | `NarrowingFork.cfg` | 4 maps, 4 spaces, 2 views, fork | 256,244 | 1 min 8 s |

  These are TLC 1.7.4 with 4 workers. Each rule of the specification is
  needed: without the umount rule TLC reaches the mask in 3 states, without
  the bind rule in 4, and without the setns rule (B's view) in 4. Without the
  copy rule both invariants still hold, as Hull locks its own attachments;
  the copy rule keeps a mask a container makes for itself from a nested user
  map, as Linux's `MNT_LOCKED` does, and the `containers-runtime` case checks
  it. The two configurations marked CI run with the kernel's other TLA+
  checks; the other two run before a change to the specification is pushed.

  TLC found three counterexamples while the specification was written, each
  now a rule and a test of the views' own (`kernel/fs/vfs/src/tests.rs`):

  1. `mount -t tmpfs none /u; mount --bind / /` showed `/u/l`: a folder
     attached over `/u` hides the locked mask at `/u/l`, and a plain bind of
     the root then showed the masked place at once. A plain bind counts the
     locked attachments a later attachment hides. The test is
     `a_plain_bind_of_the_root_is_refused_when_a_later_attachment_hides_a_locked_one`.
  2. `mount --rbind / /mnt; umount /mnt/u` showed it too: the copy of the
     folder over the mask took the mask's place when it was detached. An
     `rbind` copies the hidden attachments with their locks. The test is
     `an_rbind_of_the_root_keeps_the_mask_a_detach_of_the_copied_folder_shows`.
  3. `mount --bind /u /` with a locked mount at `/u/l`: the path need not be
     an attachment's own for a locked attachment beneath it to refuse a plain
     bind. The test is
     `a_plain_bind_of_a_path_that_is_no_attachments_own_is_refused_with_a_locked_one_beneath`.

## Consequences

- A program in a container makes user, mount, UTS, IPC, PID, cgroup and
  network namespaces as it would on Linux, within its capabilities, and
  none of them reaches a masked place, a read-only place or another
  container's spaces and files: TLC checks that no sequence of the calls
  does, and the vfs tests check each of the three counterexamples.
- A nested sandbox of the kind `unshare -Urmnpf --mount-proc sh` makes has
  its own process 1, `lo` and view in a container, and its `/proc/self/ns/*`
  differ from the container's. The `pivot_root(".", ".")` that runc and
  crun make works.
- runtime-tools' `linux_ns_nopath`, `linux_ns_path_type`, `linux_sysctl`
  and `config_updates_without_affect` run, which moves
  `containers-validation.txt` from 23 run and 35 waiting to 27 run and 31
  waiting. `linux_ns_itype` waits for a container with no `pid` or `user`
  namespace of its own, and `linux_ns_path` for a run as root, as it runs
  `unshare --ipc` and the others without a user namespace, which Linux
  allows only to root.
- ADR 0215's views stack and detach, ADR 0632's maps nest and are set once,
  ADR 0634's `setns` takes any namespace and the links of the other
  processes are the kernel's, and ADR 0635's refusal of a mount namespace
  left out and of a namespace path go, but for a `mount` path.
- Process version 16, directory version 18, user_map version 2,
  resource_domain version 5 and linux_call version 3 rebuild every port
  once, with ADR 0638's.
- The tests: `linux-core` runs on Linux too (`unshare_user`,
  `unshare_kinds`, `setns_back`, `setns_errors`, `clone_newpid` and
  `mount_rules`, the last skipping outside a container), so its
  expectations are Linux's; `containers-runtime` runs `unshare -r`, the
  mount calls in a copy, the masks, a nested sandbox, `nsenter` into a
  sibling's network space (EPERM) and a join by path as the person;
  the host tests cover the uid_map parser and every errno above, the view
  stack and its rules, and Hull's plan for every namespace path.
- **Not yet:** mount propagation, so that `MS_SHARED` and `MS_SLAVE` do
  nothing; `pivot_root` of other processes' roots; `CLONE_NEWTIME`;
  mounting block devices; a `proc` mount that shows a nested number
  space's processes, where it shows the container's; joining a namespace
  by a bind-mounted file, which Hull's `/proc/<pid>/ns/<name>` paths
  replace; namespaces, a working directory and descriptors of one thread;
  Linux's `verify_root_map`;
  set-user-ID, set-group-ID and file capabilities for a program reached
  from a user map below the capability's; and joining another process's
  mount namespace by path. Each has a row in `docs/deferred.md`.
