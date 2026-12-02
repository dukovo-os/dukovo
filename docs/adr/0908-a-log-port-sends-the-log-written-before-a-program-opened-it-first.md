<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0908. A log port sends the log written before a program opened it first

- Status: Accepted; all the backlog the ring holds, not its newest 4 KiB, with the program's drain waiting for it, since [0909](0909-a-log-port-sends-all-its-unsent-log-first-and-a-serial-line-drains.md)
- Date: 2026-12-01

## Context

The kernel sends its log to COM1 as it is written, and to every other
log port (COM2 to COM4, cards on PCI, AMT's Serial-over-LAN) from a ring,
at the port's own pace (ADR 0480). While a program has a port open, the
log stays off it, as it would draw over the program's screen, and when
the last program closes it the log comes back from its newest line.

What a port had not sent yet when a program opened it was dropped. On a
small machine the log is sent before `serial-console` opens the port. On
a server whose console is its BMC's Serial-over-LAN on COM2, at 115200
baud, the kernel's lines for 88 CPUs outrun the port at boot, and
`serial-console` opened it mid-line: the end of the boot log, "Boot
complete." among it, never reached the line. Someone watching the
server's serial console lost those lines, and the lab, which waits for
"Boot complete." on the console, took every boot as failed.

## Decision

- **As a program opens a log port, the log written up to then that the
  port has not sent still goes out, before the program's output**: the
  port is sent the log up to where it ended at the opening, and the
  terminal's output waits until that is gone. Nothing written after the
  opening reaches the port, as before.
- **At most the newest 4 KiB of it**, from the first line that starts in
  them, as a port back from a stall picks up at the last screenful.
  4 KiB go out in 0.36 s at 115200 baud, inside the half second
  `serial-console` waits for a terminal to answer the size query it
  sends first, so that the answer does not arrive late as typing.
- **A stalled port holds no program up**: once a port has taken nothing
  for 100 ms it owes nothing, and the program's output goes to it as
  before.
- **COM1 is unchanged**: its log is never behind, as it is written to
  the port as it is logged.

## Consequences

- The boot log ends on every log port with its last lines before the
  sign-in, on a server as on a small machine.
- The first output of a program that opens a log port can wait up to the
  time the backlog takes: 0.36 s at 115200 baud, longer at a slower
  speed.
- A backlog longer than 4 KiB still loses its older part on that port;
  `log` and `dmesg` keep all of it.
