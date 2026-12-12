<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1133. The i8042's second port is read as a PS/2 mouse when ACPI names one

- Status: Accepted
- Date: 2026-12-12

## Context

The i8042 controller has two ports. ADR 0097 reads the first, the
keyboard's, and leaves the second off: its clock and its interrupt are
disabled, and the bytes a mouse sends go nowhere. QEMU's machine always
has a PS/2 mouse on the second port, and laptops wire a touchpad there
as well, which behaves as a mouse until a driver asks it for more.

Turning the port on for every machine is wrong. Firmware of a laptop
whose touchpad is on I2C hides the pad's legacy PS/2 path by naming no
PS/2 mouse in its ACPI tables, and a controller that has no device on
the second port can still answer, or float, and give a phantom pointer.
Linux turns the port on when ACPI names a present PS/2 mouse, and this
decision follows it.

A PS/2 device is a byte stream with no framing: a command is one byte
that the device acknowledges, a reply arrives as bytes among the
packets, and a device that resets itself sends 0xAA and 0x00 in the
middle of them. The keyboard shares the controller, and the firmware's
USB legacy emulation, which answers on the same ports until the USB
drivers have taken the controllers from the firmware, would answer the
commands in the device's place.

## Decision

- **The second port and IRQ 12 come on only when ACPI names a present
  PS/2 mouse**: a `_HID` or `_CID` of PNP0F03, PNP0F0E, PNP0F12, PNP0F13,
  PNP0F19 or PNP0F1C, found through uACPI's `find_devices`, which
  skips a device whose `_STA` says it is not there. The boot setting
  `i8042.aux=on|off` overrides it. The decision is a function of the
  setting and of what ACPI names (`radix_input::ps2::aux_wanted`). The
  thread `ps2m` takes it once uACPI has loaded the namespace; with
  `aml=off` ACPI names nothing, and only `i8042.aux=on` turns the port
  on.
- **The knocks come after the firmware's USB legacy emulation is
  handed off.** `ps2m` waits until every USB controller has taken itself
  from the firmware and looked at its ports (`usb::wait_for_handoff`,
  five seconds at most), then turns the port on.
- **Commands go one byte at a time.** Each waits up to 200 ms for the
  acknowledgment, 0xFA, and 500 ms for its reply bytes; a reset waits 1 s
  and 4 s. RESEND, 0xFE, sends the byte again, at most twice; ERROR,
  0xFC, ends the command. A byte that comes before the acknowledgment
  and is none of the three is a stale byte of a stream and is dropped.
  While a command is in flight every byte is its reply: reply bytes
  never reach the decoder of packets, so a reply is never read as motion.
- **The probe** resets the device (0xFF, then 0xAA and ID 0), sets the
  sample rate to 200, 100 and 80 and reads the ID (3 is a wheel), then
  for a wheel to 200, 200 and 80 and reads it again (4 is five buttons),
  sets the resolution to 8 counts a millimeter (0xE8 0x03) and the rate
  to 100, and turns reporting on (0xF4). A reset that answers anything
  else than 0xAA and 0x00 is no mouse. The probe is a list of stages
  (`Stage`), each a run of commands, and the next stage follows from the
  last answer of the one before.
- **Packets** are three bytes, or four with a wheel. The first byte
  always has bit 3 set; a byte that lacks it where a packet starts is
  dropped, and so is a packet whose bytes are more than half a second
  apart, and the decoder starts afresh at the next byte. A device that
  reports a count past its range is read as the largest count. The
  fourth byte of a wheel mouse is the wheel as a signed byte; an
  Explorer mouse's has the wheel in its low four bits and the side and
  extra buttons in bits 4 and 5.
- **The device reports as a pointer on BUS_I8042**, named `PS/2 mouse`
  at `ps2-aux`: REL_X, REL_Y, REL_WHEEL_HI_RES and BTN_LEFT, BTN_RIGHT
  and BTN_MIDDLE, and BTN_SIDE and BTN_EXTRA for an Explorer mouse. The
  mouse counts Y upward and the hub downward, so REL_Y is the packet's Y
  turned over. The wheel counts toward the person, so REL_WHEEL_HI_RES is
  -120 times the packet's Z.
- **A device that has reset itself is probed again from the start.**
  0xAA and 0x00 where a packet starts, or after the 0xAA that ends one,
  and ten packets dropped within a second, end the stream: the buttons
  the hub holds are let go, the bytes still queued are dropped, and the
  probe runs from the reset, as at boot. A device that comes back as the
  same kind keeps its device number; another kind is a device of its own. A
  device that resets itself more than eight times is left alone.
- **The keyboard's path is unchanged.** Writes to the controller from
  the keyboard's thread and the mouse's are serialized, since a byte for
  the mouse is the command 0xD4 and then the byte, and the configuration
  byte is written from the value the driver last wrote, never read back
  once the interrupts run, as an interrupt would take the reply for a
  keyboard byte.
- **The pure parts are host-tested** in `kernel/lib/input/src/ps2.rs`:
  the packets and their resynchronization, the command layer on times
  the test gives, the probe against a simulated mouse, the decision on
  the second port, and the reset in the middle of packets. The boot test
  `input-ps2` runs the path through QEMU's own mouse.

## Alternatives

- **Probe the second port on every machine.** A laptop whose firmware
  hides its I2C touchpad's PS/2 path would give a pointer that does not
  exist. The setting `i8042.aux=on` is for the machine whose firmware
  names no mouse and has one.
- **Read the controller's output buffer from a polling thread instead
  of the interrupt.** A poll at the packet rate wakes the thread
  whether or not the mouse sends; the interrupt wakes it only for bytes.
- **Tell a reply from motion by its value.** 0xFA and 0xAA both have
  bit 3 set, as a packet's first byte does, and an ID is any byte; no
  value tells a reply from motion. Only knowing that a command is in
  flight does.

## Consequences

- QEMU's PS/2 mouse is an input device in every boot test that lists
  the input devices; `input-devices`, `inputd`, `input-follow` and
  `secure-key` count it, and QMP's relative events reach it only where no
  USB or virtio pointer is on the machine (QEMU gives them to the
  first pointer it finds that no display binds).
- The questions that ask whether the device is a Synaptics or an Elantech
  touchpad go between the reset and the knocks: they are more stages of
  the probe, and a device that is neither is reset again before the
  knocks.
- A reset that arrives in the middle of a packet is noticed when 0xAA
  lands where a packet starts or ends; where it lands inside a packet of
  four bytes, the packet is read as motion once and the device then
  stays silent until it is probed again, which the ten-drops rule does
  not reach, since nothing arrives to be dropped.
- The i8042's second port is off on a machine whose firmware names no
  PS/2 mouse. A mouse on such a machine is read after `i8042.aux=on`.
