<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1161. Lab images keep the sign-in off the serial ports

- Status: Accepted
- Date: 2026-12-18

## Context

The lab reads a machine's serial console as its log: tests wait there
for lines the system writes as it updates, restarts or signs someone
in, and the lab learns from consoled's line where the screen's cells
are, to read the screen. While a program has a serial port open, the
kernel log stays off it (ADR 0908), so that it does not draw over the
program.

The lab's small machines name no console port, so `serial-console`
keeps no console and their log never stops. A server's firmware names
its BMC's Serial-over-LAN port in its ACPI table SPCR, as a Dell
iDRAC9 names COM2, and `serial-console` keeps a sign-in there (ADR
0481). In the 72-hour soak of 1.0.0-alpha.1, the R740's console went
silent about 8 seconds into every boot, at the sign-in's "Name:", until
the lab powered the machine off: 21 tests that waited for a later line
stalled, nearly every update test among them. The lab never saw
consoled's line either, so it read the screen with the kernel's cells
instead of consoled's, and 17 screen tests read nothing but noise.

## Decision

- **A lab image turns `serial-console` off**, through an override file
  beside the one that turns sshd on, outside the system's slot that a
  release is made from. The lab signs in over SSH, and no lab test
  signs in on a serial port.
- The firmware's console port stays what it is: the kernel names it,
  runs it at the firmware's speed and sends its log there, and the
  boot menu shows on it.

## Alternatives

- **The lab reads the log over the network once the serial console goes
  quiet.** Every lab image sends netlog to the lab PC, but merging two
  copies of the same lines in order, with the network down at the start
  and end of each boot, is error-prone, and a `serial` step's "after the
  last text found" loses its meaning.
- **`spcr=off` on lab images.** The port would stop being the firmware's
  console, so the lab would no longer test how Dukovo treats it, and the
  boot menu would leave it.
- **The kernel keeps logging to an open port.** It would draw over the
  sign-in that a person at the server's console uses.

## Consequences

- A server's serial console in the lab carries the whole log, as a
  small machine's does, and the lab reads its screen with consoled's
  cells.
- No lab run covers `serial-console` on a server's firmware console
  port. The boot test `serial-firmware` covers it under QEMU, with an
  SPCR table naming COM2.
- `hardware/serial-port` finds the service turned off, and skips a
  machine whose firmware names a console port, where `serial-console`
  run by hand would keep a sign-in there.
