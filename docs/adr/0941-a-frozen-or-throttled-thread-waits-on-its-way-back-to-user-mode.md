<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0941. A frozen or throttled thread waits on its way back to user mode

- Status: Accepted
- Date: 2026-12-07

## Context

Two things have to keep a domain's threads from running user code
without ending them: a freeze (`hull pause`, Linux's `cgroup.freeze`,
which Docker and Podman use for `pause`) and a CPU quota that is spent
(ADR 0940). Hull refused `pause` and `resume` (ADR 0635) because nothing
in the kernel could stop a domain's threads and start them again.

A thread that is stopped where it happens to be can hold a kernel lock or
a resource another domain needs, and a quota that dequeues a whole domain
on every CPU adds group entities to the run queues. Linux 6.18 moved its
CPU bandwidth throttling to the way back to user mode ("sched/fair:
Switch to task based throttle model") for the first reason, and its
cgroup v2 freezer traps tasks on their way to user mode.

## Decision

- **One hold, at the way back to user mode, for both.** A thread of a
  frozen or throttled domain runs on until it is about to return to user
  mode and waits there, holding no kernel lock. `Thread` has one flags
  byte (`STOP`, `SIGNALLED`, `HELD`) where it had two booleans, so
  `on_return` is one load and one compare for every return when no flag
  is set. `returning_interrupted` checks a stop first, then the hold
  (`user::hold::park`), then signals; `deliver` checks the hold at the
  top of each pass, so a thread continued from a job-control stop while
  its domain is frozen waits before it runs a handler. Its last look,
  with interrupts masked, is that all three bits are clear.
- **A domain has a hold byte** with `FROZEN` (its own setting) and
  `THROTTLED` (ADR 0940). A thread is held back while any domain of its
  chain has either bit (`Domain::holds_thread`, at most five loads, and a
  lazy refill for a throttled domain whose period has ended).
- **A parked thread waits on its domain's `hold_key`** while a domain at
  or above its own holds it, until it is asked to stop. While a freeze
  holds it, the wait has no deadline and ends once no domain of its chain
  is frozen. While only a throttle holds it, the wait ends once no domain
  of its chain is marked (`Domain::marks_hold`) or at the period's end
  (`Domain::hold_deadline`), when the thread refills the quota and looks
  again. A wait's condition only reads, as `sched::wait::wait_until`
  requires; the refill is in the loop around the wait. On leaving the
  park the thread clears HELD, issues a full barrier, and looks at its
  domains again; if one holds it now, it sets HELD and waits once more.
- **A freeze** (`set_frozen(true, wait_ns)`, `user::hold::freeze`) sets
  `FROZEN` on the domain, walks the registry and sets HELD on each thread
  within the domain, interrupting the ones that run on other CPUs
  (`sched::interrupt_running`: the interrupt of `sched::interrupt` without
  the wake, so a blocked thread stays blocked), then polls every 1 ms
  until every thread is frozen or `wait_ns` passes. It returns whether
  all are. The domain stays frozen either way, and also when the caller is
  interrupted by a signal meanwhile. `sched::make_thread` looks at the
  domain once the new thread is in the registry the freeze walks, so a
  thread made during a freeze is held before its first instruction.
- **A thread counts as frozen** when it is parked, blocked in a wait,
  not yet started or exited (`user::hold::all_frozen`); the caller counts
  as frozen if it is within the domain. `freezing` returns whether the
  domain is frozen by its own setting, by its own or one above it, and
  whether every thread waits, as `cgroup.events` shows.
- **A wait is never ended by a hold.** A thread blocked in a call when
  its domain freezes stays blocked: the call is not ended with EINTR and
  not restarted. If the call ends while frozen, the thread finishes it in
  the kernel and parks on its way out.
- **A thaw wakes the threads no other freeze holds.** `user::hold::thaw`
  clears `FROZEN`, then `user::hold::release` walks the threads within the
  domain and wakes each parked thread that no frozen domain holds now. A
  thread held by a frozen domain above stays asleep: waking it would let a
  child's freeze and thaw, repeated, keep the parent's freeze from ever
  being reported. A thread a throttle still holds is woken all the same:
  it parked while frozen, with no deadline, and waits on with its
  period's end as one. A `set_cpu` that gives a throttled domain time
  again wakes the same threads.
- **A stop wins.** A thread asked to stop (SIGKILL, `hull kill`, a
  domain's `stop`, the out-of-memory policy) leaves the park at once, as
  `request_stop` wakes it. Other signals stay pending until the thaw, and
  a freeze is not a stop: the parent gets no SIGCHLD and `waitpid` with
  `WUNTRACED` reports nothing.
- **A parked thread is sleeping.** `/processes/PID/threads` shows
  `run=sleeping` and `waits=held`, so `/proc/PID/stat` through linuxd
  shows `S`. linuxd serves `cgroup.freeze` (the domain's own setting,
  read-only from inside) and `cgroup.events`' `frozen`.
- **Hull**: `hull pause` calls `set_frozen(true)` with 10 s and, if the
  threads do not all wait, calls `set_frozen(false)` and fails with
  "could not freeze the container's processes within 10 s", as runc does;
  `hull resume` thaws; `hull state` and `list` show `paused`; `kill` and
  `delete --force` work on a paused container; `exec` fails with "the
  container is paused". Podman's `pause` and `unpause` reach the runtime
  through them.
- **Kernel threads are never held**, as none returns to user mode; none
  runs in a container's domain.

## Verification

`kernel/radix/tla/Hold.tla` models threads in a child and a parent
domain, one more thread the child may make, a freezer for each domain and,
with `Throttles`, quota exhaustion, the period's end, and `set_cpu`
giving a throttled domain time again. A thread is unborn, registered, in
user mode, in the kernel, at the boundary, waiting, woken (at the park's
look), parking (at its wait's condition), parked, rechecking or dead; a
parked thread waits with a deadline or with none. The model checks
`FrozenStill` (a freeze reported done means no thread under it is in user
mode) and `ParkedIsHeld` as invariants, and `FreezeEnds`,
`NoneLeftParked` and `StopEnds` as properties. `Hold.cfg` and
`HoldThrottle.cfg` check all of them in CI. `HoldDeep.cfg`'s invariants
hold in all of its 48,046,796 states; the check of its properties over
them takes more memory and hours than a run by hand has had, and has not
been run to its end. Fairness is weak on every thread step, interrupt
delivery and the period's end, and strong on `Report`, which the 1 ms
poll gives.

| Configuration | Threads | Throttles | Distinct states |
| --- | --- | --- | --- |
| `Hold.cfg` (CI) | `a` in the child, `c` unborn | no | 34,728 |
| `HoldThrottle.cfg` (CI) | `a` in the child, `b` in the parent | yes | 334,716 |
| `HoldDeep.cfg` (by hand, when the model changes) | `a` in the child, `b` in the parent, `c` unborn | yes | 48,046,796 |

Each rule is needed. With the look at the domains after clearing HELD
taken out, TLC breaks `FrozenStill` in 19 states (a freeze marks between
the check and the clear); with the check of a new thread once it is in
the registry taken out, `FrozenStill` breaks in 12 (the walk misses a
thread being made); with the interrupt of a running thread taken out,
`FreezeEnds` breaks in 5 (a thread spinning in user mode is never
stopped); with a thaw that wakes every parked thread, `FreezeEnds` breaks
in 24 (a child frozen and thawed in a loop starves the parent's report);
and with a thaw that wakes only the threads nothing holds,
`HoldThrottle.cfg` breaks `ParkedIsHeld` in 12 (a thread parks while its
domain is frozen and its parent throttled; the thaw leaves it asleep, and
the parent's next period does not end a wait that has no deadline).

## Linux, and where Dukovo differs

Dukovo matches Linux's freezer in what a program sees: a frozen group
runs no user code, SIGKILL ends it, other signals wait, the parent sees
no stop, a process forked into it is frozen, a group below a frozen one
stays frozen while any group above is, and a runtime polls for the
frozen state (`cgroup.events`) and thaws back on failure. It differs in
these ways:

- **No EINTR, no restart.** Linux's freezer wakes a task blocked in a call
  and restarts the call. On Dukovo a blocked call stays blocked, so a
  program cannot tell, except that a `read` that gets its data while
  frozen keeps it and returns after the thaw.
- **The freeze is a call that waits.** `set_frozen` waits up to the
  caller's limit for every thread to wait, where Linux's write to
  `cgroup.freeze` returns first and the runtime polls. `freezing` gives
  the poll's answer.
- **A task blocked in the kernel counts as frozen** at once, where Linux
  counts it frozen once it has been woken and trapped.
- **Throttled threads are woken by the period's end, not by given-back
  time** (ADR 0940).

## Consequences

- `hull pause` and `hull resume` work, and so do `podman pause` and
  `unpause`; a throttled container waits without a lock held in the
  kernel.
- A thread that is held while it is still in the kernel finishes what it is
  doing there first; under a quota that time is charged to the pool.
- The bench row `ct_freeze` times `hull pause` of a container of 64 busy
  processes and `hull resume`; `sched_switch_limited` times the switch path
  in a capped domain. Both are `Gate::Yet`.
- The boot case `containers-pause` covers freezing, no EINTR, a read that
  gets its data while frozen, SIGKILL, signals that wait, a fork storm, 64
  busy threads, a throttle and a freeze together, job control, the
  parent's `waitpid`, and Podman.
- **Not yet:** checkpoint and restore, which Hull still refuses.
