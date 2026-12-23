<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0672. Cards come and go in the PCIe slots the firmware gives the kernel, and an NVMe disk runs again after a reset

- Status: Accepted
- Date: 2026-12-22

## Context

A server's NVMe bays are PCIe slots. A disk is pulled and another put in
while the server runs, and the slot tells the operating system so: its port
has registers for the card's presence, the button beside it, its power and
its lights (PCIe 6.0, 6.7). The kernel found its devices once, at boot, so
a new disk was not seen, and one that was pulled out left a driver that
read ones from registers that were gone.

ADR 0663 handles PCIe errors and left two things for later. It did not ask
the firmware for hot-plug, as nothing handled it. And a device behind a
fatal error, or behind a port that contained one (DPC), was marked failed
until the machine restarted, though its link was up again in a tenth of a
second.

Both need the same: a function whose settings are lost must get them back,
and its driver must be able to let go of it and to set it up again.

## Decision

- **`_OSC` asks for native hot-plug too.** A slot is watched where its host
  bridge gave the kernel hot-plug and its port says a card may be put in
  while the machine runs. Where the firmware keeps hot-plug, or runs it
  through ACPI, nothing changes.
- **What to do with a slot is a pure state machine**, `radix_hw::pcie::slot`,
  whose states are empty, off, starting, on, stopping and fault. It takes
  what the port says and answers with the one thing to do next. A thread,
  `pcie-hotplug`, does it, one slot at a time. A test runs every
  order of five things that happen: no order lets go of a disk that is in
  use while its card is in, and each leaves the slot at rest.
- **A slot's card is every function behind its port**, on whatever bus: a
  card with a PCIe switch on it has its disks and cards two buses further.
  All of them are asked, let go of and given up, the deepest first. A
  switch that was in a slot at boot cannot be let go of yet, so its slot
  keeps its power, and once it is pulled out the slot takes no other card
  until the machine restarts.
- **A card that is put in** is switched on, its link is waited for, and its
  functions get the addresses the firmware left the port, the port's
  largest packet, and error reporting. NVMe is the driver that takes a card
  after boot. Another card is listed without a driver. One with a bridge on
  it is refused, as it needs bus numbers that nobody kept for it.
- **A card is let go of only when nobody uses its disks**: the slot's button
  (five seconds after it is pressed, and not if it is pressed again), the
  slot's `power` file and `storage remove` all ask the same. Its disks are
  taken out of `/devices` and flushed, and then looked at again, as one may
  have been mounted meanwhile. If nothing uses any disk of the card, their
  controllers are shut down, and the slot is switched off; if something
  does, all are back in `/devices` and none is let go of. A refusal names
  the disk that is in use, or the driver that cannot let go.
- **A card that is pulled out without asking** is given up at once. Its
  disks' requests fail, and what is mounted from them is lost, as from a
  USB disk that is unplugged (ADR 0163). A link that comes back with the
  same card, by its IDs and the disk's serial number, was only down for a
  moment: the disk goes on.
- **An NVMe disk runs again after its link was reset.** The kernel keeps
  the settings of each function whose driver can do this: the command
  register, the addresses, MSI-X, device control and the error masks. After
  a containment, or a fatal error, whether the disk or the port above it
  reported it, the port's link is reset if the port has not done so, the
  settings are written back, and the driver starts the controller again.
  Requests that were on their way are sent again; reads and writes of
  blocks may be. If a driver behind the port cannot do this, the link is
  not reset, and its device stays marked failed as before.
- **The port's one interrupt** serves errors, containment and the slot. The
  handler clears what came and wakes the thread whose it is. A power fault
  is the exception: a port sets its bit again at once as long as the slot
  has power, so the bit is left set, told of once, and cleared after the
  slot was switched off, with a card that ran or without.
- **Files**, `/kernel/bus/pci/slots/<number>`: `address`, `adapter`, `power`,
  `attention` and `latch`, with Linux's names and values, and `state`,
  which Linux does not have. Writing `/kernel/bus/pci/rescan` has the
  kernel look at each slot, and at each SATA port (ADR 0673), again.

## Consequences

- An NVMe disk in a hot-plug slot is replaced without a restart, and a
  marginal link that is reset costs a pause and not the disk.
- The lists of functions and of NVMe controllers change while the machine
  runs. An interrupt handler reads its controller through RCU, which costs
  it a few instructions and no lock.
- A card whose driver cannot let go of it stays the driver's until the
  machine restarts, even once it is pulled out, and its slot takes no other
  card until then. Any driver may be taught to let go.
- The kernel does not move the windows of a port's bridge. A card that
  needs more room than the firmware left the port is refused, and the log
  says so.
- QEMU's root ports have all of a slot's parts, so the boot test
  `disk-hotplug` puts a disk in, takes it out both ways and resets its link
  under a copy. Presence that bounces, a card pulled out in the middle of a
  transfer, a power fault, and a real backplane are for the lab's tests.
  `slot-switch` has a switch with a disk in a slot from boot.

## Alternatives considered

- **ACPI hot-plug**, through `_EJ0` and notifications of the slot's object.
  Servers give the operating system native hot-plug, and the firmware's way
  hides the slot's lights and errors. QEMU offers either.
- **Asking the disk's user to let go**, as a desktop does with a USB disk.
  The kernel cannot tell who may be asked. `storage remove` and the console
  say who uses the disk, and unmounting it stays a person's choice.
- **Resetting the link after a fatal error whoever is behind it**, as Linux
  does. A device whose driver cannot set it up again loses its state, and
  one that might still have worked then surely does not.
- **Removing the disk and finding it again after a reset.** It needs no way
  to restart a controller, and loses every mount.
