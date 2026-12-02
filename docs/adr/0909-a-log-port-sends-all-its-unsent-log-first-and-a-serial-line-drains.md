<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0909. A log port sends all its unsent log first, and a serial line drains

- Status: Accepted
- Date: 2026-12-02

## Context

ADR 0908 made a log port that a program opens still send the log it had
not sent yet, before the program's output, but only the newest 4 KiB of
it, so that it went out within the half second `serial-console` waits
for the terminal to answer the size question it asks first. On a
server with 88 CPUs whose console is its BMC's Serial-over-LAN on COM2
at 115200 baud, the kernel logs more than 4 KiB between "Boot complete."
and the moment `serial-console` opens the port: in three boots in a row
the port sent 4,041 to 4,082 bytes of log before the question, and
"Boot complete." was always in the part dropped. The lab, which waits
for that line on the console, took every boot as failed.

The cap could not simply go, because nothing let `serial-console` know
when its question had left. `tcdrain` returned at once on Dukovo: the C
library only checked that the descriptor was a terminal, Linux's TCSBRK
was answered as a request to do nothing, and SET_ATTRIBUTES_DRAIN set
the settings at once, though the system call interface said it waited.
With a longer backlog, the half second would run out before the
question went, and the terminal's late answer would be typed at the
sign-in.

## Decision

- **An opened log port is sent all the log it had not sent before the
  opening, as far as the kernel's 64 KiB ring still holds it**, before
  the program's output. A port that stalls still owes nothing, and
  COM1, which sends the log as it is written, is unchanged.
- **A serial line drains**: a terminal's DRAIN request, which
  `tcdrain` and Linux's TCSBRK now make, and SET_ATTRIBUTES_DRAIN and
  SET_ATTRIBUTES_FLUSH before they set the settings, wait until the
  terminal's output is empty and the line's driver has handed all it
  took to the port. A PC's serial port hands over a program's output
  only once the log it owed has gone, so a drain waits for that too. A
  USB serial port's driver counts a write as handed over when its
  transfer ends, and a virtio port's when the device takes it. A
  pseudo-terminal drains at once, as Linux's does: its output is the
  master's to read as soon as it is written. A signal ends the wait,
  and so does the line going away.
- **`serial-console` drains after asking the size**, and its half
  second for the answer starts then.

## Consequences

- The whole boot log, "Boot complete." among it, reaches a log port
  before the sign-in, however much the kernel logged after it, as long
  as the ring holds it.
- The sign-in on a log port behind the log comes later: a full ring
  takes under 6 seconds at 115200 baud and over a minute at 9600, as
  the boot log takes on Linux's serial consoles.
- Programs that change a serial line's settings with TCSADRAIN or
  TCSAFLUSH, as shells and password prompts do, wait for their output
  to go out first, as on Linux. On a port that takes no bytes at all
  they wait until it does, or until a signal comes.
