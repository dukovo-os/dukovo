<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0947. A machine whose end hangs says where each thread waits, and ends all the same

- Status: Accepted
- Date: 2026-12-24

## Context

Once Spark has stopped every service it asks the kernel to power the
machine off, restart it or halt it. The kernel then writes the filesystems
back, flushes the disks, stops the USB controllers and tells the firmware,
all in Spark's thread, and nothing watched that thread. A step that never
ended left the machine on for good, with a screen or a serial port that
said "syncing the filesystems", unless it had a hardware watchdog, which
cuts it off after ten minutes and says nothing of why.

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
  when Spark asks for it, and looks at it once a second at most. The end
  comes on whenever a disk hands back a request, whatever the request
  was, a flush too, or a step is done: the filesystems written back, the
  disks shut down, the other devices quieted.
- **After 90 looks in a row without that, it logs where every thread
  waits**, once, and again before it ends the machine: each thread's
  state and the functions down its stack, then every CPU's run queue,
  and last the thread that ends the machine, as the next boot's log
  shows only the last lines of one that hung. The stack of a thread that
  is not running is walked from the registers its last switch saved, as
  a panic report walks a stopped CPU's. This changes nothing on the
  machine.
- **It ends the machine without the steps left only when that loses
  nothing.** That is so in two cases. Either the filesystems are written
  back and the disks shut down, and what comes no further is a device or
  the firmware after that. Or, for 90 looks in a row, nothing has been
  at work that the end could wait for: no disk had a request in hand,
  the thread that ends the machine never ran, and the others ran less
  than half the time, all CPUs added up, and no CPU had left a thread
  that was ready alone, as a virtual CPU that its host does not run
  would. Then every thread waits for another, and nothing more would be
  written however long the machine stayed on. What was seen must still
  hold a second after the log has the report. `radix_sched::end_watch`
  decides it, and its unit tests run on the host.
- **A slow machine is left to finish.** A request that a disk has in
  hand keeps the machine on for as long as the disk's driver lets it: 30
  seconds before the controller is reset, five times over, and without
  limit on a virtual machine's disk, whose host may be slow for minutes.
  A controller that is reset counts as a request in hand, as an NVMe one
  may take two minutes to come back, but not as one handed back: a disk
  that is reset every 30 seconds and answers nothing comes no further,
  and the log says so. The command that writes out a RAID controller's
  cache counts the same, and it has three minutes, as in Linux's
  `megaraid_sas`, where it had one. Looks are counted rather than
  seconds, so a virtual machine that stood still, or a host too busy to
  run it, takes nothing from them.
- **The hardware watchdog's ten minutes count from when the end last
  came on**, not from its start, as the thread pets it then. A long
  write-back is no longer cut off by it.
- **What it ends, it ends as was asked**: it powers the machine off,
  restarts or halts it. If the firmware's own preparation to power off
  is what hangs, it is not asked again. A restart ended so is not marked
  as one in the crash log, so the next boot's log has these lines.
- **An NMI that nothing expects has the same logged at any time**, on a
  machine that goes on. An NMI's handler can take no lock, so it sends
  its CPU an ordinary interrupt, which wakes the `power` thread. The
  thread answers one NMI a minute, as failing hardware may send them
  without end.
- **The boot tests use both.** One whose machine the kernel had to end
  fails, though it went off, and shows the whole report. When any test
  fails with its machine still on, the harness writes where each CPU is,
  with its interrupt controller's state (whether its timer runs, which
  interrupts it has yet to take), and then sends an NMI; the answer is
  in the test's serial log, and in the failure itself if the machine
  should have been off.

## Consequences

- A machine that is told to go off, and hangs, goes off about 90 seconds
  later. What the filesystems had not written by then, the one whose
  write-back hangs and those after it, is lost as it would have been
  when a person cut the power; Btrfs keeps what its last commit had, at
  most 30 seconds old.
- An end that the kernel brings about itself, of a machine that is too
  hot or on a low battery and that Spark has not ended in time, is not
  watched: the `power` thread itself brings it about.
- A machine is not ended by the kernel, only told of in the log, while a
  virtual disk never answers a request or a thread computes for good. A
  hardware watchdog still ends it.
- The disk queue counts the requests it gives and gets back, on each
  CPU's own cache line: one addition more for each request started, and
  one for each batch that ends.
- The next hang in a boot test shows the thread that waits and what for.
  The first one it showed was of the kernel's own making: the power-off
  flushed a USB disk with the list of disks locked, and the thread that
  carries out the disk's requests waited for the list. The lock checker
  now sees such a wait (`radix_sync::Duty`).
- If the timers of every CPU were dead, the `power` thread would not
  look. The machine then stays on until its watchdog, but an NMI still
  has it say where each thread waits.
- The `stuck-end` boot test keeps the list of disks locked for good,
  sends an NMI, and checks both reports and that the machine goes off.
  The `slow-end` boot test holds a disk's requests back for several
  times the kernel's patience while the machine powers off, and checks
  that the kernel waits and that the last file written is whole.
