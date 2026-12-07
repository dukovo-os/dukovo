<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0945. Hull gives a container's processes from the kernel's figures

- Status: Accepted
- Date: 2026-12-07

## Context

`hull ps` was refused, and `podman top` ran the image's own `ps` in the
container through `exec` (ADR 0641): an image with none, a distroless one,
had no `top`, and the columns were those the image's `ps` takes, so the
default left out `pcpu`, which BusyBox's `ps` refuses.

Linux's Podman reads the container's processes from the machine's
`/proc`, which Radix does not have. The kernel's own figures are there,
though: `/processes/N/status` has each process's parent, user, Linux users
and groups, capability sets, terminal, state, start time, CPU time,
nice level, and virtual and resident memory; `/processes/N/threads` has
each thread's seccomp mode; and `cmdline` has the arguments. The
container's keeper holds its resource domain, which gives a `/processes`
of the container's processes alone (`resource_domain.processes`), and its
number space.

## Decision

- **The keeper answers a `top` request** with a record for each process
  of its domain, read from the domain's `/processes` files
  (`hull/top.rs`). Process numbers are mapped into the container's number
  space and users and groups through the container's user map, which the
  kernel already gives in `status`'s `linux_users` and `linux_groups`; a
  process in no map shows its machine numbers. A record keeps at most 4,096
  characters of a process's arguments, so that the keeper's answer, whose
  records are 64 KiB at most, holds it. linuxd, which runs in the
  container's domain, is not listed.
- **`hull ps ID` prints them** in the three ways runc's `ps` does, or as
  Podman needs:
  - `--format table`, the default: runc's `ps -ef` lines, `UID PID PPID C
    STIME TTY TIME CMD`, with the machine's numbers and users;
  - `--format json`: the machine's process numbers, as runc's list;
  - `--format figures`: a line for each process, 25 fields separated by
    tabs, in the order hull(1) gives: the number and the parent's in the
    container, the machine's number, the user and group inside and on the
    machine, the real user and group inside, nice, the state letter, when
    it started and the CPU time in nanoseconds, resident and virtual KiB,
    the terminal (`pts/N` or `?`), the process group, the five capability
    sets in 16 hexadecimal digits each, the seccomp mode (0 off, 1 strict,
    2 filter), the program's name, and last the arguments, with a
    backslash and a newline written `\134` and `\012`, so that a tab
    inside them needs no rule.
  `ps` works on a created or running container.
- **`podman top` reads the figures.** The Podman port's
  `container_top_radix.go`, when every descriptor is one of psgo's (`args`,
  `capamb`, `capbnd`, `capeff`, `capinh`, `capprm`, `comm`, `etime`,
  `group`, `hgroup`, `hpid`, `huid`, `huser`, `label`, `nice`, `pcpu`,
  `pgid`, `pid`, `ppid`, `rgroup`, `ruser`, `rss`, `seccomp`, `state`,
  `stime`, `time`, `tty`, `uid`, `user`, `vsz`), runs `hull ps --format
  figures`, and `libpod/runtimetop` formats each descriptor from the
  fields as psgo does: user and group names come from the container's `/etc/passwd` and
  `/etc/group`, read through its root as psgo reads them; a capability set
  is its names, sorted and joined by commas, or `full` or `none`; and the
  default descriptors are Podman's own, with `pcpu` back (`user pid ppid
  pcpu etime tty time args`). `pcpu` is CPU time over elapsed time, in
  percent, with three decimals; `label` is `?`, as psgo prints it where
  there are no security labels. psgo's `groups` and `hgroups`, which need
  the supplementary groups the figures do not hold, and anything that is
  not a descriptor are passed to the image's own `ps`, as Podman does on
  Linux with what is not psgo's.
- No kernel change.

## Linux, and where Dukovo differs

Dukovo matches `runc ps`: the table is `ps -ef`'s columns with the
machine's numbers, and the JSON is the machine's process numbers. It
matches `podman top`'s descriptors, its default columns, and the rule that
what is not a descriptor goes to the image's `ps`. It differs in these
ways:

- **The figures come from the kernel's own files, not the machine's
  `/proc`**, so `top` works for an image with no `ps`, a distroless one.
- **`hpid`, `huser` and `hgroup` are the machine's numbers** from the
  record's machine fields, and `pid`, `ppid`, `user` and `group` are the
  container's, as on Linux.
- **A container's CPU time includes linuxd's threads**, since linuxd
  runs in the container's domain (ADR 0940); `ps` and `top` list the
  container's programs only, so their `time` columns do not add up to
  the total `hull events --stats` gives.
- **`label` is always `?`**, and **`groups` and `hgroups` run the
  image's `ps`.**
- **`--format figures` is Dukovo's**, not runc's: a format for the Podman
  port, in a fixed order.

## Consequences

- `podman top` works on any image and shows `%CPU`; `podman top ID pid
  ppid capeff seccomp` prints the container's numbers, the effective set
  by name (`EFFECTIVE CAPS`, or `full` and `none`, as psgo prints it) and
  `filter`; `podman top ID -ef` runs the image's `ps` still.
- The boot case `containers-podman` runs `podman top` on Debian's base
  image, which has no `ps`, and `podman top -ef` on alpine's. Host tests
  cover `hull ps`'s formats from a figures fixture, and the Go tests of
  `libpod/runtimetop` cover its parsing and formatting.
- The row for `podman top` that needs the image's `ps` is closed.
