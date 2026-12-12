<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI spike: the pools on Radix's scheduler

The pools spike of DukUI's design (section 45.1, row S; sections 38.2 and
38.3; facts 8 and 23 of section 49) built a prototype of the CPU pool,
with a queue for each priority, a frame's pieces behind one shared
counter, and a pool that follows the CPUs the app may use, and measured
it on Radix. Its choices are ADR 1028. The spike's code was thrown away
after it ran; its sources and raw output are kept with the design's
working files (`plan/dukui/spikes/pools/`).

## How it was measured

On the office desktop of section 44.1, OptiPlex 2 in the lab (a Core
i5-6500, four cores without SMT), Dukovo at main 708ba238 with the spike
added, the `benchmark` tuning profile, lab run 20261212-050720-db3a, run
once as root and once as the lab's ordinary account; on Lenovo 1, a
Ryzen 5 PRO 5650GE with six cores and SMT (twelve CPUs), lab run
20261212-054226-e5b0, the same two ways; and on a Linux host for
comparison. The pool mapped the priorities to the scheduler as
section 38.3 proposed, a worker changing its thread's class when its next
job's priority differed: `Interactive` to the nearest the system allows
of a raised class, `UserInitiated` to nice 0, `Utility` to nice 5 and
`Background` to `SCHED_IDLE`. A frame was 64 pieces of about 60 µs.

## Results on Radix

**A thread can lower its class and never raise it again, root included.**

| Change of the calling thread | There | Back |
| --- | --- | --- |
| nice 0 to 5, to 19 | 2.6 µs | Refused (EACCES) |
| nice 0 to -10 | Refused (EACCES) | |
| other to idle | 1.3 µs | Refused (EPERM) |
| other to batch | 2.6 µs | 2.6 µs |

That is ADR 0074's rule: asking for more of the CPU needs `RLIMIT_NICE`
or `RLIMIT_RTPRIO`, both 0, and Radix has no capability that lifts them.
So a worker that dropped to `SCHED_IDLE` for a `Background` job ran every
later job, a frame's pieces included, in the idle class.

**Frames** (64 pieces, median / 99th percentile; results identical in
every case):

| Case | Root | Ordinary account |
| --- | --- | --- |
| The frame's thread alone | 3.84 / 3.88 ms | 3.84 / 3.86 ms |
| The idle pool, two threads (the design's width: four cores less two, the frame's thread counted) | 1.96 / 2.00 ms | 1.96 / 1.97 ms |
| The idle pool, every core | 1.03 / 1.37 ms | 1.21 / 1.37 ms |
| Every worker busy with 100 ms `Background` jobs, which run in `SCHED_IDLE` | 3.85 / 3.86 ms | 3.85 / 3.86 ms |
| The same, with every job at nice 0 | 5.16 / 9.05 ms | 3.85 / 6.85 ms |
| Busy, with a reserve for urgent work (below) | 1.93 / 3.55 ms | 1.93 / 3.55 ms |
| The CPU set narrowed from four CPUs to two while frames run, read again every 20 ms | Resized after 9 ms, never more than two jobs after | The same, 8 ms |

**Queue order.** A `UserInitiated` job queued while every worker ran a
20 ms `Utility` or `Background` job waited 9.8 ms at the median and
19.8 ms at the 99th percentile: the end of a job it never preempts. With
a reserve, where urgent jobs and lesser ones each have a cap of the
app's CPUs and an urgent job starts at once on a thread of its own class,
it waited 3.5 µs at the median and 9 µs to 1.3 ms at the 99th percentile.
A worker waiting at the end of its own loop ran nothing else meanwhile.

**Waking.** A thread that sleeps to a deadline every 4 ms woke 260 µs
late at the median on an idle machine, and 3 µs late while every CPU
computed, whatever the computing threads' class; one woken through a pipe,
25 to 52 µs idle and 2 µs busy. The idle case is the processor's sleep
state and clock: the `benchmark` profile holds the clock, not the sleep.

**A lock held by a lesser thread.** A thread at nice 0 waiting for a
`std::sync::Mutex` held by a thread that sleeps 1 ms and then computes
2 ms, while threads at nice 0 keep every CPU busy, waited 3.0 to 3.5 ms
at the median and 4.0 to 5.2 ms at the 99th percentile, whether the
holder ran at nice 0, nice 19 or `SCHED_IDLE`: Radix's fair class bounds
the wait at about a slice, though nothing lends the holder priority.

**The CPUs the app may use.** `sched_getaffinity` gives the thread's CPU
mask, narrowed by its domain's CPU set, in 2.1 µs.
`std::thread::available_parallelism` takes 4.5 µs and does not follow the
CPU set: Radix's standard library counts the CPUs online. The domain's
quota needs a capability to the domain, which an app does not hold, and
nothing tells a program that its CPU set or quota changed.

## On a second desktop

Lenovo 1 gave the same answers, at twelve CPUs (microseconds unless
stated, median / 99th percentile, as root and as the ordinary account):

| Row | Lenovo 1 |
| --- | --- |
| A change of class | 0.5 to 1.1 µs, and every raise refused, root's too |
| A frame alone, on its own thread | 3.84 ms |
| The same while every worker computes, with classes | 4.15 ms, at most 4.16 |
| The same, no classes | 4.15 ms / 7.16 ms |
| The same, with classes and the urgent reserve | 0.53 to 0.59 ms / 1.2 to 1.6 ms |
| A `UserInitiated` job behind busy lesser jobs | 6.9 to 9.0 ms / 16.7 to 19.4 ms; with the reserve 3.1 µs / 4.7 to 5.7 ms |
| A lock held 3 ms, holder at nice 0 / nice 19 or idle, every CPU busy | 3.2 to 4.2 ms / 5.2 ms at the median |
| A deadline sleep on an idle machine, how late | 16 to 228 µs / 318 to 509 µs |
| The CPU set narrowed to two CPUs, re-read every 20 ms | Resized after 17 to 18 ms |
| `sched_getaffinity` / `available_parallelism` | 1.1 µs / 2.5 to 2.7 µs, which does not follow the CPU set |

Two things differ from the office desktop. The frame drawn while every
worker computed in the idle class took 8 percent longer than alone (4.15
against 3.84 ms): the spike's pool ran ten workers on six cores, so idle
work shared the frame thread's core through SMT, which the design's
width of cores less two, and placement that takes an idle core first,
avoid (section 38.2). And a lock holder at nice 19 or in the idle class
kept the waiter up to 2 ms longer than one at nice 0, still within a
slice.

## Facts 8 and 23

| Asked | On Radix (main 708ba238) | DukUI's answer |
| --- | --- | --- |
| An interactive class | None: the fair class by nice level (EEVDF, 3 ms slices), batch, idle, and FIFO and round robin, which need `RLIMIT_RTPRIO` (radix-scheduling(7), ADR 0074) | `Interactive` runs at nice 0, like `UserInitiated`; the pool's queues put it first |
| Weights within the normal class | Nice -20 to 19, lowered only | Each class has threads of its own, made at its weight and never changed |
| A background class | `SCHED_IDLE`, the share of nice 19 | `Background` |
| Performance or efficiency cores | No call; a woken thread goes to the fastest idle CPU (ADR 0740) | No preference is stated; the scheduler's placement stands |
| Locks that pass on priority | Only from a real-time waiter to a kernel mutex's owner; no priority-inheriting futex | DukUI's shared locks stay short; measured above, a lesser holder adds about a slice |
| The cost of a change of class | 1.3 to 2.6 µs, and only downward | Classes never change on a thread |
| A foreground hint | None | Only the activated window's frames fan out (section 38.3) |
| A CPU set's threads one per core first, and a hint for it | Neither: the nearest idle CPU comes first, an SMT sibling of a busy core included | Workers run where the scheduler puts them; 23c measures it on a machine with SMT |
| The CPUs an app may use, and a notice of a change | `sched_getaffinity` gives the CPU set; the quota cannot be read without the domain; no notice | The pool reads the CPU set through sysapi when it starts and every 100 ms while jobs run |

## What the scheduler and sysapi lack

These go into section 45.4's table of what DukUI needs from the system;
none blocks 23a.

- sysapi calls for a thread's scheduling policy (radix-process(2)'s
  `scheduling`) and its CPU mask (`affinity`, `set_affinity`), which PR 2c
  uses.
- `available_parallelism` in Radix's standard library from the CPU mask,
  as Linux's counts it, so programs that size themselves by it follow
  their CPU set.
- A way for a program to read its own domain's CPU quota and CPU set,
  and a notice when either changes.
- A way for a program to raise its own threads back to the class it
  started with, so a running job can be raised when a more urgent one
  waits for it.
- An interactive class, and windowd's foreground hint (section 38.3).
- Placement that takes an idle core before an SMT sibling of a busy one,
  and a hint for a program's workers to ask for it.
