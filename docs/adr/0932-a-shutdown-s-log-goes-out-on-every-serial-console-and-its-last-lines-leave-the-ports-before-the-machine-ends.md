<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0932. A shutdown's log goes out on every serial console, and its last lines leave the ports before the machine ends

- Status: Accepted
- Date: 2026-12-06

## Context

While a program has a serial port open, the kernel log stays off it,
so that it does not draw over the program (ADRs 0318 and 0480). When
the last program closes the port, the log goes out on it again from
its newest byte, and what was logged meanwhile is skipped. A port
behind the log still sends what it owed from before the opening first
(ADRs 0908 and 0909).

A machine whose firmware names a serial console in its SPCR table gets
a sign-in from `serial-console` on that port (ADR 0481), as a server's
BMC Serial-over-LAN console does. The sign-in holds the port until the
end, so a shutdown on such a machine showed nothing on its console:
Spark's "spark: shutting down to restart" line and the services
stopping were logged while the port was open, and skipped when the
sign-in let go of it during the shutdown. On a server with 88 CPUs
whose console is its BMC's Serial-over-LAN on COM2, the lab, which
reads the console for Spark's line to know that a restart has begun,
took every restart as failed. Linux's serial consoles show a shutdown
whatever holds the line: the kernel's console writes to the port
regardless of the getty on it.

The kernel's last line also never reached a port other than COM1. The
serial thread sends to those ports at their own pace, and the kernel
flushed them before "Power: restarting" was logged, then reset the
machine. Even a flush returned once each port had taken its last
bytes into its transmit FIFO, not once they had left the port, so a
reset could drop up to a FIFO's worth. Linux's 8250 console waits at
the end of each write until both the FIFO and the shift register are
empty (`serial8250_console_write`, `UART_LSR_BOTH_EMPTY`).

## Decision

- **Spark says when a shutdown begins.** Version 5 of the power
  interface adds `begin_shutdown`, which Spark calls on the power
  capability right before it logs "spark: shutting down to ...", before
  it stops the first service. It cannot be undone, and a failure does
  not stop the shutdown: only what the consoles show depends on it.
- **From then on the kernel log goes out on every serial port that
  carries it**, also one a program has open, as on Linux. COM1 is
  written as the log is, and the other ports take the log up from that
  moment, after the log they owed from before the opening if they
  still owe some. Closing a port then no longer skips what it has not
  sent, and `kdb` keeps its place. The kernel does the same when it
  ends the machine itself, as when nothing listens for the power
  button or a machine that overheated or whose UPS runs low is still
  on after its grace time.
- **The last lines leave every port before the machine ends.** The
  kernel flushes the log ports after it logs that it powers the
  machine off, restarts or halts it, and a flush waits until each
  port's transmitter is empty, the shift register included (the line
  status register's TEMT bit), as Linux's 8250 console does. A port
  that takes nothing for 100 ms is skipped, as before.

## Consequences

- A serial console with a sign-in on it shows a shutdown from Spark's
  first line to the kernel's last, as on Linux, and the lab can read a
  restart's start on a BMC's console.
- The log may draw over what a program shows on the line during the
  shutdown. The sessions on it are ending, so nothing is lost that
  Linux would keep.
- A flush at the end of a shutdown waits for the last bytes to leave,
  under 2 ms for a 16550's 16-byte FIFO at 115200 baud and under 20 ms
  at 9600.
- When ACPI cannot power the machine off and the architecture's own
  way is tried, the line that way logs is not flushed, as the
  architecture's code has no reach to the serial thread's ports; the
  kernel's next line, that it halts the machine instead, is.
