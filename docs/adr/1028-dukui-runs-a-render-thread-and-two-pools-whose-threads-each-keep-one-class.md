<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1028. DukUI runs a render thread and two pools whose threads each keep one class

- Status: Accepted
- Date: 2026-12-12

## Context

DukUI's design (sections 38.1 to 38.4) gives an app a UI thread, a
render thread, a CPU pool sized to the CPUs the app may use with a queue
for each of four priorities, and a blocking pool that grows for work that
waits. It proposed that a pool's thread take the scheduler class of each
job it runs, changing it only when the next job's priority differs, and
that `Interactive` use an interactive class of the scheduler.

The pools spike (docs/spikes/dukui-pools.md) measured a prototype on the
office desktop of section 44.1 under Radix. Radix lets a thread lower its
class and never raise it again, root included (ADR 0074: `RLIMIT_NICE`
and `RLIMIT_RTPRIO` are 0). A worker that dropped to the idle class for a
`Background` job therefore ran every later job, a frame's pieces among
them, in the idle class. Radix has no interactive class, no foreground
hint and no priority-inheriting lock for the fair class; a change of
class costs 1.3 to 2.6 µs. A `UserInitiated` job queued behind running
lesser jobs waited for one of them to end: 9.8 ms at the median, 19.8 ms
at the 99th percentile behind 20 ms jobs. Standard Rust's
`available_parallelism` does not follow a CPU set on Radix, and nothing
tells a program that its CPU set or quota changed.

## Decision

- **The threads are those of section 38.1**: the UI thread, the render
  thread, the CPU pool with one worker for each CPU the app may use, the
  blocking pool with its cap of 64 and its reserve of 8 for DukUI's own
  jobs, and the async runtime.
- **Each class has threads of its own, and a thread never changes
  class.** Each pool keeps a set of threads for each scheduler class,
  made when a job of that class first needs one; a thread takes its class
  once as it starts, before its first job, and keeps it. On Radix:
  - `Interactive` (the UI and render threads and a frame's pieces) and
    `UserInitiated` run at nice 0, the class a program starts in. The
    pool's queues take `Interactive` first; nothing else tells them apart
    until Radix has an interactive class.
  - `Utility` runs at nice 5.
  - `Background` runs in `SCHED_IDLE`.

  With `Background` work in `SCHED_IDLE`, a frame drawn while every
  worker was busy took the time of its own thread alone (3.85 ms against
  3.84); with the same work at nice 0, its 99th percentile rose to 6.9 to
  9.1 ms.
- **Urgent work never waits for a lesser job to end.** The CPU pool runs
  at most as many jobs of `UserInitiated` and `Interactive` at once as
  the app may use CPUs, and, apart from them, at most as many of
  `Utility` and `Background`. An urgent job starts at once on a thread of
  its own class, and the scheduler's weights take the CPU from the lesser
  job. The queued `UserInitiated` job's wait fell to 3.5 µs at the
  median, and a frame drawn while every worker was busy halved to
  1.93 ms.
- **A frame fans out behind one shared counter** that the frame's own
  thread claims from too, to at most the app's cores less two, the
  frame's thread counted, and only in the activated window (sections
  38.2 and 38.3). Two threads drew a frame in 1.96 ms that one drew in
  3.84 ms, with the same results. In the speed gate's sweep (ADR 1050) a
  window drawn whole on four CPUs took 1.21 ms with one thread, 0.70 with
  two and 0.51 with four. The two CPUs left are for the window server and
  the app's own work.
  On a server with 44 cores it took 3.72 ms with one thread, 1.32 with four,
  0.87 with eight and 1.00 with as many as this rule gives.
- **The pool reads the CPUs the app may use** from the thread's CPU mask
  (`sched_getaffinity`, 2.1 µs), never from `available_parallelism`, when
  it starts and every 100 ms while jobs run, since no notice comes. The
  CPU quota is read where the system lets a program read it. A pool
  narrowed from four CPUs to two resized within 9 ms of a 20 ms re-read
  and never ran more jobs than CPUs after.
- **A raise moves what it can.** A queued job that a more urgent waiter
  raises moves to its new priority's queue (section 38.3). A running job
  keeps its thread's class, since Radix lets no thread raise itself. So
  DukUI's own jobs that Quit or sign-out may wait for, saving a stored
  model and a `.latest` write, run no lower than `Utility`.
- **Core kinds and locks.** DukUI states no preference for performance or
  efficiency cores; Radix's placement (ADR 0740) stands. DukUI's shared
  locks are held for microseconds. No lock passes on priority, but
  Radix's fair class bounds a lesser holder's delay at about a slice: a
  nice-0 waiter on a lock held for 3 ms waited 3.0 to 3.5 ms at the
  median on the office desktop whatever the holder's class, and 5.2 ms
  on a twelve-CPU desktop with the holder at nice 19 or in the idle
  class, against 3.2 to 4.2 ms at nice 0.

## Alternatives

- **A worker changes class per job, as proposed.** Radix refuses every
  change back up, for root too, so the first `Background` job would leave
  its worker in the idle class for good.
- **All threads at nice 0.** A frame drawn while every worker computed a
  `Background` job had a 99th percentile up to 2.4 times its own
  thread's.
- **One cap for all jobs, with no reserve.** An urgent job then waits for
  a lesser one to end, up to that job's length.
- **Raise `RLIMIT_NICE` for desktop apps.** It would let threads change
  class both ways, but lets every app outrank the system's own services,
  and the reserve already keeps urgent work from waiting.

## Consequences

- An app has at most one set of threads for each class it uses, so a
  busy app can have up to twice its CPUs of running threads, the lesser
  half at lower weights. Section 44.1's Threads row reads: never more
  running jobs of `UserInitiated` and above than the CPUs the app may use,
  nor more of `Utility` and below; a frame's pieces on at most the app's
  cores less two; the UI and render threads never wait for a CPU behind
  the app's own jobs.
- Section 45.4 gains what the scheduler and sysapi lack (the spike's
  report lists them): sysapi calls for a thread's policy and CPU mask,
  which PR 2c uses; `available_parallelism` from the CPU mask; a program's
  read of its own quota and CPU set with a notice of change; a way to
  raise a thread back to its starting class; an interactive class with
  windowd's foreground hint; and idle-core-first placement on SMT. When
  the interactive class comes, `Interactive` moves to it with no change
  to the API.
- A thread that sleeps to a deadline woke 260 µs late at the median on
  an idle office desktop, and up to 509 µs at the 99th percentile on a
  second desktop, against 3 µs while busy. The frame clock's latch lead
  (section 35.2) allows for it.
