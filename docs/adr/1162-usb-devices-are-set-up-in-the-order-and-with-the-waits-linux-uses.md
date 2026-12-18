<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1162. USB devices are set up in the order and with the waits Linux uses

- Status: Accepted
- Date: 2026-12-18

## Context

An xHCI controller's thread set a device up the shortest way the USB
2.0 specification allows: its port reset, the 10 ms of reset recovery
(TRSTRCY), Address Device, which sends SET_ADDRESS, then at once the
first eight bytes of its device descriptor. A device that failed was
tried once more and then left alone.

On a Dell PowerEdge R740, the iDRAC 9's virtual keyboard sits on a
high-speed port behind the server's own hubs. Linux sets it up; Dukovo
failed both tries with a USB transaction error, so no key typed at the
iDRAC's console reached the system. The log did not say which request
went unanswered.

Linux, after years of devices that keep to the specification loosely
(drivers/usb/core/hub.c, `hub_port_init`), gives a device 50 ms after
its port's reset, and 10 ms after SET_ADDRESS where the specification
asks 2. It begins a USB 2 device the way Windows does: 64 bytes of the
descriptor at the default address (with an xHCI controller, a slot set
up with Address Device's Block Set Address Request), the port reset
again, then SET_ADDRESS. It tries four times, this order for the first
two and the shorter one for the last two, with a pause between.

## Decision

- **The same waits**: 50 ms after a port's reset, on every controller,
  and 10 ms after SET_ADDRESS on xHCI.
- **The same order on xHCI**: a low-, full- or high-speed device is read
  first at the default address (a packet's worth: 64 bytes at high
  speed, 8 below), its port is reset again, and it is given its address
  (`radix_xhci::Addressing::Later` and `Device::give_address`). Its
  speed must not change across the second reset. A SuperSpeed device
  takes no request at the default address and is addressed first, as on
  Linux.
- **Four tries**, the first two in that order and the last two address
  first, 100 ms apart, each with a port reset.
- **Each failed try is logged**, at info, with the step it failed at
  (its port's reset, its slot, its address, the start of its
  descriptor, the second reset, reading what it is, or configuring it);
  the last is the warning that the device is left alone.

## Alternatives

- **Only the longer waits.** They may be all the keyboard needs, but
  Linux's order is the one it is known to work with, for the cost of
  one more reset per device.
- **Linux's power cycle of a hub's port halfway through the tries.** It
  needs hubs that switch their ports' power one by one, and no device
  seen so far has needed it.
- **The same order on USB 2 and 1.1 controllers (EHCI, OHCI, UHCI).**
  They get the longer recovery; their own order waits for a device that
  needs it.

## Consequences

- Each USB 2 device takes about 100 ms longer to set up, mostly the
  second reset and its recovery; the controller's thread sets its
  devices up one at a time, so a machine with many waits longer for the
  last.
- A device that cannot be set up is given up on after four tries, in
  under a second.
- The log says which step a device failed at, on every try.
