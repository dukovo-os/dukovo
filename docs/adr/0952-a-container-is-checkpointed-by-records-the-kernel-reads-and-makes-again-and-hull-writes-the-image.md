<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0952. A container is checkpointed by records the kernel reads and makes again, and Hull writes the image

- Status: Accepted; shared mappings of files on disks since
  [1423](1423-a-checkpoint-keeps-where-a-shared-mapping-s-file-is.md)
- Date: 2026-12-12

## Context

Hull (ADR 0635) refused `checkpoint` and `restore`, and `podman container
checkpoint` and `restore` had nothing to call. The freezer (ADR 0941) holds
a domain's threads still, but the state of a container lives in many
objects: process and thread records, address spaces, open files, a number
space, a network space, and the memory filesystems of its view. People
checkpoint a container to move it to another machine, to keep it across a
reboot, and to stop and start a long job.

Three ways were weighed.

1. **The kernel writes and reads the image.** One call each way, but the
   kernel would parse an untrusted image of any size, and every change of
   the format would be a change of the kernel.
2. **Port CRIU.** CRIU is built on Linux's own ways in: ptrace and a
   parasite injected into each process, `/proc/PID/map_files`, socket
   diagnostics over netlink, `TCP_REPAIR`, and `setns`. Radix has none of
   them, and adding them would be adding Linux's kernel.
3. **Records over capabilities.** The kernel reads the state of a frozen,
   settled domain's objects as versioned records, and makes objects again
   from records; Hull, which already holds the domain, the view, the
   number space and the network space, walks the container, writes the
   image, and at restore reads it and makes the container again.

## Decision

- **The third way.** `radix-checkpoint(2)` defines the records (version 2,
  `RECORD_MAGIC`, at most `RECORD_MAX` = 64 KiB each, bulk data in a file
  the caller names). The version goes up with every change to what an
  entry's value holds, so that an image of another build is refused for
  its version and not as damaged; the image names it too, in
  `hull.json`. The calls that read and make them are methods of
  radix-resource-domain(2) (ADR 0953), radix-process(2) (ADRs 0954 and
  0957), radix-address-space(2) (ADR 0955), radix-number-space(2) (ADR
  0956), radix-file(2) (ADR 0957), radix-network-space(2) (ADR 0958) and
  radix-directory(2) (ADR 0957). The kernel parses nothing but records
  of at most 64 KiB, and checks each one twice over: when it is read
  into values, and when the values are applied.
- **The image is Hull's, in format 1** (documented in `hull(1)`):

  | File | Holds |
  | --- | --- |
  | `hull.json` | The format, the record versions, the container's ID, the options, the clocks, the CPU (XSAVE component mask and the feature bits the psABI levels name), the page size, the parent image of a pre-dump, and the process tree |
  | `process-N.rec`, `thread-N-T.rec` | The records of process N and of its thread T |
  | `memory-N.json`, `pages-N.img` | Process N's regions, and its own pages, page-aligned |
  | `shared-K.img` | The pages of shared memory, or of a memory file no process holds open, by token K |
  | `files.json`, `files.img` | The open files by token, which slots of which processes hold each, and their bulk data, a SysV segment's bytes among it |
  | `ipc.json` | The SysV objects of an IPC namespace of the container's own |
  | `linuxd.json` | The netlink sockets linuxd serves, as its control socket describes them (`linuxd(8)`) |
  | `sockets.json`, `mapped.json` | The inet sockets, and the SHA-256 of every file a region maps |
  | `stats-dump`, `stats-restore` | CRIU's statistics image, which Podman's `--print-stats` reads |

  Hull creates the image and work folders with mode 0700 and the files
  with 0600, since the image holds the container's memory. A restore
  refuses a newer format, and a CPU that lacks an XSAVE component or a
  feature bit the image names.
- **Checkpoint** freezes the domain if it is not paused, settles it for up
  to 5 s (ADR 0953; the message names how many threads did not settle,
  and the container is thawed again), quiets a network space of the
  container's own unless it is a pre-dump (ADR 0958), walks the
  processes, asks linuxd for its netlink sockets, refuses what a record
  cannot carry before it writes anything large, writes the image,
  and then either thaws (`--leave-running`, or `--pre-dump`) or stops the
  domain with the space still quiet, so that no FIN or RST goes out, and
  deletes the container, as runc does. The image is synced to its disk
  before the domain stops, as nothing else holds the container then. A
  `hull.json` that was in the folder goes before the first file is
  written, and a checkpoint that fails removes the files it made, so that
  a folder with a `hull.json` always holds one whole image.
- **Restore** plans from the bundle's `config.json` as `create` does,
  builds the scaffolding as `create` does (domain with the spec's
  limits, number space with its clock offsets, user map, host name,
  view, memory filesystems, linuxd, keeper), and then makes the
  processes in tree order directly at their numbers (ADR 0954), gives
  the new linuxd the netlink sockets the image holds before any thread
  runs, and makes the SysV objects, the processes' memory (ADR 0955),
  their files (ADR 0957) and their sockets (ADR 0958). It never forks a
  process into place, as CRIU does. Any failure ends the domain and
  removes what was made, and `restore.log` says which record failed and
  why.
- **What is carried:** every process at its number, in its tree, groups
  and sessions, with threads, registers, signal state, timers, limits,
  credentials and seccomp filters; memory, with pages that processes
  shared after `fork` still shared; open files, pipes, Unix sockets
  (with descriptors in flight), event files, epoll sets, memory files,
  file locks and SysV objects; the netlink sockets linuxd serves, each
  of which takes the network space of the first process that calls on it
  after a restore; TCP connections, listeners and UDP sockets; the
  container's monotonic and boottime clocks; its console and the
  pseudo-terminals its programs opened, at the same `/dev/pts` numbers;
  and, with `--pre-dump`, most of its memory ahead of the last
  checkpoint, which then writes only the pages written since.
- **What is refused, with a message that names it:** a traced process, a
  process waiting for a `vfork` child, a process in a number space made
  inside the container, a native capability no record carries (a window, a
  device, a ring), a mapping of frames, a ring or a device, a raw or ping
  socket, a device file, a FUSE file of a server other than the domain's
  own, a Unix socket whose queue holds the credentials of a process
  outside the domain, a held file lock without `--file-locks`, a deleted
  file over 1 MiB, an established TCP connection, or one waiting for its
  listener's `accept`, without `--tcp-established`, a SysV segment no
  process attaches or that a process maps only part of, a process `hull
  exec` started, lazy pages and page servers.
- **Left out and said so.** The files of the memory filesystems
  (`/dev/shm` and `tmpfs` mounts) are not in the image: a restore makes
  those filesystems empty, so a file a process holds open or maps there
  fails the restore. A reopened `/proc` file takes a fresh snapshot
  of linuxd's. CPU times start again from zero, as CRIU's do. Queued
  inotify events are lost, as CRIU's are. A folder listing's position and
  a FUSE file of a server other than the domain's are not carried. Routes
  and addresses a container's own programs added to its network are not
  carried, as with Podman and CRIU on Linux: Podman makes the network
  again (ADR 0959).
- **Security.** An image is untrusted input. Hull parses it with sizes
  bounded and every number checked, and the kernel checks each record
  again. Restore can give a container nothing a `create` from the same
  bundle could not: credentials pass the user map's rules (ADR 0632) and
  stay within the bounding set; the spec's seccomp filter, taken from the
  bundle and not the image, is the first filter of every chain; memory
  loads only into the domain's new spaces and counts against its limit;
  files open through the container's view, so no path leaves it; sockets
  bind only addresses the network space holds, and repair needs the
  keeper's control of the space. As with CRIU's, a restored image runs
  with the restorer's container rights: restore only images you trust.

## Linux, and where Dukovo differs

Dukovo matches runc's command line and CRIU's coverage of what a container
holds (criu.org, "What can be checkpointed"). It differs in these ways:

- **No ptrace, parasite or `/proc` interfaces.** The kernel reads a
  settled domain's objects directly. A container is checkpointed only by
  its keeper, with the control right on its domain.
- **Restore makes processes at their numbers** instead of forking them in
  order.
- **The image is Hull's own format**, not CRIU's protobuf images. Only
  `stats-dump` and `stats-restore` use CRIU's layout, so that Podman can
  read them (ADR 0959). An image is not readable by CRIU, nor CRIU's by
  Hull.
- **The machine's own network stacks are out of reach.** A connection out
  through them has no record.

## Consequences

- `hull checkpoint` and `hull restore` work with runc's flags, and `hull
  resume` finishes a restore made with `--frozen` (ADR 0959).
- The kernel's checkpoint code is small enough to review as records and
  checks; a change of the image's layout is a change of Hull.
- Checks on both sides mean a fault in Hull's parser cannot make a
  container hold more than a `create` could. The parser has a fuzz loop
  that truncates, grows and flips each byte of an image.
- The boot case `containers-checkpoint` and the lab tests
  `containers/checkpoint` and `containers/migrate-export` and
  `-import` check the whole path; host tests check each record's round
  trip and each refusal.
- The row for checkpoint and restore in `docs/deferred.md` is closed.
  New rows record lazy pages and page servers, number spaces made inside
  a container, raw and ping sockets, connections the stack drops, queued
  inotify events, processes `hull exec` started, SysV segments no
  process attaches, netlink sockets' network spaces, memory filesystems'
  files, native objects other than the base slots, programs outside
  containers, pods, routes and addresses a program added, and the vDSO's
  signal frames.
