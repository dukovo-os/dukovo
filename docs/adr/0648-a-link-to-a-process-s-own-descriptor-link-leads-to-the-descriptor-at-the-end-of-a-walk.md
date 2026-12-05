<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0648. A link to a process's own descriptor link leads to the descriptor at the end of a walk

- Status: Accepted
- Date: 2026-12-05

## Context

The Linux table answers a process's own `/proc/self/fd/<n>`, `/dev/fd/<n>`,
`/dev/stdin`, `/dev/stdout` and `/dev/stderr` itself, before any walk, and
a call that follows one of them goes to the descriptor (ADR 0620). A link
met part-way through a walk is linuxd's, served as a link to the path the
descriptor was opened by, or to `pipe:[n]`, `socket:[n]` or
`anon_inode:[kind]` for an object that has none.

Container images often make a log file a link to the standard output or
error: nginx's official image has `/var/log/nginx/access.log` linked to
`/dev/stdout` and `error.log` to `/dev/stderr`, so that the container's
log has them. A walk of `/var/log/nginx/error.log` follows the image's
link to `/dev/stderr`, then the container's `/dev/stderr` to
`/proc/self/fd/2` (as runc makes it), and then linuxd's link of
descriptor 2. A container's standard error is a pipe from its monitor,
which has no path: the walk looked up `pipe:[n]` in the process's `fd`
folder and failed, and nginx stopped at once with "open()
/var/log/nginx/error.log failed (13: Permission denied)". On Linux the
last of these links is a magic link, which takes the walk to the
descriptor's file whatever it is.

## Decision

- **The chain of links.** When a call that follows a last link (`open`,
  `openat`, `stat` and its kin, `access`, `faccessat`, `execve`) walks a
  path that is none of the kernel's links, and the walk fails as it does
  through linuxd's link of a descriptor with no path, the Linux table
  reads the chain of last links of the path itself: each link where it
  is, a relative target from the link's directory, at most 40, as Linux
  allows. If one of them is to a path the kernel answers (ADR 0620), the
  call goes where that leads, to the descriptor for `/dev/stderr`. A
  chain that ends elsewhere leaves the walk's own failure.
- **The sign.** linuxd answers a lookup in a process's `fd` folder of a
  name that is the target of a descriptor link with no path (`pipe:[`,
  `socket:[`, `anon_inode:`) with ENXIO, as Linux's open of a socket's
  link fails, which the kernel's FUSE client makes `no_device`. Only that
  failure makes the table read the chain, so a walk that fails otherwise,
  a missing file most often, costs nothing more.
- **A descriptor with a path** is reached through linuxd's link by its
  path, as before: a log that is a link to a terminal opens the terminal
  again, and one to a file opens the file by the path it was opened by.

## Consequences

- nginx's and other images' logs that are links to `/dev/stdout` and
  `/dev/stderr` reach the container's log, and `stat` of such a link says
  what Linux says.
- A descriptor with a path is opened again by that path, which reaches
  another file if the first was renamed or removed since; Linux opens the
  same file. ADR 0620 has the same difference for `exe`.
- The `view` program of the linux-view boot case writes to a pipe through
  a chain of two links to `/dev/fd/<n>` and stats the pipe through them.
