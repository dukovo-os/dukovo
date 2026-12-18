<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1160. The kernel log waits with interrupts on and keeps the start of the boot

- Status: Accepted
- Date: 2026-12-15

## Context

The kernel log writes each record to its consoles under its lock, and a
CPU took that lock with its interrupts masked, waiting for it as long as
it took. The serial consoles run at 115,200 baud: a line of 80
characters takes 7 ms on each port, and a machine may log to two.
When a compiler's 80 threads ended at once on an 88-CPU machine,
each logged the line saying where it stopped; the CPUs queued for the
lock for over 2 seconds with their interrupts masked, a CPU did not
answer a TLB shootdown in time, and the kernel panicked.

The log kept its newest 512 records in a static ring. A large machine
logs more than that before its boot is complete, and its services log
more after, so by the time `dmesg` ran the start of the boot was gone:
the firmware, the CPU's flaws, the disks found. Tests that read the
boot back from `dmesg` failed on every machine after a long run.

## Decision

- **A CPU waits for the log with its interrupts on.** It masks them and
  tries the lock; if another CPU holds it, it restores them and spins
  until the lock looks free, then tries again. A caller that had masked
  them already, and every CPU after a panic, takes the lock as before.
- **A thread's stop is logged at the debug level**, below the consoles'
  level unless *loglevel* says otherwise: the ring and the crash log
  keep the line, and the serial ports are not held up by a process's
  threads ending together.
- **The ring is sized to the machine.** The kernel starts with the static
  ring of 512 records and, once its heap is up, moves the log to a ring
  of a byte for every 2,048 of usable memory, rounded up to a power of
  two, from 512 KiB to 4 MiB, the largest block the heap gives: about
  2,200 records on a machine of 1 GiB and 18,000 on one of more than
  4 GiB.
- **The first quarter of the ring keeps the first records of the boot**
  for good; the rest keeps the newest, reused oldest first. A reader of
  `/devices/kmsg` that reaches the records lost between them is told so
  once, with *gone* (EPIPE), as for any record lost, and reads on from
  the oldest of the newest.
- **A console that comes up late is given the last 512 records kept**,
  as many as before, not the whole ring.

## Alternatives

- **Fewer lines when threads stop**, by a limit on how many a second.
  It hides this burst and leaves the next: any code that logs from many
  CPUs at once would hold their interrupts off the same way.
- **A console thread that writes the lines later**, out of the loggers'
  way. A panic must still write its lines itself, at once, and the
  serial port would hold the thread as it held the lock; the waits now
  end with interrupts on, which is what the shootdown needs.
- **A larger static ring.** Every machine would pay for the largest,
  in the kernel's memory from the first instruction, and a long run
  would still push the boot out.
- **Only the newest records, in a larger ring.** The start of the boot
  is what people and tests look for first, and the newest records push
  it out however large the ring is.

## Consequences

- Records logged between the start of the boot and the newest are lost
  once the ring has gone round; `dmesg` shows the boot, then the newest,
  and logd counts the lost ones in a record of its own as it did.
- A thread's stop no longer shows on the serial console at the default
  *loglevel*; `dmesg` and *log*(1) show it, as the crash log keeps it.
- A CPU that logs from code that masked interrupts itself still waits
  with them masked; such code logs rarely, and its waits are the
  caller's to bound.
