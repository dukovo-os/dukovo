<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0821. The kernel counts its devices' changes in a file a service waits on

- Status: Accepted
- Date: 2026-11-28

## Context

Three services keep up with devices that come and go. volumed mounts a
volume that is plugged in and unmounts what is gone (ADR 0163), audiod
points the default sound output at a headset that is plugged in (ADR
0320), and brailled starts BRLTTY for a braille display (ADR 0326).
Each found its devices by looking: volumed listed `/kernel/block` and
read each drive's counts every second, audiod listed `/devices/audio`
every two, brailled listed `/kernel/bus/usb/devices` every two. The
kernel said nothing when a device came or went. On a machine where
nothing is plugged in for days, each look found what the one before it
found (ADR 0820 has what such wakes cost).

Linux tells udev of each device over a netlink socket, with what the
device is, and udev's rules and the programs that listen to it act on
the message.

## Decision

- **The kernel counts every change to the devices it shows, in one
  number**, and shows it in `/kernel/device_changes`, which every
  service's view holds. Counted are a file of `/devices` that comes or
  goes (a disk, a partition, a terminal), a medium that goes into a
  drive or comes out and a drive's eject button (ADRs 0430 and 0432), a
  USB device that is plugged in or unplugged and what the kernel says
  of one, a sound output that comes or goes, and a filesystem that is
  mounted or unmounted. Each is counted once what changed is in place.
- **The file is readable while its count is not the one this open of
  it read last.** A read gives the count as a line, and nothing when
  the count is the one it gave before, so `cat` prints it and ends.
  `poll` waits for the next change.
- **A service notes the count, looks, and waits.** A change at any
  moment after the note ends the wait, so none is missed whenever it
  comes, and the look is the one the service made on its timer: the
  count says that something changed and never what.
- **volumed looks once the devices have stayed as they are for half a
  second**, and after five seconds at most. The kernel shows a disk
  when it has read its size and the disk's partitions when it has read
  their table; a look between the two would take the disk for one with
  no partitions, and then its partitions for ones made by partitioning
  it, which volumed leaves unmounted (ADR 0301).
- **A mount is a change because volumed's rule needs it.** A volume on
  a drive whose medium has gone is the old medium's if it was mounted
  when volumed last looked (ADR 0430). volumed looked every second, so
  it had seen a volume that floppy(1) or a person mounted; now the
  mount itself has it look.
- **A service on a kernel without the file looks every two seconds**,
  as before, and says so in its log once.

## Alternatives

- **A message for each change, as Linux's uevents.** A message says
  what changed, and a listener need not look. It needs a queue for
  each listener, a rule for the one that overflows, and a format that
  every kind of device fits; and the services here keep their state by
  looking, so that a missed message could not leave them wrong. A
  count cannot overflow, and a listener that slept through a hundred
  changes looks once.
- **A count for each kind of device.** A sound output would not wake
  volumed. The changes are rare, each look is a few files of `/kernel`
  read, and one file is one more descriptor in a service's `poll`.
- **Watches on the directories** (`/devices`, `/kernel/block`). The
  file watches come with the containers' work and are not in this
  branch; a medium that changes in a drive changes no directory; and
  the kernel's own trees would each have to say when they change, which
  is this count made once for each tree.
- **A read that waits for the next change.** A service that waits for
  its signals too (ADR 0820) would need a thread for the read.
- **The kernel shows a disk and its partitions at once.** volumed would
  need no wait for them. The partitions are read by the disk's driver
  after the disk is there to read from, in every driver, and a
  BitLocker volume unlocked on one comes later still.

## Consequences

- volumed, audiod and brailled do nothing while no device comes or
  goes and nothing is mounted.
- A volume is mounted half a second after its disk and partitions are
  there, where it took up to a second; a headset is the default output
  as soon as the kernel shows it, where it took up to two.
- Every wait on the file ends at every change: a service wakes for a
  change that is not of its devices, looks, and waits again.
- The kernel's code that adds or removes something a service looks at
  calls `device_changes::changed()` once it is in place. A new kind of
  device that a service follows is one more call.
