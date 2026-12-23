<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0673. SATA disks come and go, and a disk's bay has one set of files

- Status: Accepted
- Date: 2026-12-22

## Context

ADR 0670 lets the disks behind a RAID controller come and go, and ADR 0672
those in PCIe slots. A SATA disk on a port of an AHCI controller was found
at boot only. The port tells when its link changes, and AHCI is made for
disks that are plugged in while the machine runs.

Before a disk is pulled, a person must know two things: that nothing uses
it, and which bay it is in. The second is what the light at the bay is for.
Each kind of bay has another way to its light: Native PCIe Enclosure
Management (NPEM; PCIe 6.0, 6.28) or the attention light of a PCIe slot,
the enclosure messages of an AHCI controller (AHCI 1.3.1, section 12), and
the firmware of a RAID controller.

## Decision

- **A SATA port is watched for as long as the machine runs.** Its interrupt
  tells of a link that changed, and the thread `ahci-ports` sees to it. A
  link that is down has a second to come up again. A disk that is back is
  asked who it is before anything is sent to it: the same serial number
  and size goes on, with the requests that waited; another is another disk. A
  disk that is gone fails its requests, leaves `/devices` and gives its
  letter back (ADR 0163).
- **A disk is let go of only when nobody uses it.** A mount, swap, a Btrfs
  that has it and an unlocked BitLocker volume are uses; a program that has
  it open is not. Its cache is flushed, it
  is told to stand by, so that its heads are parked before the power goes,
  and its port is stopped. A port that was let go of is not looked at again
  until its link changes or someone asks (`/kernel/bus/pci/rescan`), so the
  disk does not come back while it waits to be pulled.
- **Each disk that has a bay has the same files**, whatever the bay is:
  `/kernel/block/<disk>/bay` says the slot or port, the controller, whose
  light the bay has, whether it is on, and whether the disk can be let go
  of; `locate` turns the light on and off; `remove` lets the disk go. A
  write to `remove` fails with EBUSY while the disk is used. Root writes
  them.
- **The kernel finds the light**: NPEM's, of the port above the disk or of
  the disk itself, else the slot's attention light, else the port's of an
  AHCI controller that takes LED messages. A program asks for the light of
  a disk and need not know which it is.
- **The light stays on until it is turned off**, or the disk leaves its bay.
  A light that goes out by itself does so while a person walks to the
  machine.
- **`storage` and the web console have one set of words for all of them**:
  `storage blink`, `storage remove` and `storage rescan`, and **Blink bay
  light**, **Take out** and **Look for disks** on the Storage page. For a
  volume behind a RAID controller, blinking lights the bays of all its
  disks, through ADR 0670's file.

## Consequences

- A disk of a mirror is replaced on any controller in the same steps: find
  it by its light, let it go, pull it, put another in.
- A port with nothing on it keeps its interrupt on. It costs nothing while
  nothing changes, and it keeps such a port from the deepest link power
  state.
- An optical drive that is pulled out stays listed, not working, until the
  machine restarts.
- QEMU's SATA disks cannot be unplugged while it runs, and it has neither
  NPEM nor LED messages. `storage remove` and `storage rescan` of a SATA
  disk are in the boot test `disk-hotplug`; the ports' link changes and the
  messages are tested against a model of the controller, and on the lab's
  machines.
- The lights of a backplane behind a plain SAS controller are SES's, and
  come with that controller's driver.

## Alternatives considered

- **Linux's way: write to a SCSI host's `scan` file and a disk's `delete`.**
  Linux deletes a disk that is mounted if it is asked to, and the names say
  how Linux is built. Dukovo's files say what a person wants done.
- **`ledctl`**, which finds each controller's light from userspace. It
  writes the registers of a device that a driver runs (ADR 0157).
- **A light that turns itself off after five minutes.** It saves a person
  from turning it off, and costs one who looked for the bay the walk back.
