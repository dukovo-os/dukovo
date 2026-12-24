<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Servers

A server differs from a desktop in what is built around it: a small computer
that watches it (the BMC, such as Dell's iDRAC or HPE's iLO), disks in bays
behind a RAID controller, and several network ports. This chapter goes
through them in the order you meet them. [Supported
hardware](hardware.md#servers) lists what works.

## Installing through the BMC

A server in a rack needs neither a screen nor a stick:

1. Open the BMC's web page, and attach the release's ISO
   (`dukovo-<version>-x86_64.iso`) as virtual media, a CD that the server sees
   as one in a drive of its own.
2. If the disks are to be a RAID volume, make it now: in the firmware's setup
   of the controller, or on the BMC's storage page. The installer sees each
   volume as one disk, and a disk that is in none only where the controller
   passes it through.
3. Have the next start use the virtual CD, and restart the server.
4. Open the BMC's serial-over-LAN and install there ([Installing over a serial
   port](installing.md#installing-over-a-serial-port)), or use the BMC's
   picture of the screen, where it has one.
5. Detach the ISO before the server restarts, or it starts from it again.

## The first look

The web console's **Server** page has the chassis: whether it is well, its
power, its fans and temperatures, the BMC's event log and its settings. The
**Hardware** page has what is inside: each processor, a map of the memory
slots, and every device by the slot it is in. In a shell, `elevate bmc`,
`hardware processors`, `elevate hardware memory` and `hardware devices` say
the same. Look at three things on a new server:

- **Memory.** `hardware memory` says when a processor has no memory of its
  own and, on a board Dukovo knows (today the Dell PowerEdge R740), when
  channels are empty or uneven, which costs speed.
- **Slots.** `hardware devices` says when a card got fewer lanes than it can
  use, which happens in a slot that is wider than its wiring.
- **The BMC's password.** `hardware check` finds an account that still has the
  factory's (*HW-203*). Its web page is open to the network that its port is
  on, so keep that a network of its own.

## Disks and volumes

`storage raid` shows the controller with its volumes, its disks by bay and its
battery, and the **Storage** page draws them. A volume is made, renamed and
deleted while the machine runs ([RAID
controllers](web-console.md#raid-controllers), storage(8)). A new volume is a
disk like any other.

Give each volume a spare where a bay is free: `elevate storage raid spare 5`.
The controller then rebuilds onto it by itself when a disk fails.

### Replacing a failed disk

An alert names the volume and the bay ([What each alert
means](alert-meanings.md)). The volume goes on without the disk, but a RAID 1
or RAID 5 volume does not survive a second one, so do it soon:

1. `elevate storage raid blink 4` blinks the light of bay 4. Pull that disk.
   Pulling another disk of the volume can stop the volume.
2. Put in a disk of the same kind, no smaller. The controller rebuilds onto
   it by itself, and `storage raid` shows how far it is. If it does not
   start, the disk may hold another controller's volume: `elevate storage
   raid foreign` shows it, `elevate storage raid foreign clear` forgets it,
   and `elevate storage raid spare 4` has the controller use the disk.
3. The alert clears itself once the volume is whole.

### Taking out a disk that is well

A disk that no RAID controller is in front of, as an NVMe disk in a bay, is
let go of first: `elevate storage remove nvme1n1` refuses while something uses
the disk and says by what, then says that it can be taken out, and lights its
bay.
A disk that was pulled without this is gone at once, and what was not yet
written to it is lost.

## Network ports

`network ports` says of each port where it sits, whether its cable is in, how
fast it runs, and which switch and which of its ports it is plugged into,
where the switch says so (LLDP). `elevate network blink net3` blinks the light
of a port, to find it at the back of the rack. Two ports to one switch, or to
two that work as one, make [a bond](networking.md#two-cables-as-one-a-bond),
so that a cable, a card or a switch may fail.

## Hardware errors

Servers find and put right many errors that a desktop does not notice.
`hardware errors` lists them with the part they came from, and the **Logs**
page has them beside the BMC's own event log. A memory module whose corrected
errors pass its limit in a day raises an alert that names its slot: replace it
at the next occasion, as the errors it cannot correct come after those.
[Checking the hardware](hardware-check.md#hardware-errors) says more.
