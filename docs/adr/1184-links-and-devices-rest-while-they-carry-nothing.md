<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1184. Links and devices rest while they carry nothing

- Status: Accepted
- Date: 2026-12-22

## Context

A laptop that shows a still page is idle for more than 95 percent of the
time, and what it draws then decides how long its battery lasts. The CPUs
rest by themselves (ADR 0795), but the chip they are part of only gets to
its deepest states once everything around it rests too. A PCI Express
link that stays awake, a SATA link, an NVMe drive that waits at full
power, or a USB camera nobody uses each costs a few tenths of a watt to
one watt, and keeps the chip from resting as well.

All of these can rest by themselves, and the firmware of many machines
leaves some of them awake: for the last bit of speed, or because one
device or another once did not come back.

## Decision

Four kernel settings (ADR 0476) say whether they rest. A kernel that is
told nothing leaves everything as the firmware and the makers set it; the
profiles choose otherwise (ADR 1185).

- **`pci.link_power`** is *firmware*, *performance* or *save*. *save*
  lets each PCI Express link rest in L1 if both its ends have that state
  and no endpoint below it says that it cannot wait for the way up to
  wake. It adds no L0s, which saves little and is the state most often
  built wrong. *performance* keeps every link awake. All links are left
  alone where the firmware's tables say so, and one whose driver sets it
  for its own chip is always left to the driver.
- **`sata.link_power`** is *performance* or *save*. With *save* an AHCI
  port puts its link in Partial when it has nothing to do, and a disk
  that can asks for Slumber after a while. Models known to lose data or
  their link with it are left out, as are optical drives.
- **`nvme.idle_power`** is *performance* or *save*. *save* gives each
  controller a table for its Autonomous Power State Transitions: after
  100 milliseconds of idleness it goes to a state it leaves within 15
  milliseconds, and after 2 seconds to one it leaves within 100. A
  command that comes meanwhile waits that long, once. *performance*
  gives the drive back the table its maker gave it. Models known to stop
  answering are left out, or kept from their deepest state.
- **`usb.unused`** is *on* or *suspended*. A device that no driver runs,
  such as a fingerprint reader, is suspended as soon as it is set up. One
  that charges from the port, as a phone does, is not.

A setting can be changed at any time, and each goes back to what the
kernel started with.
A disk or a card that comes while the machine runs (ADRs 0672 and 0673)
does as the settings say from its start, and a slot's link has nothing
that the firmware chose left over from the card before. A SATA port that
says disks come and go there keeps its link awake, as only such a link
tells of the next disk.

## Alternatives

- **On at every start.** A server gains little and waits longer, and a
  machine whose firmware is wrong about one of its links should start
  before anything is tried on it. As settings they belong to a profile,
  can be changed while the machine runs, and are one command to rule out
  when a disk misbehaves.
- **Suspending USB devices in use,** as Linux does for some classes.
  Every driver needs to know how to stop and resume its device, and
  keyboards that lose the first key are the best known fault of it. It is
  a row of docs/deferred.md.
- **L1's substates.** They save more on machines of the last years, and
  need the times of both ends and of the board, which the firmware knows
  and the kernel does not. What the firmware set up stays.

## Consequences

- The first read after a pause can take up to a tenth of a second longer
  with *save*. The *low-latency* and *performance* profiles keep the PCI
  Express links awake, and do not have the drives rest.
- The kernel's log says how many of the links and drives rest whenever a
  setting changes, and names each USB device that it suspends.
- `/kernel/bus/usb/devices/*/power/runtime_status` says which devices are
  suspended.
