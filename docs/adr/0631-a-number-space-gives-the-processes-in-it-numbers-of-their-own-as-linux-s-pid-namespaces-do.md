<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0631. A number space gives the processes in it numbers of their own, as Linux's PID namespaces do

- Status: Accepted
- Date: 2026-11-30

## Context

A process's number is its first thread's, and a thread's is the
scheduler's, unique since boot. The Linux table gave a Linux program
those numbers as they are: `getpid` was the process's number, `gettid`
the thread's, and `kill`, `wait4`, `getppid` and the other calls that
name a process passed the numbers to the native methods unchanged. The
process tree gave a process's orphans to the nearest subreaper, or to
none.

A container's program expects Linux's PID namespace (pid_namespaces(7)):
it is process 1, it sees only the processes of its container, by numbers
of the container's own, and when it ends, the container ends. An init
such as tini or a shell run as process 1 counts on adopting the
container's orphans and on being spared the signals it has no handler
for.

## Decision

- **A number space.** A new kernel object, `number_space` (interface
  0x0037, kind 28, radix-number-space(2)), holds the numbers of the
  processes and threads in it and in the spaces below it. The machine's
  space is level 0 and has no object: its numbers are the machine
  numbers. A space is at most LEVEL_MAX, 8, deep. Its numbers run from 1
  up, after the last given, and start again at 1 past 4,194,304, Linux's
  PID_MAX_LIMIT, skipping those in use.
- **Making one.** radix-process(2) version 15's `make_number_space`
  (method 76) makes a space below the caller's own, with every right;
  `info`, `local`, `machine` and `list` need the read right, and putting
  a process in it needs the write right. Startup slot 59, SLOT_NUMBERS,
  is where a program is given one.
- **Numbers at every level.** A process put in a space before it runs,
  and every process `fork` makes in it, is given a number there and in
  each space above it, up to the machine's; so is every thread it starts
  after its first. The room for them is set aside before any lock is
  taken, so a space's lock is never held across an allocation, and a
  process is given its numbers with its state locked, where it keeps the
  record of the spaces it is a member of beside its threads, so that it
  cannot start meanwhile. A process put in another space before it runs
  keeps its numbers in the spaces the two share. A thread lets its
  numbers go when it ends, and a process once nothing holds it, so a
  zombie keeps its numbers until it is waited for.
- **Process 1.** The first process put in a space is its process 1:
  - the orphans of the space go to it, past any subreaper outside the
    space; a subreaper inside the space and nearer still takes them first;
  - it is spared every signal it has no handler for, from inside the
    space or outside; SIGKILL and SIGSTOP from inside are dropped, and
    from outside reach it;
  - when it ends, every other process of the space and of the spaces
    below it is sent SIGKILL, once the process tree's lock is let go, and
    no process may join the space or be forked into it again (no_memory,
    which is Linux's ENOMEM).
- **Native numbers stay.** The native methods take and give machine
  numbers, inside a space or not, except that `kill` of -1 from inside a
  space reaches only the processes the space has numbers for, past its
  process 1. A signal's sender is given in the space of the process it is
  queued for when that process is in one.
- **The Linux table translates.** `getpid` and `gettid` give the
  caller's numbers in its own space; `getppid` gives 0 for a parent
  outside it; `kill`, `tgkill`, `tkill`, `rt_sigqueueinfo`, `wait4`,
  `waitid`, `getpgid`, `getsid`, `setpgid`, `prlimit64`, the `sched_`
  calls that name a thread, `getpriority`, `setpriority` and `pidfd_open`
  take the caller's numbers and give them back, and a number the caller's
  space has not given is ESRCH. A Linux program outside a space sees no
  change.
- **linuxd learns both.** linux_call version 2's `info` gives the
  caller's process and thread in the space of the linuxd that takes the
  call, and adds `machine_process` and `machine_thread`, after version
  1's fields, which keep their places.

## Consequences

- Hull (ADR 0635) puts a container's first process in a space of its own
  through radix-process(2)'s `join`, which makes it process 1 there; the
  space half of `join` is in place for it.
- The posix boot case runs `numbers`, which checks a new space through its
  capability; its checks of a process in a space run once `join` is in the
  interface. The Linux suite's `core` gains `numbers`, the same rules seen
  through the Linux table inside `hull run`.
- `/proc` in a container shows the numbers of the reader's space once
  linuxd translates them (section 6 of the plan), through the space in
  its SLOT_NUMBERS.
- Finding a number from a machine number walks the space's map, which is
  as long as the space has threads.
- The machine number of a thread made in a space is taken before the
  thread is, so that its numbers are in place before it can run.
- The process object is built on the stack (ADR 0058), where each field
  costs its size twice. A process's spaces are one record on the heap,
  as Linux's `nsproxy` holds a task's namespaces: `None` for a process in
  the machine's spaces of every kind, else an `Arc` in 16 bytes (its
  allocator a reference to a static heap) to a record that never changes
  once a process has it. A child `fork` makes and a process `create` makes
  for another share the record; a process put in another space before it
  runs gets a new one. The spaces still to come, such as a container's
  host name, join the record, not the object.
