<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1180. The machine sleeps to idle, with its programs stopped and its devices at rest

- Status: Accepted
- Date: 2026-12-22

## Context

A laptop is closed and opened many times a day, and must use little
while it is closed and be there at once when it opens. ACPI offers two
ways. In S3 the firmware turns off everything but the memory, and gives
the machine back with its devices as after power-on: every driver sets
its device up again, and nothing shows until a graphics driver has lit
the screen. In suspend to idle nothing is turned off. The system stops
what it runs, and every CPU and device rests as deeply as it can by
itself, which on laptops sold with Modern Standby lets the whole chipset
rest.

Until there are graphics drivers, the screen is the one the firmware set
up at the start (ADR 0705). After S3 it would stay black, on the
reference laptop too.

## Decision

- **Every machine sleeps to idle.** The method `sleep` of the power
  capability (`abi/power.ridl`, version 6) puts it to sleep and returns
  once it is awake, with why it woke, how long it slept and for how much
  of that its clock stood (ADR 1181). Nothing about it asks for
  hardware support, so servers and virtual machines sleep too.
- **The programs are stopped first,** where they are, with what stops a
  resource domain (ADR 0941). A domain's server (ADR 0953) is left, as it
  has nothing to do once its clients stop. A
  program that does not stop in ten seconds calls the sleep off, as a
  machine that seems asleep and is not empties its battery in a bag.
- **Then the devices rest,** without losing power: the backlight, the
  sound outputs, the receive side of the network cards, the platters of
  disks, the touchpads and the hardware watchdog. Each keeps its state,
  so that waking is the same steps in reverse and takes a moment.
  Connections stay open for as long as their other ends allow.
- **The firmware hears of it last,** through the low-power idle device's
  `_DSM` when it has one, and through the `_SST` indicator. The boot
  option `sleep.firmware=off` leaves both out, for a machine whose
  firmware does this wrong.
- **Six reasons wake it:** the time it was asked to sleep until, the
  power button, the lid opening, a key or a mouse button, a low battery,
  and a machine that must turn off, for its heat, its UPS or its host.
  Any other interrupt is handled and the machine sleeps on. A press that
  woke it is given to no program. Built-in keyboards and pads do not
  count while the lid is closed, as it presses on them.
- **A battery is looked at every ten minutes** and at each of its own
  reports, if the caller gave a charge that is low.

## Alternatives

- **S3 now.** It uses less, and on the machines this system runs on
  today it ends with a dark screen. It comes with the graphics drivers
  (docs/deferred.md), for machines whose firmware still offers it: many
  sold since 2020 do not.
- **Leaving programs running** and turning only the screen off. A single
  page or player that wakes often keeps the CPUs from resting, and the
  battery lasts hours instead of days.
- **Powering devices down** (D3) one by one. Each driver then needs to set
  its device up again, which is most of the work of S3, and how much it
  saves is not known before it is measured on the reference laptop.

## Consequences

- A sleeping machine uses more than in S3. The battery test of the
  laptop measures it.
- Drivers need no code to come back from sleep. One whose device keeps
  interrupting shows in the log: the line at waking says how long the
  machine slept and for how much of it the clock stood.
- The boot test `power-sleep` holds the reasons, the clocks and the
  devices to this, in a virtual machine with a lid, a battery and a
  power button of its own.
