<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0939. A machine whose end hangs says where each thread waits, and ends all the same

- Status: Accepted
- Date: 2026-12-24

## Context

Once Spark has stopped every service it asks the kernel to power the
machine off, restart it or halt it. The kernel then writes the
filesystems back, flushes the disks, stops the USB controllers and tells
the firmware, all in Spark's thread, and nothing watched that thread. A
step that never ended left the machine on for good, with a screen or a
serial port that said "syncing the filesystems", unless it had a hardware
watchdog, which cuts it off after ten minutes and says nothing of why.

Thirteen boot tests met this between 2026-11-09 and 2026-12-24, and each
passed when it was run again. The harness writes where each CPU is when a
test fails with its machine still on: every CPU was halted with nothing to
run, so some thread waited for a wake-up that did not come. Nothing told
which thread, or for what. Some of the thirteen stopped before the kernel
was asked at all, between two services that Spark stopped, and other boot
tests have hung in the same silence far from a shutdown.

systemd gives up on the last sync once the count of unwritten pages has
not fallen for 30 seconds (`sync_with_progress`). Linux's hung task
detector logs the stack of a thread that has been blocked for two minutes,
and an NMI nothing claims, as a server's NMI button sends, can have it
panic for a crash dump (`unknown_nmi_panic`).

## Decision

- **The kernel's `power` thread watches the end of the machine**, from
  when Spark asks for it. The end comes on while disks finish reads and
  writes, or a step of it is done: the filesystems written back, a disk
  flushed, a storage controller shut down. If it has not for 90 seconds,
  the thread takes it to hang. That is longer than any one step takes that
  goes well, and longer than the 30 seconds after which a disk's
  unanswered request has its controller reset.
- **It then logs where every thread waits**: each thread's state and the
  functions down its stack, then every CPU's run queue, and last the
  thread that ends the machine, as the next boot's log shows only the last
  lines of one that hung. The stack of a thread that is not running is
  walked from the registers its last switch saved, as a panic report walks
  a stopped CPU's.
- **It ends the machine without the steps left**: it powers it off,
  restarts or halts it as was asked. If the firmware's own preparation to
  power off is what hangs, it is not asked again. A restart ended so is
  not marked as one in the crash log, so the next boot's log has these
  lines.
- **An NMI that nothing expects has the same logged at any time**, on a
  machine that goes on. An NMI's handler can take no lock, so it sends its
  CPU an ordinary interrupt, which wakes the `power` thread. The thread
  answers one NMI a minute, as failing hardware may send them without end.
- **The boot tests use both.** One whose machine had to be ended so fails,
  though it went off, and shows the whole report. When any test fails with
  its machine still on, the harness writes where each CPU is, with its
  interrupt controller's state (whether its timer runs, which interrupts it
  has yet to take), and then sends an NMI; the answer is in the test's
  serial log, and in the failure itself if the machine should have been
  off.

## Consequences

- A machine that is told to go off goes off, within about 90 seconds of
  the moment it stops making headway. What a filesystem had not written by
  then is lost as in a power cut; Btrfs keeps what its last commit had, at
  most 30 seconds old.
- A disk that answers nothing holds the machine for 90 seconds, where the
  disk queue would have gone on trying each request five times, 30 seconds
  each.
- The next hang in a boot test shows the thread that waits and what for.
- If the timers of every CPU were dead, the `power` thread would not look.
  The machine then stays on until its watchdog, but an NMI still has it
  say where each thread waits.
- The `stuck-end` boot test keeps the list of disks locked for good, sends
  an NMI, and checks both reports and that the machine goes off.
