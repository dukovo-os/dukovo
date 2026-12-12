<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0956. A number space can move its container's monotonic and boottime clocks

- Status: Accepted
- Date: 2026-12-12

## Context

`CLOCK_MONOTONIC` and `CLOCK_BOOTTIME` count from this boot of the machine,
for every process. A container restored after a reboot, or on another
machine, would see its clocks jump: a timer due in 5 s would be due long
before or after, and uptime would be the new machine's. Linux's time
namespaces (time_namespaces(7)) give a namespace offsets for these two
clocks, set before the first process enters, and applied to every reading
and absolute deadline; `CLOCK_REALTIME` has none.

## Decision

- **A number space has offsets.** `set_clock_offsets` (radix-number-space(2)
  version 2, method 5) sets how far the space's monotonic and boottime
  clocks are from the machine's, in nanoseconds, either way, and
  `clock_offsets` (6) reads them, or 0 and 0. They can be set only before
  the first process joins the space (`busy` after) and need the write
  right. A space made below this one starts with its offsets. Each reading
  of those clocks by a process of the space, by a call or the vDSO, and each
  deadline it gives on them, is moved by them. `CLOCK_REALTIME` is the
  machine's.
- **Two helpers, `to_process` and `from_process`,** carry every clock read
  and absolute deadline of the Linux table: `clock_gettime` and
  `clock_getres`, `clock_nanosleep` with `TIMER_ABSTIME`, `futex` with an
  absolute `FUTEX_WAIT_BITSET` deadline, `timerfd_settime` and
  `timer_settime` with `TIMER_ABSTIME`, `sysinfo`'s uptime, and in linuxd
  `/proc/uptime` and the start time in `/proc/PID/stat`. Relative waits
  (`ppoll`, `epoll_pwait2`, `nanosleep`) need nothing, and a saved timer
  keeps its time left (ADR 0954). The native `process.clock` and timer
  calls apply the offsets for processes of such a space.
- **The offsets page.** A read-only page below the clock page, at the
  image's address minus 8192 where the clock page is at minus 4096, holds
  `{ version, monotonic_ns, boottime_ns }`. A space of a number space with
  offsets maps its own page, one frame for each number space, written once
  before the first process joins; the others map a shared page of zeros.
  The vDSO adds the offsets, and its version is DUKOVO_2 (ADR 0955).
  `ClockPage.tla` is unchanged: the offsets page is written before any
  reader exists.
- **Hull's use.** At checkpoint Hull writes the container's monotonic and
  boottime readings (the machine's plus the space's offsets) and the
  realtime reading. At restore it sets offsets so that the container's
  clocks read what they read at the checkpoint, `offset = saved - now`,
  which may be negative. A timer due in 5 s is due 5 s after the restore.

## Linux, and where Dukovo differs

Dukovo matches Linux's time namespaces: offsets for the two clocks and
their coarse and raw forms, set before the first process, applied to
readings, absolute deadlines and uptime, and none for `CLOCK_REALTIME`. It
differs in these ways:

- **There is no namespace to enter.** The offsets belong to the number
  space that Hull makes for a container (ADR 0631).
- **A `time` namespace in an OCI spec stays refused** (ADR 0635); only
  Hull's restore sets offsets.

## Consequences

- A restored container's monotonic and boottime clocks carry on from the
  checkpoint's, and its `/proc/uptime` and process start times agree.
- A native program outside a container sees offsets of 0.
- Realtime time is the machine's after a restore, as with CRIU.
