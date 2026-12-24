<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0614. A memory file is a file of a memory filesystem no directory holds, with seals

- Status: Accepted
- Date: 2026-11-23

## Context

Linux's `memfd_create` gives a program a file in memory that no directory
holds: it is read, written, sized and mapped as any file, shared with
another process by passing the descriptor, and goes when the last
descriptor and mapping go. Seals let a receiver trust it: once sealed, the
file cannot shrink, grow, be written or be sealed further. Wayland
compositors, browsers, language runtimes and sandboxes use it to share
memory without a name another process could open. Radix's shared memory
filesystem on `/devices/shm` (ADR 0490) already keeps files whose pages
every mapping shares (`SharedPages`), but only in a directory a sandbox
must hold.

## Decision

- **A memory file is a file of a second filesystem of the `/devices/shm`
  kind** (`fs/shm`'s `memory_file`), which no directory of any tree
  holds: radix-process(2)'s `memory_file` (version 13) makes one in a slot,
  read-write, so a program whose sandbox has no `/devices/shm` has memory
  files all the same. Its pages are a `SharedPages`, as a shared
  anonymous mapping's are, so a shared mapping of it maps the very pages
  every other process maps; it is sized, read, written and mapped as a
  file of `/devices/shm`. Its name, at most 249 bytes, appears only in
  radix-file(2)'s `path`, as Linux's `/memfd:NAME (deleted)`.
- **What memory files hold is counted twice** (`Room`): all of them, and
  the memory filesystems that `memory_filesystem` makes, hold half of
  memory together at most, as a tmpfs may; and the pages of each are
  charged to one resource domain, the maker's, or the one the maker names,
  on which that takes the right to make a process in it. The charge goes
  back when the page does, however long the file outlives its maker.
  Without it a container with a small memory limit could fill the room
  through one memory file and leave everyone else's writes no space. A
  page either count refuses is a full file: `write` fails with no_space
  and a touch is SIGBUS, never the end of a program that only maps
  another's file. A filesystem's own size, if it is given one, bounds its
  files the same way, and not its System V segments, which Linux keeps
  elsewhere. `/devices/shm`, which every service shares, has a room of its
  own and no domain.
- **Seals** are radix-file(2)'s `seal` (version 14), whose bits are Linux's
  `F_SEAL_` bits: `seal`, `shrink`, `grow`, `write`, `future_write` and
  `exec`. The file's `SharedPages` keep them, so the paths that size,
  write and map it see them where the change is made: a write or a size
  change a seal forbids fails with not_permitted, a shared writable
  mapping of a file sealed with `write` or `future_write` is refused,
  adding `write` while the file is mapped shared and writable fails with
  busy, and nothing is added once it is sealed with `seal`. A file made
  without `allow_sealing` starts sealed with `seal`, and one made with
  `no_exec` starts sealed with `exec`, as Linux's `MFD_NOEXEC_SEAL`.
- **The Linux table** gives `memfd_create` and `fcntl`'s `F_ADD_SEALS` and
  `F_GET_SEALS`; the flags (`MFD_CLOEXEC`, `MFD_ALLOW_SEALING`,
  `MFD_NOEXEC_SEAL`, `MFD_EXEC`) and the seal bits are checked in
  `radix_linux::memfd`, with host tests. `MFD_HUGETLB` is EINVAL, as on a
  Linux without huge pages. Dukovo's C library's `memfd_create` and
  `fcntl` make the same calls; mlibc patch 0121 takes `memfd_create` and
  its flags out of mlibc's Linux option.

## Consequences

- A memory file needs no capability but the process's own: anything that
  passes a descriptor can share memory, and a receiver checks the seals.
- A page of such a file counts once for the file, and once more for each
  process that maps it, as every page a process maps does. In a container
  both counts are the container's, so N pages that P of its processes map
  take N times P + 1 of its memory limit, where Linux takes N. What is
  written with `write` and mapped by no one counts once.
- The `posix` boot test runs `memfd.c` natively and under
  `linux-programs`: writing, mapping shared across `fork`, each seal's
  refusal, busy for `write` over a writable mapping, and `seal` itself.
- `mremap` of a memory file's mapping that would grow it is still ENOMEM
  (docs/deferred.md, for the seccomp and JIT step of Phase 18).
