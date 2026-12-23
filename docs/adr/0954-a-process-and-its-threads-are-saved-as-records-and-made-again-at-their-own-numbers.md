<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0954. A process and its threads are saved as records and made again at their own numbers

- Status: Accepted
- Date: 2026-12-12

## Context

A checkpoint must write each process and thread of a container, and a
restore must make them again with the numbers, tree, groups, sessions,
credentials and signal state they had, without a copy of another process
and without letting an image give a process more than a `create` could.
CRIU does so on Linux by forking in tree order and then setting state
through the process's own system calls.

## Decision

- **Reading.** `process.save` (radix-process(2) version 19, method 82)
  writes a process record, and `save_thread` (83) the record of thread
  `index`, counted from 0 in the order the threads were made, on a
  process of a frozen, settled domain (`invalid_argument` otherwise). A
  record that cannot be written answers a `CheckpointRefusal` in
  `refused` and writes nothing: a traced process, one waiting for a
  `vfork` child, one in a number space made inside the container, a
  native capability, a mapping of frames, a ring or a device, a kind of
  file no record carries, and credentials of a process outside the domain.
  A process of the domain is reached through `resource_domain.process_of`
  (ADR 0953). It looks the process up by its machine number from its own
  process capability, so a process made by `create_process` that holds
  read and control only is `no_such_process`: Hull already holds that
  process's capability. A zombie's own capability went with its end, so
  the call makes it one with read and control, whose release ends nothing.
  The descriptors such a process holds are the slots `slots_used` (24)
  finds used from `SLOT_FD_BASE` on. The methods from `fork` (11) on act
  on the caller's own process alone, `exec` and `start_limit` aside, which
  start a process the caller made; `slots_used` also answers on a process
  held with read and control whose domain is frozen and settled, as
  `save` reads one.
- **A process record** has its numbers and its parent's, group's and
  session's in the container's number space, 0 for one outside it (a
  container's process 1 stays in its keeper's group and session, which
  `getpgrp` and `getsid` in the container read as 0, as in a Linux PID
  namespace); name; program and image;
  credentials; file mode mask; working folder and root as paths in the
  view; limits and the limits it started with; its 64 signal actions and
  pending signals; job-control stop; the ended state of a zombie; interval
  and POSIX timers, with the time left; controlling terminal and
  foreground group; subreaper, parent-death signal, exit signal,
  personality, scheduling, IO priority, affinity, `memory.jit` and oom
  score adjustment; close-on-exec bits; the seccomp filters its threads
  use, each once; and SysV semaphore undo entries. A **thread record** has
  its number and name, the CPUs it asked for (on a machine that has none of
  them it runs on any its domain has), registers, extended state in XSAVE's
  standard form with its component mask, which kind of frame it parked with,
  the call it runs again and the end that call keeps, signal mask and
  pending signals, alternate stack, robust list, child-thread addresses and
  its seccomp chain by index.
- **Every state type is saved by destructuring all of its fields**, so a
  field added later breaks the build until it is saved or named as left
  out. Left out, with the reason: `LinuxProcess::installing`, a lock and not
  state; CPU times,
  which start again from zero (CRIU's do too).
- **Making them again.** On a process that `create_process` made in a
  frozen domain, with no thread yet, `restore` (86) joins the number space
  in slot `numbers` at the record's number (`occupied` if taken), takes the
  process in slot `parent` as parent (one of the domain, or the caller's
  own), and applies the record, each part checked as the call that sets it
  on a running process checks it:
  - credentials go through the number space's user map (ADR 0632), and no
    capability may be outside the bounding set the process has
    (`not_permitted`);
  - limits are no higher than those the process was started with;
  - `memory.jit` is kept only if the process has it already: restore never
    grants it, so a keeper that did not allow it leaves it off;
  - the process group and session are ones `setpgid` and `setsid` could
    have made beside the processes restored before it, and a group or
    session outside the space is the caller's own, which a process fork
    leaves in, so that it reads as 0 again;
  - each seccomp filter passes the filter checker, and `base_filter`, the
    container's own, is the first filter of every chain
    (`invalid_argument` otherwise).
  A record of an ended process makes it ended, with its code, for its
  parent to wait for.
- **Threads.** `restore_thread` (87) makes a thread at the record's
  number, held as the domain is frozen, and answers the number. The thread
  numbered as its process is made first. Every restored thread is in
  filter mode under the base filter: a record that gives a thread no
  filter chain is `invalid_argument`, and a record may give it
  `no_new_privs` but never take it away. When it runs, it takes its pending
  signals, runs again the call a settle ended, if any, then goes on at the
  record's registers, which are checked as a return from a signal handler
  checks them (addresses below `USER_TOP`, flags through `user_flags`).
  Extended state goes through `fpu::sanitize`, and a component this
  processor lacks is `not_supported`.
- **A relative wait keeps its end.** A wait for a time from now that a
  signal or a settle cuts short, and that runs again only if no handler
  runs (Linux's ERESTART_RESTARTBLOCK: `nanosleep`, a relative
  `clock_nanosleep`, `poll`, a `futex` wait with a timeout, and the native
  `poll`, `signal_wait` and futex waits), keeps its end in the thread's
  signal state with the time it asked; the call that runs again and asks
  the same time waits until that end, never later than its time from now,
  as Linux's `restart_syscall` does. A handler, `signal_return` and a new
  thread drop it. The thread record carries it as `restart_deadline`, on
  the container's CLOCK_MONOTONIC, so a thread checkpointed mid-sleep
  sleeps to the same end on the restored clock (ADR 0956); the record is
  `invalid_argument` for an end without a call that runs again with no
  handler. The calls Linux never runs again keep none: `select`,
  `pselect6` and `ppoll` write the time left for the call that runs
  again, `epoll_wait`, `rt_sigtimedwait` and `semtimedop` fail with EINTR.
- **Group and session numbers outlive their leader.** The process tree
  keeps groups and sessions by machine number, which is never reused, but
  a number space let a leader's own number go when it was reaped, so
  `getpgid` of a member of a group whose leader had ended read 0 and
  `kill(-pgid)` failed. The number space now holds such a number until
  the group and session are empty, and `claim` takes a held number at
  restore the same way. This corrects containers that run today.

## Linux, and where Dukovo differs

Dukovo matches what `/proc/PID/status`, `stat`, `limits`, `cmdline`,
`environ`, `auxv`, `maps` and `fd` and the calls that read this state show
before a checkpoint and after a restore, as CRIU's `zdtm` tests check on
Linux. It differs in these ways:

- **CPU times start from zero**, as CRIU's do, and the start time in
  `/proc/PID/stat` keeps its place on the container's boottime clock (ADR
  0956).
- **Processes are made at their numbers**, parents first, with no
  helper processes for groups and sessions whose leaders have gone.
- **A thread whose registers are in the vDSO** restores to another build
  only at an entry of its table (ADR 0955).

## Consequences

- A restored process cannot hold a capability, a limit, `memory.jit` or a
  filter that a `create` from the same bundle could not give it.
- The record checks are pure functions with unit tests, and the checks
  that bound an address have Kani proofs.
- `getpgid` and `kill(-pgid)` work in a container after a group's leader
  is reaped.
