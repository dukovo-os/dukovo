<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1136. The kernel counts the changes of the batteries and adapters and reads the batteries on a timer

- Status: Accepted
- Date: 2026-12-12

## Context

A battery's state (`_BST`) is read when one of its files is read, at most
once a second (ADR 0201). A battery's notify only marks it to be read
again, and an adapter's notify only logs, so nothing in the kernel reads
a battery that no one asks about, and no program can wait for a supply to
change. A program that shows the charge, warns when it is low or says that
the charger was pulled would read the files every second for ever.

Much firmware notifies only the adapter when the charger is pulled, and
leaves the battery's own notify for later or for never. And the charge of
a battery that charges or discharges moves between its notifies, a
percent at a time.

The kernel already has a file for this kind of wait: `/kernel/device_changes`
(ADR 0821) gives a count that moves when a device changes, and a read
waits until it moves past what that description last read.

## Decision

- **A new file, `/kernel/supply_changes`, is made from the code of
  `/kernel/device_changes`**: a read returns the count of changes as a
  line, and returns nothing while the count is the one that description
  last read; `poll` finds the file readable while a read would give a
  line. Everyone may read it. It has a count of its own, so that a disk
  that comes and goes does not wake a program that watches the battery.
- **The count moves when an adapter goes online or offline, when a
  battery's status or whole percent changes, when a battery comes or
  goes, and when a UPS (ADR 0741) comes, goes, or changes its status or
  whole percent.** The first read of an adapter or a battery is not a
  change: the count is of what happened after the kernel knew. A read that
  finds the same status and percent counts nothing, so a notify that
  changes nothing moves nothing.
- **The kernel reads `_BST` again when the firmware notifies a battery,
  and when it notifies an adapter**: it then reads `_PSR` and every
  battery, a second or not since they were last read.
- **A timer reads the batteries again only while one is charging or
  discharging**: every 60 s, and every 20 s while its charge is under 10
  percent, when a person has little time. No timer runs while every
  battery is full, not charging or absent, since only the mains moves it
  and the adapter's notify says so; an adapter's notify arms the timer
  again by reading the batteries. The thread that waits for the timer
  sleeps without one, and wakes on a notify.
- **What counts, and when the next read is due, is decided in a host-tested
  library** (`radix_uacpi::supply`), given what each read said. The reads
  themselves are in `acpi::devices`, never under a lock.

## Consequences

- A service reads `/kernel/supply_changes`, reads the supplies in
  `/kernel/class/power_supply`, and polls the file: a change made at any
  moment after the read leaves the file readable. sessiond does so
  through the `supplies` library, which `hardware power` and `battery`
  share (amended 2026-12-18, Phase 22a's step L2b): the charge shows in
  the corner of the sign-in, lock and secure screens and on the first
  line of the desktop's list of windows; plugging the charger in or
  pulling it shows the on-screen level; and the person is warned once at
  10 percent and once, urgently, at 5, until the battery charges again.
  While a battery charges or discharges sessiond also reads it every
  minute, so that the time left follows the power drawn.
- A machine at rest with a full battery on the mains has no timer and no
  wake-up for the battery. One that runs on its battery wakes the thread
  every minute, which reads the embedded controller on a laptop: a few
  milliseconds.
- A battery whose percent moves between two timer reads is seen at the
  next one: a program shows the charge as of at most a minute ago, and a
  discharge fast enough to move it a lot in 20 seconds is the case that the
  faster timer under 10 percent is for.
- The `acpi-power` boot test's SSDT has the adapter pulled and plugged
  in by test methods (`ACON`, `ACOF`) through the kernel's test hook: the
  count moves by two (the adapter, and the battery that charges when the
  adapter is plugged in), and by none for a notify that changes nothing.
