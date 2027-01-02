<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Scheduler

This note describes the Radix scheduler as of Phase 4: threads and their
contexts, the run queues and the scheduling classes, how threads block,
wake and switch between CPUs, placement and load balancing, mutexes with
priority inheritance, RCU, the lock checker, and resource domains with the
out-of-memory policy. It ends with the semi-formal argument that the
scheduler is correct (spec 15) and the checks behind it. The user-facing
description is `radix-scheduling(7)`; `radix-debug(7)` covers the
self-tests, the lock checker's reports and the `threads`, `sched`,
`domains` and `locks` commands of `kdb`. The decisions behind the design
are ADRs 0027 to 0030.

## Crates

```text
kernel/sched            radix-sched: the policy, as plain data structures with
                        no locks and no hardware: nice weights (weight.rs), CPU
                        sets (cpuset.rs), the EEVDF fair queue (fair.rs), the
                        real-time queue (rt.rs), the topology and the placement
                        and balancing decisions (topology.rs); host tests,
                        property tests and Kani proofs (proofs.rs)
kernel/sched/tla        Scheduler.tla: the TLA+ model of blocking, waking and
                        the switch handoff, with two TLC configurations
kernel/lib/lockdep      radix-lockdep: the lock-order checker
kernel/lib/sync         radix-sync: spin locks, mutexes, RCU read sections and
                        the hooks through which they reach the scheduler
kernel/arch/x86_64      thread.rs: contexts and the switch; fpu.rs: extended
                        state; lib.rs: idle with MWAIT or HLT
kernel/radix            sched/: the mechanism (threads, run queues, the switch,
                        waiting, balancing, RCU grace periods, lock hooks);
                        percpu.rs; domains.rs; oom.rs; work.rs;
                        schedtest.rs: the Phase 4 self-tests
```

`radix-sched` and `radix-lockdep` forbid `unsafe` and build for the host,
where their tests run. The kernel side has one new `unsafe` site, the
call into the context switch (`sched::switch`), whose contract is that
both contexts are valid and the outgoing one is the running thread's.

## Threads and contexts

A `Thread` (`sched/thread.rs`) is shared through `ThreadRef`, an `Arc` in
the kernel heap. The registry holds every thread until the `reaper`
thread frees it, so references dropped elsewhere (in run queues, the wait
table, timers) are never the last, and nothing is freed in an interrupt
handler or under a run-queue lock. A thread's scheduling state (`State`:
ready, blocked with a reason, or dead; its policy, affinity, lag and lent
priority) sits under the thread's own spin lock. What a run queue needs
while it holds only its own lock (the class the thread is queued in, its
weight, the CPUs it may use) is copied into atomics written with both
locks held.

A context (`arch/x86_64/src/thread.rs`) is a stack and a one-page
*context block*: the saved stack pointer, an `on_cpu` word, and the
extended-state save area. A new thread's stack (16 KiB, or 32 KiB for a
program's thread, ADR 0523), block and an unmapped guard page below them
are one area of the mapping window, so an overflow faults on the guard.
Each CPU starts with an idle thread made from its start-up stack; the
boot code becomes the thread `kmain`.

**Eager extended state.** Every switch saves the outgoing thread's x87,
SSE, AVX and AVX-512 registers and protection keys (those the CPU has;
XCR0) with XSAVEOPT, or XSAVE, or FXSAVE without XSAVE, and restores the
incoming thread's. AMX is enabled too but held off with XFD, so its tile
data is never saved (saves and restores do not ask for it) and its
instructions fault: XCR0 then matches what
a hypervisor's host enables, as a Linux guest's does, and KVM need not
switch it at every exit (ADR 0120).
Lazy switching would trap a thread's first use after a switch instead,
which leaked one thread's registers to another through speculative
execution (CVE-2018-3665) and costs a trap per switch for any thread that
computes. The kernel itself is built without SSE. Its AES, for encrypted
disks, borrows the registers for some microseconds at a time and gives
them back as they were (ADR 0974); nothing else of it touches them.

## Run queues and classes

Each CPU has one run queue (`sched/queue.rs`) under one spin lock, taken
with interrupts off. The running thread stays in its queue, marked as
running. `Rq::pick` takes the most urgent real-time thread, else the fair
queue's pick, else the CPU's idle thread, which is in no queue.

**Fair class.** `FairQueue` (`fair.rs`) is EEVDF (Stoica and
Abdel-Wahab, 1995). Each entity has a weight `w` (1024 at nice 0; each
nice level weighs 1.25 times the next, computed in `weight.rs`), a
virtual runtime `v` that advances by `t · 1024 / w` while it runs for
real time `t`, and a virtual deadline, `v` plus its slice (3 ms) in
virtual time. The queue's virtual time `V` is the weight-averaged `v`. An
entity's lag `V − v` is the service it is owed; it is *eligible* when its
lag is not negative, and the queue runs the eligible entity with the
earliest deadline. An entity that leaves takes its lag along, clamped to
about two slices, and comes back with it. A new entity starts at lag 0
with half a slice.

A fair thread that yields gives up the rest of its slice, as in Linux
since 6.18: if it is eligible, its `v` moves on to its deadline and it
gets a new deadline a slice later, and until the next pick it loses ties
of deadline to the others (otherwise the running entity wins them, which
saves needless switches). Moving only the deadline, as Radix did before
ADR 0041, kept the CPU with a thread that was owed time while it was the
only eligible one: two programs yielding to each other on one CPU could
make tens of thousands of yields without a switch, up to the lag limit.

A woken entity takes the CPU from the running one when it is the pick and
its deadline is earlier, but not while the running one is still eligible
and has not used up the slice it was picked with (run to parity, Linux's
`RUN_TO_PARITY`, its default since 6.6; ADR 0654). A thread that wakes
another and is about to wait itself, as a client sending a request, gets
to its wait first, and the two switch once. The protection ends when the
running entity's deadline passes (`charge` gives it a new one), when it
yields, and as soon as it runs ahead of `V`, so it never keeps the CPU
past its share. Real-time threads still preempt at once.

The queue keeps `W = Σ w` and `S = Σ w (v − v₀)` for a base `v₀`, the
smallest `v` (moved by `rebase`), so `V = v₀ + S / W` and eligibility,
`(v − v₀) · W ≤ S`, are exact integer arithmetic in `i128`. Virtual times
are `u64` that may wrap; only differences, as `i64`, are compared. The
divisions (`mul_div`, `avg_vruntime`) are done in 64 bits whenever the
numbers fit, which they nearly always do, and in 128 bits otherwise: the
answer is the same, and x86-64 divides 128-bit numbers in a library call
several times dearer, on every switch (ADR 0040).

**Real-time classes.** `RtQueue` (`rt.rs`) holds FIFO and round-robin
threads, priorities 1 to 99. The highest priority runs; among equals the
one queued first. A round-robin thread goes to the back of its priority
after each 100 ms quantum. A thread preempted by a higher priority keeps
its place at the front. A real-time thread's effective priority is the
higher of its own and the one lent to it (see *Mutexes and priority
inheritance*); a fair thread with a loan is queued as real-time.

**Domain weights.** A fair thread's weight in the queue is its nice
weight scaled by the CPU weights of its resource domains (see *Resource
domains*). On each CPU a domain's time is split between its own threads
and its child domains in proportion to their weights, its own threads
together counting as one child of the default weight 100. `Rq::reweigh`
works the shares out again whenever the fair queue's membership changes,
and `FairQueue::reweight` keeps each entity's lag across the change. The
weights are scaled to sum to 1024 per queued thread. When every queued
thread is in one domain, as is usual, the domain's branch of the tree
cancels out and each thread's weight is its part of their nice weights,
which `reweigh` works out without building the tree. This is a flat
approximation of a hierarchy of queues: it gives the right shares among
the threads that are runnable on one CPU, and the balancer evens the
thread counts between CPUs, but it does not move time between CPUs to
even out domains.

## Switching

A CPU switches only in `reschedule`, for one of four reasons: the running
thread blocks, yields or exits, or something more urgent waits
(a request to switch, which a timer interrupt or a wake-up sets). With the
thread's lock (for block and exit) and the run queue's lock held, it
updates the thread's state, charges the running thread's time, picks the
next thread, makes it `rq.current`, and lets go of both locks. Only then
does it call the context switch, so **no lock is held across a switch**.

The switch saves the callee-saved registers on the outgoing stack,
stores the stack pointer in the outgoing block, clears its `on_cpu`
word, then spins until it can set the incoming block's `on_cpu` from 0
to 1 (`lock cmpxchg`, `pause`), loads that block's stack pointer and pops
the incoming registers. Interrupts are off throughout, and between
clearing one word and setting the other the switch touches no stack. A
thread that another CPU picks while this CPU is still switching away from
it (it was woken, or pulled by a balancer, meanwhile) is simply waited
for. Before the switch the CPU records an RCU quiescent state and hands
the outgoing thread's held mutexes to the lock checker (`switch_out`);
after it, the incoming thread takes its own back (`switch_in`); with the
checker off, neither does anything. `reschedule` finds the running
thread through its CPU's `current` word, borrowed, rather than cloning
the run queue's reference, which would cost a lock and two atomic counts
per switch. A thread
that exits is put on the reaper's list before its last switch, and the
reaper frees its stack only once its `on_cpu` word is clear, that is once
the switch away from it has saved it. The thread its CPU switches to
wakes the reaper then, so the reaper never looks too early and waits,
and wakes it on that CPU, as Linux frees a task on the CPU it ended on:
waking it where it last ran, an idle CPU as often as not, cost an
interrupt and a halt for every thread that ended, each an exit to the
host in a virtual machine. The reaper looks again after a millisecond
only if a dead thread's lock was held while it looked.

**Preemption.** Spin locks and RCU read sections raise the CPU's
preemption count; nothing else holds off preemption. They reach it, and
mutexes the running thread's token, through functions the kernel defines
by name, which fat LTO inlines into each lock, not through the hooks'
table (ADR 0406), as do the spin locks taken with interrupts masked for
the masking (ADR 0776). A request to switch is
acted on as the interrupt that set it returns, if the count is 0, or when
the last spin lock is let go: the guard restores the interrupt flag
first and then drops the count, so the reschedule it may trigger runs
with interrupts in the state the code expects. A wake-up that should
preempt a thread on another CPU asks that CPU to switch, and sends it a
reschedule IPI unless the CPU watches its request word: an idle CPU
watches it while it polls it (below) or waits with MWAIT on its line,
where the waker's write ends the wait; one halted with HLT always gets
the IPI. The word (`radix_sched::Resched`, ADR 0555) shares its cache
line only with the load the CPU publishes (how many threads it runs, its
highest real-time priority, whether it is online), which a waker reads
just before it writes the word and which the CPU writes itself as its
queue changes, so the waker's one atomic write is the only traffic from
another CPU on the line an idle CPU spins on.

**The inbox** (ADR 0556). A thread woken for another CPU that runs
nothing is not queued by the waker: the waker lets go of the thread's
lock and, with interrupts masked, hands the thread over (`hand_over`).
The request word's upper bits hold the address of the newest thread
handed over, and each thread the address of the one before it
(`handed_next`), so one compare-and-swap puts the thread in the inbox,
asks for the switch and reads whether the word is watched. Every switch
begins by taking the word (`take_handed`), before any lock: a load of
its own line, then, only if something was asked for, one exchange that
withdraws the request and empties the inbox. The CPU queues the threads
oldest first, each under its own lock and then the run queue's, so its
run queue's lock and lines never leave its cache for a wake-up. Queuing
the thread from the waker took the idle CPU's lock and wrote its queue
and published load there, and the idle CPU then took each of those lines
back to pick the thread: each line crossed twice, at some 170 ns a
crossing on CI's Intel runners. A CPU that runs a thread, or the waker's
own, still gets the thread queued directly. A waker whose thread last
ran on another CPU that may run it, and that placement would choose
anyway if it were idle, first tries one compare-and-swap of that CPU's
word from exactly "watched, nothing asked, empty inbox"
(`hand_over_to_idle`, ADR 0798), with the thread's lock still held: it
reads nothing of that CPU before, so the word's line comes to it once,
to own, rather than once to share for the load and again for the swap.
If the swap fails, the waker chooses a CPU as above. A futex waker
gives the wake-up its waiter's reference (`wake_given`), which goes to
the queue or inbox as is, so no reference is counted on the waker's
CPU. An IPC call or reply
(`wake_sync`) puts the woken thread on the waker's CPU when it may run
there, and otherwise hands it over the same way. A driver's thread that
hands on what an interrupt brought and then waits for the next
(`lazily_handing_on`, ADR 0710) keeps a thread it wakes on its own CPU
too, where it would have been handed to an idle one, if that thread may
run here and the waker is all the CPU runs: the reader of a virtio
input device runs after the device's thread, and no sleeping CPU is
interrupted for a key or a motion. A thread that may wait once it has
handed on, as a socket's writer, keeps the thread it wakes when the
CPU's guess says so (`maybe_handing_on`, ADR 0831; see *Placement and
balancing*). An idle CPU with a switch pending
does not balance, since a thread on its way is on no queue yet.

**Layout.** What a wake-up reads and writes of a thread (its lock and
state, `wake_pending`, its queue flags, its CPU, `handed_next`, its
weight) fills two cache lines after its saved context (`Thread` is
`repr(C)` and 64-byte aligned). A CPU's run queue starts the line after
its request word, and the idle statistics only the CPU writes have a
line of their own. Compile-time checks keep these offsets, and
`-Zprint-type-sizes` shows the layouts.

**Idle polling** (ADR 0037, ADR 0551). Under a hypervisor, halting is
an exit to the host and so is the IPI that ends the halt. An idle CPU
therefore first polls its request word, with interrupts on
and preemption off, and marks it watched, so that a waker's write to it
is all a wake-up takes, with no IPI. How long it polls adapts as Linux's
cpuidle-haltpoll governor does (`radix_sched::haltpoll`): the limit
starts at 0, doubles (from 50 µs, up to 200 µs) when an idle period
outlasted it but ended within 200 µs, and halves when one lasted longer.
Unlike Linux's governor it learns only from wake-ups that other CPUs
send (ADR 0116): a waker on another CPU marks the request as remote
in the same write, and a period that the CPU's own interrupt ended, a device's
or the timer's, halves the limit, since that interrupt comes whether the
CPU polls or halts, and the hypervisor delivers it to a halted CPU
sooner. So a CPU whose threads wait only for disks halts at once.
A CPU that waits in hardware, on bare metal or with MWAIT, polls by the
same rule within 8 µs, the limit growing from 2 µs (ADR 0551): leaving
MWAIT's lightest state costs a microsecond or two, which a thread that
answers another across CPUs in a few microseconds would pay twice a
round trip. Linux polls before C1 for the same reason when its governor
expects a wake-up that soon.
A halt runs with preemption off too, so that the interrupt that ends it
leaves the switch to the idle loop, which ends the idle period first: a
switch on the interrupt's way out left the period open while other
threads ran, which counted their time as idle, in `/processes/stat` and in
what the limit learnt.
The waker asks for the switch and reads whether the word is watched in
one atomic read-modify-write; the poller stops watching and reads the
request in another. The two are ordered on the one word, so either the
poller sees the request or the waker sees the word unwatched and sends
the IPI. Which state a halt waits in, C1 or one of the deeper states
the firmware describes, the idle governor picks for each idle period
(ADR 0795); only MWAIT's states watch the word, so before HLT or a state
entered through an I/O port the CPU reads `pending` without setting the
watched bit, and wakers interrupt it. The TLA+ model
`kernel/sched/tla/IdleWake.tla` checks that no wake-up is lost with
polling and any mix of MWAIT's states and the others from one sleep to
the next, that every thread handed to
the CPU's inbox or queued on it runs, that no switch takes the word while
the idle thread watches it, and that a request a switch took is acted on
before the CPU runs on.

**Timers.** Each CPU has a list of its sleeping threads and their
deadlines, with room for every thread made ahead of time. The local APIC
timer runs one-shot (TSC-deadline where available) and is armed for
the earliest of the next sleeper's deadline, the running thread's slice
end and the 100 Hz tick, so sleeps end on time without a fast tick. It is
written only when that deadline is earlier than the one it is armed for
(ADR 0037): a write is an exit under a hypervisor, and a switch usually
leaves the next deadline where it was. A timer armed too early fires,
finds nothing due and is armed again. A deadline in nanoseconds is
turned into the first counter value at which the clock reads it, rounding
up: the clock's scale is rounded down, so scaling by the counter's rate
would land early, by tens of microseconds a day after boot, and the
timer would fire again and again until the clock caught up. Each CPU
counts its timer writes, and `ob bench` reports them per operation.
Under KVM a CPU that answers a TLB shootdown late also has its timer fire
every 250 µs for a while, so that interrupts a host holds for a running
virtual CPU are delivered sooner (ADR 0109); those firings are not ticks.

**An idle CPU's tick is paused** (ADR 0812). The tick charges the
running thread, balances, and lets a grace period pass; for a CPU that
runs nothing it only wakes it, a hundred times a second, and in a
virtual machine each time is an exit to the host and back. So the idle
loop pauses its CPU's tick as it halts (`Timer::tick_pause`), and the
tick comes again as the CPU leaves idle for a switch
(`Timer::tick_resume`). The timer's deadline, a sleeper's, interrupts as
ever. The tick is paused one of two ways. *At once* the timer is written
for the deadline alone, or disarmed, and written again for the tick as
the CPU leaves idle: no tick wakes the CPU, for two writes. *Lazily*
nothing is written: the tick that is armed comes once more and is not
armed again, so a CPU that leaves idle before it has paid nothing. Two
writes are two exits in a virtual machine, more than a thread that waits
50 µs for a disk or for another's answer should pay at each wait, so
each CPU guesses which kind its next halt is from its last ones
(`radix_sched::tickless::TickPause`): whether each of the last three
halts lasted a quarter of a tick or more makes a pattern, and for each
pattern a two-bit count says whether the halt after it did, as a
processor guesses a branch from its history. A machine at rest pauses
at once from each CPU's sixth halt; a window's program and the desktop,
which take turns in short halts and then wait long for the screen, are
guessed right once the frame's pattern has come round three times. The
boot CPU's tick comes back by itself for the load averages' sample,
every 5 seconds. What else the tick did for an idle CPU is done as
follows: the kernel log's readers are told as a CPU goes idle
(ADR 0811); a grace period does not wait for a halted CPU (*RCU* below);
a CPU with a thread waiting wakes a halted one to pull it (*Placement
and balancing*); and a CPU whose speed the kernel picks counts how busy
it is from the moment it leaves idle (`pstate::restart`). The kernel
flag `tick=always` keeps every CPU's tick, for telling whether a fault
is the pause's.

## Blocking and waking

Blocking and waking meet under the thread's lock:

- `wake(t)` first sets `t.wake_pending`, then takes `t`'s lock. If `t`
  is blocked it clears the flag, makes `t` ready and queues it on the CPU
  that placement picks (`enqueue_ready`), kicking that CPU if `t` should
  preempt what runs there. If `t` is not blocked yet, the flag stays set.
  If that CPU is another one and runs nothing, the thread goes in its
  inbox instead (above), once `t`'s lock is let go.
- `block` takes the running thread's lock and swaps `wake_pending` to
  false. If it was set, a wake came since the caller decided to sleep,
  and `block` returns at once, unless the switch's start took a request
  from the request word: that request may have been for a thread it just
  queued from the inbox, so the CPU chooses again, as if the thread were
  preempted. Otherwise it marks the thread blocked, takes it off its
  queue and switches away.

`block` may also return without cause, so every wait loops on its
condition. The general form is `wait::wait_until(key, reason,
condition)`: under the wait table's lock it checks the condition and, if
it does not hold, queues the thread under `key`; it then blocks; then it
takes itself off the table and checks again. Whoever makes the condition
true calls `wake_all(key)` afterwards, which takes the table's lock and
wakes every thread queued under `key`. `wait_until_or_timeout` adds a
deadline, sleeping on the CPU's timer list as well.

The wait table is one vector with room for every thread (grown in
`make_room` before a thread is created, outside every lock), since a
thread waits at most once at a time. It never allocates under its lock.

**Lock order.** The wait table, then the registry or a thread's lock,
then a run queue's lock. A run queue's lock is never held while taking
another run queue's except in the balancer, which takes two in CPU order.
A switch queues the threads in its inbox before it takes any lock, each
thread's lock then the run queue's, so it never holds a thread's lock
while taking another's.

## Placement and balancing

`Topology` (`topology.rs`) describes each CPU by its core, last-level
cache, package and NUMA node, read from the APIC IDs (CPUID's topology
and cache leaves, ADR 0797) and ACPI's SRAT and SLIT. Each CPU has five
*levels*: the CPUs of its core, of its last-level cache, of its package,
of its node, and the machine. A package splits between caches on AMD's
processors with several core complexes and Intel's with several dies;
elsewhere the cache level is the package. Each level holds the one
below: a package that spans nodes (AMD's NPS modes, or QEMU's default
topology when it emulates nodes) counts as one package per node, since
its last-level caches do not span nodes either. Levels that add no CPUs
are skipped, so a package with one cache is balanced at the cache level
alone. Each CPU's spans, and which of its levels add CPUs, are worked
out once when the scheduler starts (`Topology::finish`, ADR 0654), so
placement and balancing cost the same on a server of a hundred CPUs as
on four, apart from reading each CPU's load.

**Placement.** A waking fair thread goes to an idle CPU it may use, as
close as possible to where it last ran (walking the levels outwards),
else back there, else to the least busy CPU it may use
(`select_cpu`). A real-time thread goes to an idle CPU near its last one,
else its last one if that runs something less urgent, else the CPU
running the least urgent thing below its priority (`select_rt_cpu`).
Two cases need none of that and skip it (ADR 0042): a thread allowed on
one CPU goes there if it is online, and a thread whose last CPU is idle
and allowed goes back to it, which is what both functions would choose
first; only otherwise does the waker read every CPU's load.

**A thread that hands on keeps the thread it wakes** (ADR 0831). An
idle CPU is the right place for a woken thread whose waker goes on
working: the two run side by side. It is the wrong place when the waker
has handed its work on and waits for the answer, as a window's program
does once it has sent the desktop a frame and the desktop once it has
answered. The idle CPU is interrupted and brought out of its sleep, an
exit to the host and a virtual CPU woken under a hypervisor and the way
out of an idle state on a machine of its own, for a thread that could
have had the waker's CPU a few microseconds later with its caches warm,
and the answer brings the waker's CPU out of its sleep in turn.

A wake-up says what its waker does next in one of three ways. An IPC
call's caller waits by construction (`wake_sync`). A driver's thread
that waits for its next event says that it does
(`lazily_handing_on`): the display card's thread, once it has told the
holders that their frame shows, and an input device's. A socket's
writer, and a program that asks the display card's thread for its next
frame, often wait next and sometimes go on, and nothing says which this
time (`maybe_handing_on`). For those each CPU keeps a guess
(`radix_sched::HandOn`): 32 counts of two bits in one word, found by a
hash of the waker's address, as a processor guesses a branch by its
address. A count goes up when its thread waits within the grace
(`GRACE_NS`, 100 µs) of handing on and down when it goes on; from 2 the
thread keeps the thread it wakes.

A kept thread is queued on the waker's CPU, with no interrupt to any
CPU, and runs when the waker waits. Where the guess decided, the CPU's
timer is armed for the end of the grace (`CpuSched::kept_until`). If the
waker waits first, the switch takes the timer back (`hand_on_ends`,
`Timer::put_off_deadline`) and the count goes up. If the timer finds the
waker still running, it went on: the count goes down, and the kept
thread goes to an idle CPU it may use, which is told to run it
(`grace_over`, `balance::send_on`), or, if none is idle any more, has
this CPU as soon as the queue gives it. So a wrong guess costs the woken
thread the grace and no more, and two in a row end the keeping until
the thread waits again. A waker keeps nothing while its CPU runs
anything else, when the woken thread may not run there or is real-time,
and, on cores of more than one kind, on a core that is not of the
fastest. The guess is the CPU's, not the thread's: a thread's record
has no room to spare in the lines a wake-up touches, and the CPU's word
is in a line it owns. Two threads that take turns across two CPUs come
to share one within about six turns, since each has to be seen waiting
twice on the CPU it runs on. `kept` and `let_go` in `/processes/stat`
count the threads kept and those the timer gave away.

**Balancing.** Each CPU walks its levels from the closest out
(`sched/balance.rs`). At a level it compares its own group (the level
below, intersected with this one) with the other groups there, using
counts of runnable threads, and pulls one waiting thread from the busiest
group's busiest CPU if `should_pull(from, from_cpus, to, to_cpus)` holds:

```text
(from − 1) · to_cpus ≥ (to + 1) · from_cpus
```

that is, after the move the source group still has at least as much load
per CPU as the destination. A busy CPU tries a level every
`interval_ticks` ticks (1 for the core, 2 for the cache, 4 for the
package, 8 for the node, 16 for the machine); an idle CPU tries every
level before it sleeps. Only threads waiting in a queue move, never the
running one, and threads that ran within the level's cache window
(`is_cache_hot`: 0.5 ms within a cache, 2 ms between the caches of a
package, 5 ms across nodes) stay unless attempts at that level have
failed several times in a row. A CPU that halts with its tick paused
(ADR 0812) tries no more by itself, so a CPU with a thread waiting, which
ticks, wakes one halted CPU that the thread may run on at each tick
(`balance::offer`), and that one tries as it does before it sleeps: the
next CPU up from the busy one, tick after tick, so that the failures
that force a warm thread over add up on one CPU as before; every 8th
tick the next one up from a place that moves on by one CPU each time,
so that a CPU whose own group is too busy for it to pull does not keep
the others from being asked. Linux's busy CPUs kick one idle CPU the
same way, to balance for all the idle ones.

**Cores of more than one kind.** Intel's processors from the 12th
generation Core on have performance cores, with two hardware threads
each, and slower efficient cores of one; CPUID leaf 1Ah tells each CPU
which kind it is (ADR 0740). Once every CPU is up, `rank_cores` gives each
a rank, highest first: a performance core's first thread, an efficient
core, a performance core's other threads, which share their core with a
first thread that is busy whenever they are chosen after it. The topology
is then *ranked*, and a waking thread goes to an idle CPU of the highest
rank it may use, the nearest of them, before any slower idle CPU; the
shortcut back to an idle last CPU holds only when that CPU is of the top
rank. Balancing still counts threads alone, and never moves a running
thread, so a thread running alone on a slower CPU for 4 ms
(`MOVE_UP_NS`), with a faster CPU it may use idle, is moved there at its
next preemption, which the tick asks for (`move_up`, `faster_idle`). With
every rank equal a ranked topology chooses as an unranked one, which a
property test checks, and on a processor whose cores are all of one
kind, or with `hybrid=off`, nothing is ranked. `/processes/stat` counts
the moves (`moves_up`).

**Affinity.** A thread's affinity is a `CpuSet`. `set_affinity` updates
it under the thread's lock. A queued thread on a CPU it may no longer use
moves at once; a running one is kicked, and `reschedule` moves it as it
is preempted.

## Mutexes and priority inheritance

`radix_sync::Mutex` is a word holding the owner's token (its thread
pointer) and a *waiters* bit. Uncontended, taking and letting go are one
compare-and-swap each. Contended, `mutex_wait` (`sched/wait.rs`) first
spins while the owner is the running thread of some CPU
(`sched::is_running`), taking the mutex if it finds no owner, for at
most 4,096 pause instructions (some microseconds to a fifth of a
millisecond, by CPU): a critical section is usually far shorter than a
sleep and a wake-up. Once the owner does not run, or the
spin ends, it takes the wait table's lock, sets the waiters bit (taking
the mutex instead if it was let go meanwhile), queues the thread with
the priority it lends, and blocks. With the bit set the owner can let
go only through `mutex_wake`, which needs the table, so the owner seen
under the table's lock stays the owner while the waiter queues.

`mutex_wake` picks the most urgent waiter (highest priority, then first
come). If that waiter is real-time, or has lost the mutex 4 times
already, it hands the mutex straight to it: it writes that waiter's
token into the word, keeping the waiters bit if others remain, makes the
new owner the owner of the remaining waiters, and wakes it, and nobody
can take the mutex in between. Otherwise it lets the mutex go: it clears
the owner, keeps the bit only if others remain, and wakes the waiter to
try again. A spinning thread may take the mutex first; the waiter then
counts a loss and queues again in the place it had. Without this, every
critical section after two threads first met waited for a sleeper to
wake, and the queue never drained (ADR 0368). `kernel/radix/tla/Mutex.tla`
checks the protocol: mutual exclusion, no lost wake-up (the bit is set
exactly while someone is queued), the handoff to real-time waiters, at
most 4 losses, and every thread getting the mutex.

**Priority inheritance.** A real-time waiter lends its effective
priority to the owner (`lend`). The owner's loan (`boost`) is the
highest priority among the waiters of all mutexes it holds
(`lent_to`), and if the owner itself waits for a mutex, its new
effective priority is lent on along that chain, up to 16 owners. When
the owner lets go, it keeps only what waiters on its other mutexes lend
it, and the new owner inherits the loans of the remaining waiters. A
waiter whose own priority changes (`priority_changed`) recomputes its
owner's loan from scratch. Fair waiters lend nothing: among fair threads
EEVDF bounds every wait for the CPU already, and lending a nice level
would have no clean meaning across domains.

Because a real-time waiter that is the most urgent always gets a
handoff, a real-time waiter always wins over a fair one. The `work/N` workers are therefore fair
(nice −20), not real-time: a real-time worker taking a mutex in a loop
would starve a fair thread waiting for the same mutex (ADR 0027).

## RCU

A read section (`radix_sync::rcu::read_lock`) raises the preemption count
and nothing else, so it costs two per-CPU increments. A CPU that switches
threads, goes idle, or takes a tick that interrupted code with a
preemption count of 0 (and not another interrupt handler) cannot be
inside a read section that began earlier: it has passed a *quiescent
state* (`sched/rcu.rs`).

A grace period starts with the set of CPUs that run threads and ends when
each has passed a quiescent state; CPUs that stop running threads drop
out. A CPU halted in its idle loop *rests* (`CpuLocal::rest`) and is
left out from the start (ADR 0812): it is in no read section, and with
its tick paused it would pass no quiescent state until something woke
it. It says that it rests just before it halts and then passes a
quiescent state, for a grace period that began before; the interrupt
that ends its halt ends its rest before the handler runs. A grace period
that finds every CPU at rest completes at once. `synchronize` waits for the grace period after the one under way, if
one is: a reader that began after the running one started might still be
inside. Grace periods run one at a time and are shared, so many callers
cost one grace period. With one CPU, `synchronize` returns at once: a
thread that can call it is not in a read section, and no other CPU runs
one. Where sleeping is not allowed it also returns at once, since there
is nothing safe to do; such callers are bugs.

A writer that cannot wait for a grace period, or should not (it lasts
until every CPU has switched, up to a tick), *defers* the free instead
(`radix_sync::rcu::defer`, ADR 0366): a `Deferred` inside what it retired
goes on a queue with the grace period `synchronize` would wait for, and
the `rcu` thread makes the calls whose grace period has completed, in the
order they came. Deferring allocates nothing and returns at once; with
one CPU the call is made at once.

## Per-CPU data

`PerCpu<T>` (`percpu.rs`) holds one value per CPU, each on its own cache
line. `PerCpu::this` gives the current CPU's value to code that cannot
move meanwhile (interrupts off, a spin lock held or preemption held
off), and `PerCpu::with_own` holds preemption off itself. Values can also
be reached by index, which the scheduler uses to look at and lock other
CPUs' run queues. The running thread is found another way: each switch
also writes it to a word of the architecture's per-CPU block (`gs:[40]`
on x86-64), which one instruction reads, so finding it, as every system
call does, holds nothing off; whatever CPU the code is on when it reads
the word, the thread running there is its own (ADR 0042).

## The lock checker

`radix-lockdep` is a lock-order checker after Linux's lockdep. Every spin
lock and mutex acquisition goes through `radix_sync`'s hooks to the
checker when it is on. When it is off, the kernel tells `radix_sync`
(`set_checking`), and the locks skip those two calls altogether: a
same-CPU round trip takes some twenty locks, and the calls were a sixth
of its instructions (ADR 0040). It keeps a graph over lock *classes* (every lock
created at one source location, plus the subclass `lock_nested` names)
with an edge `A → B` when `B` was taken while `A` was held, in the same
context. Taking a lock whose class would close a cycle is reported at
once, with the places both orders were seen. It also reports recursion
within a class, a class taken in an interrupt handler and elsewhere with
interrupts on (directly or through a chain), and sleeping where it is not
allowed (a mutex or a switch with a spin lock held, interrupts off, or in
an interrupt handler).

Threads can also wait for each other with only one lock between them: one
holds it and waits for work that another does, and that one takes the lock
on the way. A `radix_sync::Duty` stands for such work, as Linux's
`lock_map_acquire` does. The worker is on duty while others depend on it,
whoever waits says so, and the checker sees both as the taking of a mutex
that is not there. The disks have one (`SERVING`): a USB disk, a floppy
drive and an optical drive each have a thread that carries out their
requests, and it takes the lock of the list of disks. The power-off once
flushed each disk with that list locked, and hung when the two met, which
was seldom. With the duty the checker reports that order each time, met or
not, and the `slow-end` boot test fails on it. A wait for any disk counts,
whether a thread serves that one or not.

Each CPU has a stack of held locks. Spin locks never outlive a thread's
time on a CPU; mutexes do, so the scheduler moves them into the thread at
`switch_out` and back at `switch_in`. Everything is in fixed tables (512
classes, 32 held locks per CPU, 8 saved mutexes per thread). The first
report, or running out of room, turns the checker off: after one report
the graph may be inconsistent, and follow-on reports would hide the first.
It is on by default in debug builds and off in release builds; the
`lockdep` flag overrides either (ADR 0028). The boot tests run every
Phase 4 case, `bios-usb` and `slow-end`, a normal boot to its end, with it
on, and fail on any report except in the `lockdep` case, which seeds them.

## Resource domains

A resource domain (`domains.rs`) is a node in a tree under the root
domain `system`, which holds the kernel's threads. It has a CPU weight (1
to 10,000, default 100), an optional memory limit in pages, an
out-of-memory class (`app`, `service` or `system`; never more protected
than its parent's), an optional supervisor, and counters: pages charged
and their peak, refused charges, threads and out-of-memory stops. Domains
are kernel objects of kind `ResourceDomain`: `caps::create_domain` makes
one together with its first capability, `caps::domain_at` finds the
domain a capability names, and deleting the last capability takes the
domain off the table, or if threads still run in it, the last of them
leaving does (ADR 1481); it is freed once its last thread and reference
let go (ADR 0029).

Charges go up the tree: a charge that would pass the limit of the domain
or of any domain above it is refused, and the caller's allocation fails
with an error. A thread's stack is charged to its domain (and a spawn
over the limit fails with `OverLimit`), and since Phase 6 so are the
kernel objects a program makes with `process.create`
(`docs/design/processes.md`). A thread counts in its domain until it exits, not until its
last reference goes, so "the domain has no threads" means its threads
have stopped running.

## CPU bandwidth

A domain may have a CPU quota (`set_cpu`, ADR 0940), after Linux's cgroup
v2 `cpu.max`: a number of nanoseconds of CPU time in each period, for the
domain and the domains below it together, on every CPU, with up to a
burst of unused quota carried over. The arithmetic is in
`kernel/sched/src/bandwidth.rs`, which the host tests run; the domain
keeps it under a leaf spin lock (`Domain::cpu`).

- **The pool.** The time left in the period. A period is 1 ms to 1 s
  (100 ms until set), a quota at least 1 ms, a burst at most the quota,
  and the two together within 2^44 microseconds.
- **Lazy refill.** No domain has a timer. Whoever takes a grant, or looks
  at a throttled domain, first after a period has ended refills the pool
  for every period that has passed at once, `min(pool + periods x quota,
  quota + burst)`, which is what refilling each period gives. The
  counters (`periods`, `throttled_periods`, `throttled_ns`, `bursts`,
  `burst_ns`) are counted as periods end, as Linux's `cpu.stat` shows
  them.
- **Grants of 5 ms.** A CPU that switches to a fair thread of a capped
  domain, or of one below it, takes up to 5 ms (`GRANT_NS`, Linux's
  `sched_cfs_bandwidth_slice_us`) from the pool of each capped domain of the
  thread's chain, at most four (`Rq::switch_grant`). A switch to another
  thread of the same domain keeps them; a switch to another domain, or to
  idle, gives back what is left. `Rq::charge` takes the time the thread
  ran from each grant at every switch and tick, and takes another when one
  runs out. A pool that is empty then throttles the domain.
- **The grant's own deadline.** `Rq::slice_end` returns the earlier of the
  slice's end and the end of the smallest grant, so the CPU's deadline
  timer fires when a grant runs out, even for a thread alone on its CPU: a
  capped domain is stopped within the timer's precision, not the tick's.
  A CPU may run past its grant before the timer fires; the pool then goes
  below zero and the next period repays it.
- **The hold.** A throttled domain has its `THROTTLED` bit set and the
  running thread is marked held. Each thread of it waits on its way back
  to user mode (*The freezer and the hold*), with the period's end as the
  deadline of its wait; on waking it refills the pool if no one has, and
  either goes on or waits again. A thread of a throttled domain that a CPU
  switches to is marked held at once. Nothing is woken under a run queue's
  lock: a throttle found in `charge` or `switch_grant` sets bits only. A
  thread that is in the kernel when the pool empties finishes there first,
  and its time is charged to the pool.
- **Fair threads only.** As Linux's `cpu.max` caps only SCHED_NORMAL,
  SCHED_BATCH and SCHED_IDLE tasks, a real-time thread of a capped domain
  is not held, and its time still counts in `cpu_usage`.
- **Idle weight.** A domain that is idle (`cpu.idle`) has a share of 3
  against a default domain's 1024 (`Domain::share_weight`), as a SCHED_IDLE
  task weighs against a nice-0 one. Its own weight is kept and applies
  again when idle is cleared, where Linux refuses a weight write meanwhile.
- **Cost.** One counter of the kernel's says whether any domain has a quota,
  so a switch between threads of unlimited domains does one load and a
  branch more, and a switch inside one limited domain keeps its grants
  with a pointer compare. A switch that finds the grants needed takes the
  pool's lock for each capped domain of the chain, in the run queue's lock.
- **Given-back time.** Unused time a CPU gives back serves the domain's
  threads that still run; it does not wake threads waiting for the period's
  end. Linux's slack timer hands such time to throttled CPUs after 5 ms; the
  difference is at most one grant for each CPU in each period.

A domain's CPU time is counted whole: a thread that exits adds its user
and system time to its domain and to every domain above it, in the same
hold of the registry's lock that marks it gone, so `cpu_usage` counts a
thread once and the total never falls.

## The freezer and the hold

A domain can be frozen (`set_frozen`, ADR 0941), as `hull pause` freezes a
container, after Linux's cgroup v2 `cgroup.freeze`. A frozen domain and a
throttled one are held the same way, so there is one path and one model.

**The hold.** A `Thread` has one flags byte, `STOP`, `SIGNALLED` and
`HELD`, read with one load on every return to user mode (`user::on_return`);
nothing is added to the run queues. A thread whose domain, or one above it,
is frozen or throttled runs on until it is about to return to user mode and
then waits there, holding no kernel lock (`user::hold::park`):

1. It leaves at once if it is asked to stop.
2. If no domain of its chain holds it now, it clears HELD, issues a full
   barrier, and looks at the domains again; if one holds it now it sets
   HELD again and waits. The order matters: a freeze marks the domain
   first and the thread second.
3. Otherwise it waits on its domain's hold key. While a freeze holds it,
   the wait has no deadline and ends once no domain of its chain is
   frozen; while only a throttle holds it, the wait ends once no domain is
   marked or at the period's end, its deadline. The wait's condition only
   reads the marks, as `wait_until` requires; the refill of a quota whose
   period has ended is step 2's look.

`returning_interrupted` checks a stop, then the hold, then signals;
`deliver` checks the hold at the top of each pass, so a thread continued
from a job-control stop while frozen waits before it runs a handler. The
last look with interrupts masked is that all three flag bits are clear. A
parked thread shows as sleeping, its wait `held`, so linuxd shows `S`.
Kernel threads never return to user mode and are never held.

**Freezing.** `user::hold::freeze` sets `FROZEN` on the domain, walks the
registry and sets HELD on every thread within the domain, interrupting the
threads that run on other CPUs (`sched::interrupt_running`: the interrupt
without the wake, so a blocked thread stays blocked), then polls every 1 ms
until every thread is frozen or the caller's limit passes. A thread is
frozen when it is parked, blocked in a wait, not yet started or exited. A
thread made in the domain during the freeze is marked by
`sched::make_thread`, which looks at the domain once the thread is in the
registry the freeze walks. A wait is never ended by a hold: a thread
blocked in a call stays blocked, with no EINTR and no restart, and if its
call ends while frozen it finishes the call and parks on its way out.

**Thawing.** `user::hold::thaw` clears `FROZEN`, then `user::hold::release`
wakes each parked thread within the domain that no frozen domain holds now.
A thread held by a frozen domain above stays asleep. A thread a throttle
still holds is woken all the same, as it parked with no deadline while
frozen, and waits on with its period's end as one. A `set_cpu` that gives a
throttled domain time again wakes the same threads.

**The TLA+ model.** `kernel/radix/tla/Hold.tla` models threads in a child
and a parent domain, one more the child may make, a freezer for each domain
and, with `Throttles`, quota exhaustion, the period's end, and `set_cpu`
giving a throttled domain time again. A thread is unborn, registered, in
user mode, in the kernel, at the boundary, waiting, woken (at the park's
look), parking (at its wait's condition), parked, rechecking or dead; a
parked thread waits with a deadline or with none. `FrozenStill` (a freeze
reported done means no thread under it is in user mode) and `ParkedIsHeld`
are invariants; `FreezeEnds`, `NoneLeftParked` and `StopEnds` are
properties. Fairness is weak on every thread step, interrupt delivery and
the period's end, and strong on `Report`, which the freezer's 1 ms poll
gives.

| Configuration | Threads | Throttles | Distinct states |
| --- | --- | --- | --- |
| `Hold.cfg` (`ob test tla`) | `a` in the child, `c` unborn | no | 34,728 |
| `HoldThrottle.cfg` (`ob test tla`) | `a` in the child, `b` in the parent | yes | 334,716 |
| `HoldDeep.cfg` (by hand, when the model changes) | `a` in the child, `b` in the parent, `c` unborn | yes | 48,046,796 |

`HoldDeep.cfg`'s invariants hold in all of its 48,046,796 states; the check
of its properties over them takes more memory and hours than a run by hand
has had, and has not been run to its end.

Each rule of the code is needed. Taking one out breaks the model:

| Rule taken out | Broken | Trace |
| --- | --- | --- |
| The look at the domains again after clearing HELD | `FrozenStill` | 19 states: a freeze marks between the check and the clear |
| The check of a new thread once it is in the registry | `FrozenStill` | 12 states: the walk misses a thread being made |
| The interrupt of a running thread when it is marked | `FreezeEnds` | 5 states: a thread spinning in user mode is never stopped |
| A thaw that wakes no parked thread a frozen domain above holds (it wakes every one) | `FreezeEnds` | 24 states: a child frozen and thawed in a loop starves the parent's report |
| A thaw that wakes a thread a throttle still holds (it wakes only those nothing holds) | `ParkedIsHeld` (`HoldThrottle.cfg`) | 12 states: a thread parks while frozen, its parent throttled; the thaw leaves it asleep, and the parent's next period does not end a wait with no deadline |

## CPU sets and memory nodes

A domain may name the CPUs and memory nodes its threads use
(`set_cpus`, ADR 0942). Each domain's own set narrows the one above it,
down the chain from the root (`CpuSet::narrow`: its CPUs among its parent's,
or all of the parent's if it has none of them), and a thread runs on the CPUs
it asked for (`sched_setaffinity`) among those, or on all of them if it
asked for none of them (`sched::place`). A change places the domain's
threads again (`sched::place_within`). A thread of a domain whose nodes are
not all nodes takes its user pages with `NodePolicy::Within`. The pages it
already has move later, on the `migrate` thread, a batch of 512 at a time;
only private anonymous pages move. Nothing places a domain's threads again
when a CPU goes offline, since none does yet.

## The out-of-memory policy

When the frame allocator cannot satisfy an allocation of up to 2³ pages
that may sleep, even after the heap has handed back its caches, it calls
the policy (`oom.rs`; `Frames::set_oom`). The policy runs on the thread
that asked:

1. If it may not sleep, or it is being stopped itself, the allocation
   fails.
2. It takes the policy mutex. If another thread stopped a domain while
   this one waited, it returns to retry the allocation.
3. It chooses the domain to stop: the lowest class below `system` (apps,
   then services), then the most memory charged, with the domains below
   it, skipping domains being stopped and those without threads of their
   own (such as `services`, whose threads are all in its children, which
   are chosen one at a time). If there is none, it logs an error and the
   allocation fails.
4. It marks that domain and every domain below it as stopping, asks
   their threads to stop (`request_stop`) and wakes them, logs a warning
   naming the domain, its class, its usage and its thread count, and
   queues a restart if the domain has a supervisor.
5. If the asking thread is in that domain, its allocation fails at once,
   so it can unwind. Otherwise it waits up to a second for the domain's
   threads to exit (`wait_until_or_timeout` on the domain's key, which
   the last thread's exit wakes), then the allocator retries.

The `supervisor` thread waits for queued restarts, waits up to five
seconds for each domain to empty, clears the stopping marks and calls the
domain's supervisor function. Spark takes this over for the services it
runs in Phase 9, when it starts supervising them.

Stopping is cooperative: kernel threads check `should_stop` in their
loops, the wake gets them out of whatever they wait for, and timed sleeps
return early once it is set. User threads stop at their next entry into
the kernel or return from an interrupt, which needs no cooperation from
them, and since Phase 6 their process ends with them.

## Why the scheduler is correct

This is the semi-formal argument the roadmap asks for. Each step names
the check that backs it (see *Verification*).

**1. A thread runs on at most one CPU at a time.** A CPU executes on a
thread's stack only between taking its `on_cpu` word (0 to 1 by
compare-and-swap) and clearing it, and the switch touches no stack
between clearing the outgoing word and taking the incoming one. So two
CPUs on one stack would both have taken the same word without either
clearing it, which the compare-and-swap excludes. *(TLA+:
`OneStackUser` and `StackUserHoldsContext`; the `fpu` self-test, where a
thread on two CPUs at once would corrupt its registers.)*

**2. Switches cannot deadlock.** No lock is held across a switch. The
only waiting inside one is for the incoming `on_cpu` word, which the
holder clears in the first part of its own switch, before it waits for
anything. So of two CPUs switching towards each other's threads, each
lets go of its outgoing context before waiting, and both proceed. A
thread picked while another CPU switches away from it is waited for only
as long as that switch's first half. *(TLA+: the liveness property
`AllFinish` under weak fairness of the switch steps.)*

**3. The queues are consistent.** A blocked thread is on no run queue; a
ready one is on exactly one, or in one CPU's inbox, or held by the waker
that hands it over; a CPU's current thread is on its own queue.
Every change of a thread's state happens under its lock together with the
run-queue change that matches it (`reschedule`, `enqueue_ready`), or the
waker keeps the thread until it is in the inbox, which the CPU empties
into its queue under the thread's lock; the
balancer moves only threads that are not current, and a thread that may
no longer stay on its CPU is moved under its own lock after the switch.
*(TLA+: `QueuesConsistent`; the queues' `check()` audits in the host
tests and the `sched-fair` self-test.)*

**4. No wake-up is lost.** Suppose thread `t` waits for condition `C`
under key `k`, and a waker makes `C` true and calls `wake_all(k)`. The
waiter checks `C` and queues itself under the table's lock; the waker
takes the same lock after making `C` true. Either the waiter's check
comes after the waker's change, and it sees `C` and does not block, or it
comes before, and `t` is in the table when the waker takes the lock and
is woken. That wake sets `wake_pending` before taking `t`'s lock, and
`block` swaps the flag under `t`'s lock: if the wake's lock section comes
first, `t` is not blocked yet, so the flag stays set and `block` returns;
if `block`'s comes first, `t` is blocked and the wake makes it ready. In
both orders `t` ends up ready, and back in its loop it re-checks `C`.
*(TLA+: `WakeOnTheWay`, an invariant saying every blocked thread whose
condition holds is still in the table or in the waker's hands, and
`AllFinish`. The model fails both when `block` ignores the flag and when
the wake does not set it.)*

**5. The fair queue always has a pick.** For a non-empty queue let `m`
be the entity with the smallest `v`, so `v₀ = v_m` after `rebase`. Then
`(v_m − v₀) · W = 0 ≤ Σ w (v − v₀) = S`, since every term is a positive
weight times a non-negative difference. So `m` is eligible and `pick`
returns some entity. The arithmetic is exact: differences fit `i64`
because lags are clamped and slices are short, and their products with
`W` fit `i128`. *(Host tests: `the_queue_stays_consistent`, a property
test that runs random enqueues, dequeues, charges and reweights and
asserts after every step that the books are exact and some entity is
eligible, now with yields among the steps. The product of symbolic
64-bit values is beyond Kani in reasonable time, so this step is algebra
plus tests; see ADR 0030.)*

**6. Fair threads get their share.** Stoica and Abdel-Wahab show that
under EEVDF, for entities that stay runnable, every entity's lag stays
within a bound set by the slices in the queue (the largest request);
clamping the lag on leaving (`lag_limit`) keeps it bounded across sleeps.
So over any interval an entity's service differs from its weighted share
by a bounded number of slices. Domain weights only change the weights
the queue sees, and reweighting keeps `V` and each lag, so the bound
holds through changes too. *(Host tests: `service_follows_the_weights`,
a property test over random nice levels with an 8-slice tolerance, and
`reweighting_keeps_the_average`; the `sched-fair` self-test measures
shares on real hardware or QEMU within 20 %.)*

**7. The most urgent real-time thread runs.** `RtQueue::pick` returns
the highest priority queued, first come among equals *(Kani:
`real_time_picks_the_most_urgent_first_comer`; host test
`picks_follow_priority_then_arrival`)*, and real-time threads are picked
before fair ones. A wake-up that makes a more urgent thread ready asks
the target CPU to switch and kicks it, and the switch happens as
soon as that CPU's preemption count is 0; spin-locked sections are short
and bounded, so the delay is bounded too. A sleeping real-time thread's
timer fires on time because the timer is re-armed for the earliest
deadline. *(The `sched-rt` self-test: wake-ups preempt by priority in
every round, and a timer wake on a busy CPU is late by under 1 ms in the
median and 3 ms at the 90th percentile.)*

**8. Priority inversion is bounded.** Let `H` wait for a mutex owned by
`L` while `M` has a priority between theirs. Under the table's lock `H`
lends its priority to `L` and to every owner along the chain `L` waits
on (up to 16), so while `H` waits, `L` and each owner on the chain run at
least at `H`'s priority, above `M`, and `M` cannot preempt them. When `L`
lets go, the mutex goes straight to the most urgent waiter, `H` (or one
more urgent), with no window for another thread to take it: a waiter
that is real-time always gets a handoff, never a let-go that a spinner
could win. `H` therefore waits only for the critical sections along the
chain, as if `M` did not exist. (While `H` spins before queuing it lends
nothing, but it spins only while `L` runs; once `M` preempts `L`, `H`
queues and lends.) Loans are recomputed from the waiters actually queued
at each handoff and each priority change, so they never outlive their
reason. *(The `sched-pi` self-test, with one mutex and with a chain of
two; Kani `real_time_picks_the_most_urgent_first_comer` for the boosted
pick; host test `boosting_moves_an_entry_up`.)*

**8a. No fair mutex waiter starves.** A let-go wakes the oldest fair
waiter, which keeps its place when it queues again; each time a running
thread takes the mutex first, that waiter counts a loss, and after 4 it
gets a handoff. So a fair waiter waits for the waiters ahead of it, for
at most 4 critical sections of other threads each time it is woken, and
for real-time waiters, which come first by design. *(TLA+
`Mutex.tla`: `BoundedLosses`, `EveryRoundEnds`; the `sched-mutex`
self-test.)*

**9. Balancing settles.** A pull needs `(f − 1) · t_c ≥ (t + 1) · f_c`
for source load `f` on `f_c` CPUs and destination load `t` on `t_c`. The
reverse pull right after would need `(t + 1 − 1) · f_c ≥ (f − 1 + 1) ·
t_c`, that is `t · f_c ≥ f · t_c`; but the first inequality gives `f ·
t_c ≥ t · f_c + f_c + t_c > t · f_c`. So no pull is ever undone by the
next one. Moreover each pull strictly lowers `Φ = Σ_groups load² /
cpus`: its change is `(1 − 2f) / f_c + (2t + 1) / t_c`, and from the
condition `(2t + 1) / t_c < 2 (t + 1) / t_c ≤ 2 (f − 1) / f_c < (2f −
1) / f_c`. `Φ` is a non-negative quantity on a finite set of values, so
without new arrivals balancing stops after finitely many pulls.
*(Host tests: `pulling_never_reverses_the_imbalance`, exhaustive for loads
up to 48 and groups up to 12 CPUs, and the property test
`pulling_evens_without_reversing`; the `sched-balance` self-test spreads
eight threads from one CPU to 2/2/2/2 over two nodes.)*

**10. The topology levels nest.** Placement and balancing assume each
level's span contains the one below. A package that spans nodes would
break that, so `span(Package)` is "same package and same node", which is
a subset of "same node". *(Host test: `levels_grow_outwards`, including a
package split across nodes.)*

**11. RCU readers are safe.** Let a reader begin a read section before a
grace period `G` starts. It holds the preemption count above 0 until it
ends, so its CPU cannot switch, idle, or count a tick as quiescent until
then; `G` waits for that CPU, so `G` ends after the reader. `synchronize`
waits for a grace period that starts after it was called, so every reader
that could have seen the old pointer has finished before the writer
frees it, and a deferred call waits for the same grace period. `G` does
not wait for a CPU that rests when `G` starts. Such a CPU is in no read
section then: it wrote that it rests with interrupts masked, in the idle
loop, and from then until its halt it takes only the grace periods' own
lock (it wakes no one while it rests). A read section it begins later,
in an interrupt handler, begins after it wrote that it rests no longer
and passed a full barrier; the writer took its item away and passed a
full barrier before `G` read that the CPU rests (`rcu::request`). The
barriers and the two sequentially consistent accesses of the flag are
in one order: `G`'s read saw the CPU rest, so it comes before the write
that ended the rest, so the writer's barrier comes before the reader's,
and the reader's loads see the item taken away. A CPU about to rest
that `G` did not see rest writes the flag and then reads whether a grace
period runs, while `G` writes that it runs and then reads the flag, all
sequentially consistent: since `G` did not see the flag, the CPU sees
`G`, and passes its quiescent state before it halts. *(The `rcu`
self-test: readers on three CPUs never see an object freed too early
over 100 replacements, nor over 1,000 freed by deferred calls.)*

**12. The lock checker finds every cycle it has seen.** The graph has an
edge for every pair of classes taken nested in one context. A deadlock
between locks needs a cycle of such nestings among the threads involved;
each nesting was taken at least once to be possible, so the checker has
seen all its edges by the time the last one is taken, and it checks for
a cycle at every new edge. It reports orders that can deadlock whether or
not they ever race. It cannot see orders that no run has exercised.
*(The `lockdep` self-test seeds an AB-BA deadlock between spin locks,
one between mutexes, and a mutex under a spin lock, each half on its own
thread, and checks each is reported; the host tests of `radix-lockdep`
drive the checker directly.)*

**13. The out-of-memory policy never stops the system and never
panics.** `choose` skips `system` domains, and `stop` acts only on the
chosen domain and those below it, whose classes are no more protected
(`system` cannot sit below `app` or `service`). If nothing can be
chosen, the allocation fails and its caller handles the error; the
policy has no panic path. Every stop is logged. It terminates: one
thread runs it at a time, a stopped domain is skipped by later choices,
the wait is bounded by a second, and a thread being stopped returns at
once. *(The `oom` self-test: an app is stopped before a service, a
service is stopped only once no app is left and is restarted by its
supervisor, no `system` thread is asked to stop, and the memory comes
back.)*

## Verification

| Check | What it establishes | Where |
| --- | --- | --- |
| TLA+ `Scheduler.tla` | Steps 1 to 4: one CPU per stack, no deadlocked switch, consistent queues, no lost wake-up, every wait ends | `ob test tla` |
| Kani `nice_levels_are_a_quarter_apart` | Each nice level weighs 1.25 times the next, within rounding; weights fall strictly | `ob test kani` |
| Kani `cpu_sets_insert_and_remove_one_cpu` | Inserting or removing a CPU changes exactly that CPU | `ob test kani` |
| Kani `real_time_picks_the_most_urgent_first_comer` | Step 7: the real-time pick | `ob test kani` |
| Property `the_queue_stays_consistent` | Step 5: exact books, always an eligible entity | `ob test unit` |
| Property `service_follows_the_weights` | Step 6: service within 8 slices of the weighted share | `ob test unit` |
| Property `picks_follow_priority_then_arrival` | Step 7 for queues of up to 40 | `ob test unit` |
| Exhaustive `pulling_never_reverses_the_imbalance`, property `pulling_evens_without_reversing` | Step 9 | `ob test unit` |
| Property `placement_respects_affinity` | A woken thread goes only to a CPU it may use | `ob test unit` |
| Host tests of `radix-lockdep` | Step 12: cycles, recursion, interrupt safety, sleeping in atomic context | `ob test unit` |
| Host tests of `handon` | The guess of which threads wait once they have handed on: what it starts from, how fast it learns and unlearns, that threads' counts stay apart | `ob test unit` |
| TLA+ `Hold.tla` | A freeze reported done means no thread under it runs in user mode; a parked thread is marked held; a freeze ends; a thread nothing holds does not stay parked; a stop ends | `ob test tla` |
| Boot tests `fpu`, `sched-fair`, `sched-rt`, `sched-pi`, `sched-balance`, `sched-hand-on`, `lockdep`, `rcu`, `oom` | Each step on 4 CPUs, under QEMU with KVM in CI | `ob test boot` |

**The TLA+ model.** `kernel/sched/tla/Scheduler.tla` models threads
that each wait for a condition several times, a waker that makes the
conditions true and calls `wake_all`, and CPUs that preempt to any
queued thread, pull any queued thread that is not current to another
CPU, and switch in two steps (let go of the outgoing context, then take
the incoming one). The mapping to the code:

| Model | Code |
| --- | --- |
| `Check`, `After` | `wait_until`'s two sections under the table's lock |
| `Block` | `reschedule(Block)`: the `wake_pending` swap, then dequeue and pick, under the thread's and the queue's lock |
| `Signal`, `Take`, `NextWaiter` | making the condition true, then `wake_all` taking the table and its waiters |
| `Pend`, `Wake` | `wake`: setting `wake_pending`, then the section under the thread's lock |
| `Preempt` | `reschedule(Preempt)` from a tick, a kick or an idle CPU finding work |
| `Release`, `Acquire` | the two halves of the context switch around `on_cpu` |
| `Pull` | `balance` and `enqueue_ready` moving a queued thread |
| `Wake` then `Hand` | `wake` for an idle CPU: ready under the thread's lock, then `hand_over` |
| `Wake` into an inbox | `wake` handing over to an idle CPU under the thread's lock (`hand_over_to_idle`) |
| `Drain` | `take_handed` queuing a thread from the inbox, here or where its affinity allows |

Each action is atomic in the model because the code it stands for runs
under the lock that serializes it with every action it races: the
table's lock for `Check`, `After` and `Take`; a thread's lock for `Block`
and `Wake`. The model leaves out what has no bearing on these
properties: which thread a CPU picks (any queued one may be), weights,
priorities and timers. `Scheduler.cfg` checks the invariants with three
threads, two CPUs and two waits each under symmetry (about 8.3 million
distinct states, two minutes on 4 CPUs); `SchedulerLiveness.cfg` checks
`AllFinish` as well with two threads, without symmetry (about 250,000
states). A CPU may empty its inbox at any moment in the model; that the
inbox's request brings a switch soon is `IdleWake`'s to check. The
fairness assumptions are those of a working scheduler: a thread that
keeps being able to run its code, or keeps being pickable, eventually
does, a started switch or wake finishes, and a CPU empties its inbox.
Seeding a bug breaks the right property: letting `block` ignore `wake_pending`, or the
waker skip setting it, breaks `WakeOnTheWay`; letting a CPU take a
context without waiting breaks `OneStackUser`; letting the balancer move
a running thread breaks `QueuesConsistent`, and so does letting a CPU
take a thread from its inbox without queuing it; and without fairness in
picking, `AllFinish` fails.

## Troubleshooting

- **Work that takes one mutex in many threads runs far slower than in
  one.** Read `/processes/stat` before and after: `mutex_contended`
  counts the times a thread found a mutex taken, `mutex_waits` the
  sleeps, and `mutex_handoffs` and `mutex_wakes` the two ways of letting
  go. Contention with few sleeps means waiters spin and the lock is
  merely busy; a sleep or more per operation means threads queue, and
  every critical section may wait for a wake-up. `ob bench --scaling`
  prints these per open and close.
- **A real-time thread waits long for a mutex.** Its owner should run
  with the waiter's priority: `kdb`'s scheduler report shows boosts and
  handoffs. A chain longer than 16 owners lends no further. The
  `sched-pi` boot test covers the lending, `sched-mutex` the handoffs.
- **A thread sleeps for ever on a mutex nobody holds.** The waiters bit
  was cleared with sleepers queued, or `blocked_on` was cleared before
  the word was written: `Mutex.tla`'s `BitMeansWaiters` and
  `SleepersAreQueued` say which, and `lockdep` on the command line
  reports the lock's class and where it was taken.

## Limits

- 256 CPUs (`MAX_CPUS`), 256 resource domains at most 4 levels below
  `system`, priority chains of 16, 8 pending restarts.
- Queues are vectors scanned on every pick. That is fine for the short
  queues of Phase 4; a tree replaces the scan when queues grow long.
- Domain weights apply per CPU (see *Run queues and classes*); a domain
  with threads on fewer CPUs than another is not compensated across CPUs.
- The timing checks of `sched-rt` assume KVM or real hardware. Under TCG
  they pass on an idle machine with room to spare, but a loaded host can
  delay a virtual CPU past them.
- On cores of more than one kind, balancing counts threads alike on
  every CPU, rather than by each CPU's speed, and the hints of Intel's
  Thread Director (the hardware feedback interface's table of each core's
  performance and efficiency, and its classes of each thread's work) are
  not read: ranks come from the kind of core alone. QEMU cannot present
  cores of two kinds, so ranking is tested on the host, and the first
  run of it is on real hardware.
- MWAIT idle is used where CPUID offers it and works. QEMU does not offer
  it by default, so the boot tests exercise HLT; the first boot on real
  hardware is its first run.
- Stopping is cooperative for kernel threads. A program's thread (Phase
  5) stops on its next way back to user mode, or when a wait it is in
  ends; one running on another CPU is sent a reschedule IPI to bring it
  there (`sched::interrupt`).
