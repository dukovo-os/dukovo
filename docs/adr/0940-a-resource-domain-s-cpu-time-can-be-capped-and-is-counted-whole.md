<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0940. A resource domain's CPU time can be capped, and is counted whole

- Status: Accepted
- Date: 2026-12-07

## Context

A resource domain (ADR 0029) had a CPU weight, which only shares the CPUs
while they are busy, and no cap: a container could not be held to half a
CPU, and Hull (ADR 0635) refused `linux.resources.cpu`'s `quota`,
`period`, `burst` and `idle` by name. A domain also had no counter of its
own for CPU time. Hull's `events --stats` and linuxd's `cpu.stat` summed
the `user_ns` and `system_ns` of the processes alive, so a container's
total fell whenever one of its processes ended, and Podman read the fall
as a restart (ADR 0642).

Linux's cgroup v2 `cpu` controller has the behavior programs and runtimes
rely on: `cpu.max` and `cpu.max.burst`, `cpu.idle`, and the counters of
`cpu.stat`. Go 1.25 sets `GOMAXPROCS` from `cpu.max`, and Java and .NET
size their thread pools from it. Docker's `--cpus=N` is a quota of N times
100,000 microseconds over a period of 100,000.

## Decision

- **A domain has a quota** (`set_cpu` of radix-resource-domain(2), version
  6): nanoseconds of CPU time in each period, and up to a burst of unused
  quota that carries over. The cap covers the domain and the domains below
  it together, on every CPU. A cap below one above it changes nothing
  there: each applies, so the smaller wins. The limits are Linux's
  `tg_set_cfs_bandwidth`: a period of 1 ms to 1 s (100 ms until set), a
  quota of at least 1 ms or `NO_QUOTA`, a burst no larger than the quota,
  and quota plus burst within 2^44 microseconds; anything else is
  invalid_argument.
- **The pool is refilled lazily.** `kernel/sched/src/bandwidth.rs` keeps
  the time left in the period (the pool), and whoever takes a grant or
  looks at a throttled domain first after a period has ended refills it
  for every period that has passed at once:
  `pool = min(pool + periods x quota, quota + burst)`, which is what a
  refill each period gives. No domain has a timer. A pool can go below zero
  by what a CPU ran past its grant, and the next period repays it.
- **Each CPU takes grants.** A CPU running a fair thread of a capped
  domain, or of one below it, takes up to 5 ms (`GRANT_NS`, Linux's
  `sched_cfs_bandwidth_slice_us`) from the pool of each capped domain of
  the thread's chain (at most four, `DEPTH_MAX`) when it switches to the
  thread (`Rq::switch_grant`). `Rq::charge` takes the time the thread
  runs from each grant and takes another when one runs out; `Rq::slice_end`
  ends the slice at the end of the smallest grant, so that the CPU's own
  deadline timer fires then, even for a thread alone on its CPU. No shared
  counter is touched on a tick. A switch to a thread of the same domain
  keeps the grants (one pointer compare), a switch to another domain gives
  back what is left, and a switch between threads of unlimited domains
  does one more load and a branch.
- **A spent pool throttles the domain.** The domain's `THROTTLED` hold bit
  is set and the running thread is marked held; the thread waits on its
  way back to user mode (ADR 0941) with the period's end as its deadline.
  Other CPUs find the pool empty when their grants run out and do the
  same. A thread of a throttled domain that a CPU switches to is marked
  held at once.
- **Only fair threads are capped**, as Linux's `cpu.max` caps only
  SCHED_NORMAL, SCHED_BATCH and SCHED_IDLE tasks: a real-time thread in a
  capped domain is not held, and its time still counts.
- **Idle** (`set_cpu`'s `idle`) gives the domain a share of 3 against a
  default domain's 1024 in the run queues' weights
  (`Domain::share_weight`), as Linux's `cpu.idle` weighs a cgroup like a
  SCHED_IDLE task.
- **The domain counts its CPU time whole.** `cpu_usage` returns the user
  and system time of the domain and the domains below it, with that of
  the threads that have ended and of domains that are gone: a thread that
  exits adds its time to its domain and every domain above it
  (`Domain::add_ended`), under the registry lock that marks it gone, so
  each thread is counted once. The total never falls. With a quota set,
  `cpu_usage` also returns the periods the domain ran in, those it was
  throttled in and for how long, and the periods it used more than its
  quota in and by how much: Linux's `nr_periods`, `nr_throttled`,
  `throttled_usec`, `nr_bursts` and `burst_usec`.
- **Hull and linuxd use them.** Hull's `check_cpu` takes `quota`,
  `period`, `burst` and `idle`; the keeper calls `set_cpu` after
  `create` and on `update`; `hull update` takes `--cpu-quota`,
  `--cpu-period`, `--cpu-burst` and `--cpu-idle`; `hull events --stats`
  reads `cpu_usage`. linuxd serves `cpu.max`, `cpu.max.burst`,
  `cpu.idle` and `cpu.stat` with the five bandwidth lines when a quota is
  set, as Linux shows them. `realtimeRuntime` and `realtimePeriod` stay
  refused: cgroup v2 has no real-time group budget, and runc on cgroup v2
  refuses them too.

## Linux, and where Dukovo differs

Dukovo matches Linux's limits, its refill rule, its 5 ms grant, its
counters, the smaller-wins rule for nested caps, and `cpu.idle`'s weight
of 3. It differs in these ways:

- **Throttling is at the way back to user mode, with the grant's own
  deadline.** Linux 6.18 throttles a task there too (task-based throttle
  model). A Dukovo CPU stops a thread when its grant ends, by its own
  timer, not at the next tick.
- **Given-back time does not wake throttled threads.** Linux's slack timer
  hands unused time to throttled CPUs after 5 ms. Here given-back time
  serves the domain's threads that still run, and parked threads wake at
  the period's end; the difference is at most one grant for each CPU in
  each period.
- **The weight is kept while idle.** Linux refuses a `cpu.weight` write
  while a cgroup is idle and puts back the default weight when idle is
  cleared. Dukovo keeps the weight set while idle and applies it when
  idle is cleared, so a runtime that sets both, in either order, gets what
  it asked for.
- **A container's CPU time includes its linuxd threads.** linuxd runs in
  the container's domain, so what Hull's stats and `cpu.stat` report is
  the container's programs' time and linuxd's.
- **No per-group scheduling entities.** The run queues stay flat EEVDF
  queues of threads (ADR 0027); a domain's weight becomes its threads'
  weights on each CPU, and a cap adds nothing to the queues.

## Consequences

- `podman run --cpus=1.5`, Compose's `deploy.resources.limits.cpus`, and
  `hull update --cpu-quota` work, a container's CPU total never falls,
  and `podman stats` shows its CPU use from it.
- A capped thread that is in the kernel when its pool empties finishes
  what it is doing there before it waits, and the time is charged to the
  pool, which is repaid in the next period.
- A domain's `bandwidth` lock is a leaf, taken inside the run queue's lock:
  it holds arithmetic only and never allocates, wakes or takes another
  lock. A throttle found in `charge` or `switch_grant` only
  sets bits; nothing is woken under the run queue's lock.
- The boot case `containers-cpu` checks the quota, threads, burst, limits,
  idle and CPU time after exit; host tests of `Bandwidth` check refills
  over 0, 1 and 1,000 periods, burst carry-over, debt, the counters and the
  limits. Caps on nested domains have no boot check yet, as Hull makes no
  domain below a container's: `docs/deferred.md` has the row.
- The row for a CPU quota of a resource domain, and the row for a domain
  that keeps the CPU time of its ended processes, are closed.
- **Not yet:** real-time group budgets (`realtimeRuntime`,
  `realtimePeriod`), and caps for real-time threads. Their rows are in
  `docs/deferred.md`.
