<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0957. An open file is saved as a record under an identity token, and made again by the call that makes it

- Status: Accepted; amended by [1158](1158-a-process-s-maker-gives-it-a-session-on-a-terminal-before-it-runs.md): a new console takes part of the old one's record
- Date: 2026-12-12

## Context

A container's descriptors hold many kinds of open file: files, pipes,
Unix sockets with queues and descriptors in flight, event files, epoll
sets, memory files, file locks, terminals, SysV objects and sockets of a
network space. Two descriptors, in one process or two, that share an open
file description must share it after a restore. Linux's CRIU covers most of
these kinds, with the exceptions criu.org lists.

## Decision

- **Identity tokens.** Each open file description, pipe, datagram queue,
  terminal and shared pages object has a token: SipHash-2-4, keyed with a
  random key of this boot, of the object's kind and a number. That number
  is the serial number a pipe, a terminal and shared pages were given when
  they were made, and where a description or a datagram queue is in the
  kernel's memory. A token says only "the same object", and only within
  one checkpoint: none of a frozen domain's open files goes while they are
  described, so no two of them are ever at one place, but a later one may
  be where an earlier one was. Hull compares no token with one it kept.
- **Reading.** `describe` (radix-process(2) version 19, method 84) writes
  the record of the open file in a process's slot, with its bulk contents
  (a pipe's or socket's queue, a small deleted file's data) in a file the
  caller names, and answers the file's size and its data's size. Two slots
  that answer the same token hold the same open file. A `slot` with its
  top bit set (`IN_FLIGHT`) names a file in flight in a Unix socket's
  queues by the socket's slot and the file's place among its files in
  flight. A slot below `SLOT_FD_BASE` and a capability to anything but a
  file, a directory or an event queue is refused as `native_object`, and a
  kind of file no record carries as `file_kind`: the keyboard, mouse,
  framebuffer, tunnel, capture, audio, crash and IPMI files, raw and ping
  sockets, and a FUSE file of a server other than the domain's own.
- **Records by kind:** the path in the view and whether deleted; the
  pipe's end, size and queue; a Unix socket's type, state, names, peer,
  options, credentials passing, shutdown, queue and listening queue; a
  counter's value; a timer file's clock, time left, interval and
  expirations; a signal file's mask; a process file's target; a watch
  file's watches and an epoll set's entries; a memory file's name, seals
  and size; locks; a terminal's termios, size, unread input, session and
  foreground group; and for a TCP or UDP socket the file record followed by
  a socket record (ADR 0958). A file with an offset of its own is read by
  position. A listing's position in a folder is not carried; the folder
  starts again at its first entry.
- **`copy_out`** (85) gives the caller a description of its own of a memory
  file or a file of a filesystem in a process's slot, or in flight, on a
  frozen domain, so that Hull reads its content. The description has the
  read right and its own offset, so the process's does not move. A file
  opened only to write is carried by its content too, so the read right
  is added beyond the rights the process holds the file with, but only
  for a description that acts for the caller: its name is the caller's
  user, or it was opened through a user map whose space the caller made,
  as everything a container of the caller's opens or makes is. Any other
  description, such as a file a process outside sent in, the process must
  already hold with the read right (`missing_rights` otherwise). The
  caller's own name must also pass the second gate to read the file, as
  the opener of `/proc/PID/fd/N` must on Linux: a container's files are
  its maker's there. It reads nothing the caller's own name may not, and
  adds no power beyond what the control right gives through
  `address_space` and `give`. A deleted file's content goes through
  `copy_out`, up to 1 MiB (CRIU's ghost limit); larger is refused.
- **Making them again.** Hull makes each object by the ordinary call: open by
  path through the container's view, `pipe`, `socket_pair`, `socket`,
  `event_counter`, `timer_file`, `signal_file`, `process_file`,
  `watch_file`, `event_queue` and `memory_file`. Then `restore` (radix-file(2)
  version 16, method 47) gives the file what no ordinary call sets, from the
  record and its data file, with the numbers of the container's number
  space: queued bytes and records, with the files in flight in them,
  whose slots `passed` lists in message order; a socket's names, options and
  peers; a timer's time left and expirations; a counter's value; a
  terminal's state; a watch file's numbers; locks; a read-by-position
  file's offset. The file must be of the record's kind (`wrong_kind`).
  The caller must hold the file's only capability, and nothing may ever
  have read, written or sent it (`busy`), so that what `restore` gives
  reaches only the programs the caller then gives the file to. A Unix
  socket takes only a name it is bound to, or any name if it is a
  connected stream socket, whose name reaches no other socket
  (`not_permitted`): Hull binds a listening socket, a socket made alone
  and each end of a datagram pair to its name before it restores it.
  A name the keeper binds shows the keeper's owner and mode, so Hull
  carries the owner, group and mode each bound name showed in the
  container's view at the checkpoint (`name_access` in _files.json_),
  refuses an owner or group the container's maps do not hold, and gives
  the name its mode back through the view, as CRIU does. The keeper is
  in no user map and so has no capabilities in the container's: the
  kernel gives it no owner or group but the inside ids the map gives its
  own (`not_permitted`), and the restore's log says which names keep
  those.
- **Descriptors in flight** are described by token like any file and may be
  held by no process; Hull makes them and passes their slots in `passed`.
  As a file once sent is restored no more, Hull restores each file in
  flight, held or not, before every socket that carries it. Credentials
  of processes in the domain are carried as container numbers; those of
  a process outside it refuse the checkpoint (`foreign_credentials`). A
  Unix socket's peer, and a queued datagram's sender, is carried as the
  user it acts for and that user's group, which `restore` takes only as
  the caller's own, and the real and effective ids a Linux program reads
  for it (`SO_PEERCRED`, `SCM_CREDENTIALS`) as the container's user map
  numbers them; `restore` takes those back through the map of the
  container's process 1, and refuses an id the map does not hold
  (`invalid_argument`), or, where the map's outside ids are the machine's,
  any but the caller's (`not_permitted`). A
  socket cannot hold itself in flight (`fs/socket/flight.rs`), so no
  kernel leaves files in flight in each other; Hull refuses an image
  that has them, naming the files, as no order restores each before it
  is sent. Restore puts files into queues by the same `SENDING` rule.
- **Epoll entries** are added after every target exists, and readiness is
  looked at again as each is added, so no event is lost.
- **Stdio from outside.** A pipe or socket whose other end no process of
  the domain holds is outside. If process 1 holds it as its descriptor 0,
  1 or 2, it becomes the new monitor's matching stdio at restore;
  otherwise it is refused, named.
  A connected stream socket whose other end was closed is not outside:
  its record says so (`PEER_CLOSED`) when nothing writes what it reads
  and nothing reads what it writes, which a close and a shutdown of both
  ways leave alike. Hull makes it as a pair, restores this end with its
  queue, and then closes the other, so that it reads what was left, then
  the end, and its writes fail with EPIPE, as on Linux, where the peer's
  close leaves the socket the same way. One whose other end still reads
  or writes, outside the domain, stays refused.
- **Locks.** With `--file-locks`, each `flock` and record lock the domain
  holds is written with its owner, range and kind and taken again before any
  thread runs; without it a held lock refuses the checkpoint, as runc's does.
- **Terminals.** `pts_instance` (radix-directory(2) version 19, method 66)
  makes a folder of pseudo-terminals of its own, with its own `ptmx` and
  numbers from 0, as Linux's `newinstance` `devpts` does. Hull mounts one
  for each container (it was one `/devices/pts` for the whole machine, so
  a container with a terminal saw every pseudo-terminal of its maker's). A
  terminal a container's program opened is inside the domain; restore opens
  the container's `ptmx` and `restore` on the fresh master takes the
  record's number (`occupied` if it is taken), then the slave is opened by
  its path, so a shell under tmux, screen or sshd comes back attached at the
  same `/dev/pts/N`. The console Hull made for `-t` is outside the container:
  at restore Hull makes a new one, which still comes from the machine's
  `ptmx`, sends its master over `--console-socket`, and sets its state.
- **SysV objects** are tables of the memory filesystem, not files.
  `ipc_records` (radix-directory(2) method 67) writes a record for each
  segment and semaphore set of the memory filesystem at a path: kind,
  number, key, owners, mode, times, a set's values, undo entries by machine
  number, and a segment's pages token. `ipc_restore` (68) makes one at its
  number and key. Both need the read or write right and the bypass right,
  which `memory_filesystem` gives the filesystem's maker: the keeper keeps
  that capability for the container's life and calls both, and
  `ipc_attach` of a restored process's segments, through it, while the
  view gives the container the filesystem narrowed to read, write, copy
  and transfer. The right reaches nothing past the filesystem, as a path
  stays beneath it and a view made from it takes only capabilities with
  the bypass right. A container in its maker's IPC namespace, whose
  objects are the machine's `/devices/shm`'s, or in another process's,
  whose objects are that process's, is refused at checkpoint.
  A segment's pages go to `files.img`, every one, in the place `ipc.json`
  gives, from where `ipc_restore` reads them. The files of the memory
  filesystems the view mounts (`/dev/shm` and tmpfs folders) are not in
  the image: a restore makes those filesystems empty (ADR 0952).
- **Regular files** are reopened by path with the record's flags and offset,
  their type and size checked, and a file a region maps is checked by the
  SHA-256 in `mapped.json`, so a library that changed between checkpoint
  and restore is caught rather than run.

## Linux, and where Dukovo differs

Dukovo matches CRIU's coverage: regular files, pipes, FIFOs, Unix sockets
of every type with queues, eventfd, epoll, timerfd, signalfd, inotify's
watches, memfd with seals, locks and the console. It differs in these
ways:

- **Descriptors in flight are carried,** which CRIU refuses from outside
  the dumped tree.
- **Queued inotify events are lost,** as CRIU's are.
- **A reopened `/proc` file takes a fresh snapshot,** as linuxd's FUSE
  handles hold a snapshot made at open.
- **A folder listing's position and a FUSE file of a foreign server are not
  carried.**
- **Hull's `-t` console comes from the machine's `ptmx`,** not the container's.

## Consequences

- Each kind is checked by a describe and restore round trip in host tests,
  with the in-flight order, locks and the refusals.
- A container sees only its own pseudo-terminals.
- The rows for the file kinds no record carries are in `docs/deferred.md`.
