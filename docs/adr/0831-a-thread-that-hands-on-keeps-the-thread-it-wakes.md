<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0831. A thread that hands on keeps the thread it wakes

- Status: Accepted
- Date: 2026-11-28

## Context

A woken thread goes to an idle CPU, the one it ran on last if that one
is idle, and the idle CPU is told to run it (ADR 0556). That is right
when its waker goes on working: the two run side by side. It is wrong
when the waker has handed its work on and waits for the answer. The
idle CPU is interrupted and brought out of its sleep for a thread that
could have had the waker's CPU a few microseconds later, with its
caches warm, and the answer brings the waker's CPU out of its sleep in
turn. Under a hypervisor each such turn is an exit to the host and a
virtual CPU woken, about 21 µs of the host's time on a Ryzen 9 9900X3D
(ADR 0815); on a machine of its own it is the way out of an idle state.

A frame of the desktop is a ring of such turns. The desktop asks the
display card's thread for its next beat and waits; the card's thread
tells the desktop that the frame shows and waits for the next beat; the
desktop tells the window's program and waits; the program draws, sends
its next frame and waits; the desktop answers once more and all three
sleep until the next beat. Each of them waits within 10 to 20 µs of
waking the next. The frame cost 512 and 576 µs of the host's processor
time in two runs on that machine, where labwc's on Linux cost 397 and
430 (`ob bench --desktop`), and halted a CPU 8.1 to 8.3 times, labwc's
7.4 times.

The kernel already knew two wakers that wait: an IPC call's caller,
which waits by construction and whose server runs on its CPU
(`wake_sync`), and a driver's thread that says it waits for its next
event (`lazily_handing_on`, ADR 0710). Nothing says what a socket's
writer does next, or a program that asks the card's thread for a beat:
most often they wait, and sometimes they go on, as a program that
writes a file's worth into a socket or one that draws its next frame
while the last one shows.

With every wake-up of the ring kept on its waker's CPU by a switch made
for measuring, the frame cost 427 and 428 µs. Kept in part, it cost
more than not at all: with only the sockets' wake-ups kept, 621 and
623 µs, and ADR 0815 found the same of the card's thread alone. The
threads then chase each other from CPU to CPU, since the one wake-up
that is not kept moves a thread away and the kept ones follow it.

## Decision

- **A wake-up can say that its waker hands on and may wait**
  (`sched::maybe_handing_on`). A write to a Unix socket says so, and so
  does a display holder's ask of the card's thread for a beat
  (`CardRun::wake_for`). The card's thread, which waits for its next
  beat once it has told the holders of this one, says that it waits
  (`lazily_handing_on`).
- **Each CPU guesses which of those wakers wait**
  (`radix_sched::HandOn`): 32 counts of two bits in one word, a
  thread's found by a hash of its address. A thread's count goes up
  when it waits within a grace of 100 µs of handing on and down when it
  goes on. From a count of 2 it keeps the thread it wakes: a thread is
  seen waiting twice before it keeps anything, and one hand-on that
  goes on does not end the keeping of a thread that has always waited.
- **A kept thread is queued on its waker's CPU**, where it would have
  been handed to an idle one, with no interrupt to any CPU. It runs
  when its waker waits.
- **A wrong guess costs the kept thread the grace.** The CPU's timer is
  armed for the end of the grace. If it finds the waker still running,
  the kept thread goes to an idle CPU it may use, which is told to run
  it (`balance::send_on`), and the waker's count goes down; two such
  wake-ups in a row and the thread keeps nothing until it has waited
  again. If the waker waits first, the switch to the next thread puts
  the timer back to what else is due (`Timer::put_off_deadline`), so
  the grace interrupts nobody.
- **A waker keeps nothing** while its CPU runs anything besides it,
  when the woken thread may not run on that CPU or is real-time, and,
  where a processor's cores differ, on a core that is not of the
  fastest (ADR 0740).
- **A pipe's writer says nothing.** The stages of a pipeline go on
  side by side, and a pipe of its own has a reader that does not
  answer.
- **`/processes/stat` counts** the threads kept (`kept`) and those the
  timer gave to another CPU (`let_go`).

## Alternatives

- **Every such wake-up keeps its thread, with no guess.** It is what
  the measuring switch did, and what the 427 µs above cost. A writer
  that goes on would hold the thread it woke back until its own slice
  ended or the tick offered the thread to an idle CPU, up to 10 ms,
  at every write.
- **The guess without the grace.** A wrong guess would cost the same
  10 ms, once or twice at each change of a thread's ways: a program
  that has answered a hundred requests and then starts a long piece
  of work would start its reader that late.
- **The grace without the guess.** Every wake-up by a thread that goes
  on would arrive 100 µs late, and each would arm the timer.
- **The guess in the thread's record.** A thread would then keep at
  once on a CPU it has just moved to. The record has no room left in
  the lines a wake-up touches, and it is written from other CPUs; the
  CPU's word is in a line that CPU owns. Two threads that take turns
  across two CPUs come to share one within about six turns.
- **A system call by which a program says that it waits**, or a flag
  of `send`. Linux has one for seccomp's notifications
  (`SECCOMP_USER_NOTIF_FD_SYNC_WAKE_UP`). Wayland's library and every
  other port that talks over a socket would have to be changed to use
  it.
- **Linux's rule for a socket's wake-up.** Linux marks it as one whose
  waker sleeps soon (`WF_SYNC`) and still gives the woken thread to an
  idle CPU that shares the waker's cache when there is one
  (`select_idle_sibling`). labwc's frame halts a CPU 7.3 times, the
  desktop's 4.1 times with this rule.
- **No poll before an idle CPU halts**, so that a halt costs less of
  the host's time. Measured: 553 and 601 µs without the keeping, 437
  and 458 with it. The poll stays (ADR 0813).
- **The grace's timer armed less often.** Arming it and putting it
  back are two writes to the timer for each thread kept, each an exit
  to the host under a hypervisor: a frame makes 17 where it made 10.5.
  Not armed for a waker whose count is at its top, a frame makes 9.2,
  and such a waker's first hand-on that goes on holds its thread back
  as the guess without the grace would. Put back only when the CPU
  goes idle, a frame makes 13.6, and the timer interrupts a thread
  the grace was not for. Three runs of each did not tell the three
  apart by the frame's time (437 to 539 µs as decided, 340 to 472 and
  447 to 494), since runs of one build differ by 100 µs. The decision
  keeps the bound for every thread kept and no state besides.

## Consequences

- A frame of the desktop costs 432, 437 and 448 µs of the host's
  processor time in three runs, beside labwc's 475, 471 and 481 in the
  same runs: 0.91 to 0.93 times (the machine ran about 15% slower in
  that hour than for the times above). A frame halts a CPU 4.1 times
  where it halted 8.4, and labwc's 7.3. Of its wake-ups, 4.97 a frame
  keep their thread; 0.08 threads a frame change CPUs, and 0.57
  interrupts a frame go from one CPU to another where 4.6 went. The
  idle poll spins for 2 µs a frame where it spun for 82 (ADR 0813). A
  resize costs 0.84 to 0.93 times labwc's.
- Measured once more in one hour, without the build that counts, a
  frame costs 399 µs where the tree before cost 532, beside labwc's
  472 and 434: 0.84 times, from 1.23, each the fastest of three runs.
  A resize costs 944 µs from 1,095 (0.89 times labwc's, from 1.05), a
  window moved 203 µs from 253, and a key from its driver to the
  program 54 µs from 58; the key that 99 in 100 beat takes 86 µs
  where it took 82.
- The benchmark gate's rows beside Linux are as they were on that
  machine: a round trip on two CPUs takes 0.05 to 0.07 times Linux's
  time and halts no CPU, and the three rows over Linux's there are
  over by as much without this rule (`docs/deferred.md`).
- Two programs that answer each other over a socket share one CPU, as
  a program and its IPC server do. When both have work of their own
  between the answers, the first hand-on that is not followed by a
  wait within 100 µs counts against the keeping.
- A thread that shares its count with another, one chance in 32 for
  two threads that hand on from the same CPU, is guessed with it: at
  worst a thread is kept back for the grace, or a thread that waits is
  not kept.
- A thread kept on a CPU whose waker is preempted, or that an idle CPU
  pulls first, runs as any queued thread does; the guess learns
  nothing from that hand-on.
- The boot test `sched-hand-on` has two threads take turns, then one
  of them go on, then both wait again, and checks the keeping, the
  letting go and the learning (dukovo-boot-tests(7)). The guess has
  host tests.
- Left for later (`docs/deferred.md`): the keyboards' thread repeats
  a held key as any wake-up, so the key's reader runs on another CPU
  30 times a second; and a display holder's ask for a beat still runs
  the card's thread, which only notes the time and sleeps.
