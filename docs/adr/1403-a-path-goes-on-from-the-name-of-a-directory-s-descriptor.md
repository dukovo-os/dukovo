<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1403. A path goes on from the name of a directory's descriptor

- Status: Accepted
- Date: 2026-12-28

## Context

A process that shuts itself in lets go of its root directory and keeps the
directories it was handed, as descriptors (ADR 1400). `openat` and its kin
work beneath those. A library that wants a path does not: SQLite, a disk cache
and most others open files by name.

The web engine's network process is one: it holds the folder of its cookies
and that of its cache, and nothing else of the file system. Linux's engine
has a second process open files for it, by a list of paths. That process is
as strong as the one it stands beside, and each file costs a round trip.

`/devices/fd/N` names a descriptor already (ADR 0084). On Linux a path goes on
from such a name, as it leads to a directory like any other.

## Decision

- **`/devices/fd/N/rest`, and the same in `/dev`, is `rest` beneath the
  directory of descriptor N**, for every call of the C library that takes a
  path. It is what `openat(N, "rest")` finds. The kernel resolves it beneath the
  directory's capability, so `..`, a link and an absolute link lead a process
  without a root nowhere outside (EXDEV). One with a root has them followed from
  there, by the path that the directory was opened with (ADR 0089).
- **It gives nobody anything.** The path is a way to write `openat`: the kernel
  sees the descriptor and its rights, and a process that holds none for the
  directory has no name for it.
- The path has to be absolute as it is given. A name that is found by way of
  a link or the working directory is not looked for, as in ADR 0084.
- `realpath` gives such a path back by the same name, as a process without a
  root has no other for the file. `chdir` makes the directory's own path the
  working directory, as `fchdir` does, and fails with ENOSYS where that does, or
  with ENOENT if another directory has that path by now.
- **Only a path that leads out is tried again from the root.** A rename or a link
  between two filesystems fails with EXDEV too, and at once: the directory's path
  is only noted, and by now it may lead to another one with other files. A path
  that does lead out is tried again only if the noted path still leads to the
  descriptor's directory, by filesystem and file number. One that starts with
  `..` goes by the noted path as before (ADR 0089).
- **A path that starts from no descriptor of the caller's never fails with
  EBADF.** Without a root, or beneath a descriptor that is not open, there is
  no such file: ENOENT, which libraries expect of a path. What is beneath a
  descriptor of no directory fails with ENOTDIR, by its name and by `openat`
  alike, where it failed with EOPNOTSUPP.
- A path with `..` after its start is given to the kernel beneath its descriptor
  first, and goes from the root only if it leads out. So `a/../b` works without
  a root.

## Consequences

- A process with no root gives any library a path to a directory that it was
  handed. No kernel change and no process beside it is needed.
- A path is good for as long as the descriptor is open, and for this process
  alone: another one has its own number for the directory, or none. A Unix
  socket bound by such a path has it as its address, which means another
  directory, or none, to whoever answers by it, as Linux's `/proc/self/fd` does.
  Such a socket is to be connected, or named by another path.
- `userspace/posix/files.c` covers the paths, and `confine.c` a process with
  no root.
