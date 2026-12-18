<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1138. Synaptics and Elantech touchpads are read in their own protocols on the i8042's second port

- Status: Accepted
- Date: 2026-12-18

## Context

Most laptops from about 2005 to 2016, and many cheaper ones since, have a
Synaptics or an Elantech touchpad on the PS/2 port. ADR 1133 reads the
device on the i8042's second port as a mouse, which a touchpad is until a
driver asks for more: it moves the pointer and clicks, and it reports no
finger, so the desktop's tapping, scrolling, palm rules and gestures
have nothing to work from. In its own protocol a pad reports
where each finger is, in the shape that ADR 1131 gave the hub: slots and
the counts of fingers.

A pad may also be wrongly read. Some mice answer the Elantech knock, a
pad may refuse the command that turns its protocol on, and firmware
differs from the documents in small ways. A pad that is read in a protocol
it does not keep is worse than one read as a mouse, and QEMU has no such
pad, so the path needs simulated pads to run in a boot test.

## Decision

- **The probe asks in a fixed order, after the reset of ADR 1133**: first
  whether the device is a Synaptics pad (the identify query answers three
  bytes whose middle one is 0x47), then whether it is an Elantech pad
  (the knock of Set Defaults, Disable and three Set Scaling commands
  answers 0x3C 0x03 and a third byte of 0xC8 or 0x00, and the firmware
  version passes the signature check, which refuses a mouse whose third
  byte is a sample rate), and otherwise the mouse probe of ADR 1133. The
  questions wait for each answer, so they are plain calls on a port
  (`radix_input::ps2pad::command`); the mouse probe's stages are those of
  ADR 1133.
- **A pad goes into its own protocol only where the kernel speaks it.**
  These do: Synaptics pads of major version 4 or later that have the new
  absolute packet and extended capabilities, as image sensors (two
  slots and a count of up to five fingers), profile sensors (two corners
  of a box, so two slots and INPUT_PROP_SEMI_MT, and a count of up to
  three) and pads that count fingers without placing them; and Elantech
  pads of versions 3 and 4, version 3 as a profile sensor and version 4
  with five slots, with the checksum framing of the firmware that sets
  it. These stay mice and the log says why: Synaptics pads before
  version 4, Synaptics ForcePads, Elantech versions 1 and 2, an Elantech
  version 3 pad whose sample query says its absolute mode is broken, and
  a pad that refuses a command of its protocol. A pad that fails a
  command is reset and probed again as a mouse, never left half set.
- **A pad reports as a touchpad**: BUS_I8042, place `ps2-aux`,
  INPUT_PROP_POINTER, so the hub kinds it a touchpad, with the type B
  multi-touch codes of ADR 1131 (ABS_MT_SLOT, ABS_MT_TRACKING_ID, the
  positions, ABS_MT_PRESSURE, ABS_MT_TOOL_TYPE, BTN_TOUCH, BTN_TOOL_FINGER
  to BTN_TOOL_QUINTTAP, ABS_X and ABS_Y for the first finger). A pad with
  a click under its surface is INPUT_PROP_BUTTONPAD and reports BTN_LEFT.
  Elantech's versions 3 and 4 report the left and right buttons only: bit
  2 of the first byte is always 1. A Lenovo pad whose top
  strip holds the TrackPoint's buttons is INPUT_PROP_TOPBUTTONPAD. The
  range and resolution are the pad's own, or, for a pad that gives no
  resolution, a size taken as 70 by 50 millimeters, which the log says.
  Y is turned over, since the pad counts it upward and the hub downward.
- **A TrackPoint is a device of its own.** A Synaptics pad that has a
  pass-through port, and an Elantech pad whose capabilities say it has a
  TrackPoint, add a second device named `TrackPoint`, a pointer with
  INPUT_PROP_POINTING_STICK at `ps2-aux/trackpoint`: REL_X, REL_Y and the
  three buttons. Its packets come inside the pad's (a Synaptics pad
  wraps them in packets whose W is 3; an Elantech pad's have 0x6 in the
  low nibble of byte 3). Through a Synaptics pad's pass-through port the
  kernel sends the stick Set Defaults and Enable; without that, turning
  the pad's protocol on would silence the stick. An Elantech pad's stick
  reports with the pad and is sent nothing. A move out of range, which some firmware sends,
  is dropped. On a ThinkPad whose TrackPoint buttons are wired to the
  pad, the buttons are reported on the TrackPoint's device.
- **Bytes become packets in one place** (`ps2pad::Framer`). Packets are
  six bytes. Each protocol says by its fixed bits whether the bytes so
  far can start a packet; a byte that cannot is dropped, one at a time,
  until the next packet fits. A packet whose bytes are more than half a
  second apart is dropped. 0xAA 0x00 where a packet starts (not an 0xAA
  that ends one) is a pad that reset itself, as Linux's psmouse reads it, and ten drops within a second are a stream that
  cannot be followed; each ends the stream: the fingers and buttons the
  hub holds are let go, and the driver probes the pad again from the
  start, as ADR 1133 does for a mouse. A pad that comes back as it was
  keeps its device numbers, and the log says so (`the ... came back as it
  was`). A pad lost more than eight times within a minute is read as a
  mouse from then on, as its own protocol may be what fails; a mouse
  lost that often is left alone.
- **The pad is set back to mouse mode at shutdown and restart**: a
  Synaptics pad's reporting off and its mode byte 0, an Elantech pad reset,
  so that firmware and the next system find it as they expect. Sleep and
  wake wait for Phase 22b.
- **`i8042.touchpad=mouse` skips the questions.** Every device on the
  port is read as a mouse, for a pad that misbehaves in its own protocol.
  The log says so once.
- **The simulated pads are in every build, and a hook that is off unless
  asked puts one behind the port.** `radix_input::ps2pad::sim` answers
  byte by byte as the documents say, for a Synaptics image sensor with a
  TrackPoint, a profile sensor, a pad that refuses absolute mode, an
  Elantech version 4 pad with and without checksums, an Elantech version
  3 pad, a mouse that answers the Elantech knock, and a plain mouse, each
  with streams of packets (two fingers, three, a click, the stick, a
  reset in the middle). The kernel started with `selftest=ps2-pad` has
  the root's file `/kernel/test/ps2-pad`, as `selftest=acpi-method` has
  its own (ADR 1134): writing a kind's name puts that simulated pad
  behind the second port and probes it; `play NAME` makes it send a
  stream; `device` gives the port back to the device that is there. Each
  write ends once the thread that reads the port has done it. The file
  exists only with the setting, which Secure Boot refuses, so a normal
  boot has no way to put a simulated device on the port.
- **The pure parts are host-tested** in `kernel/lib/input/src/ps2pad/`:
  every constant with its source named beside it, the questions and the
  init sequences against the simulated pads (including a RESEND, a pad
  that refuses absolute mode and a reset in the middle of a stream), the
  framing and resynchronization, the fingers each protocol reports, and
  the TrackPoint's packets. The driver
  (`kernel/radix/src/input/ps2mouse.rs`) owns the port. The boot test
  `input-ps2-pads` runs the path through the real controller.
- **`hardware inputs` counts a touchpad's fingers as the larger of its
  slots and what its highest BTN_TOOL_ key counts**, since a profile
  sensor has two slots and counts three or more, and describes a device
  with INPUT_PROP_POINTING_STICK as a pointing stick.

## Alternatives

- **Read every pad as a mouse.** It is what ADR 1133 does, and it is
  right for the machines whose pads this decision leaves alone. It leaves
  out every finger: no tap, no two-finger scroll, no palm rule, and a
  clickpad's click areas could not be told from the buttons of a mouse.
- **Take the protocols from Linux's `psmouse`, `synaptics.c` and
  `elantech.c`.** They are the reference for what hardware does, and
  their findings are kept where the public documents are silent (the
  Lenovo top-strip IDs, the Fujitsu framing list, the firmware faults),
  each with its source beside the constant. The code is not copied: the
  numbers are facts of the hardware, and the shapes here are the hub's.
- **Take the touchpad's quirks from libinput's database.** They are for a
  compositor's rules (palms, thumbs, edges, which windowd has of its own) and for devices of many buses. The kernel's questions are
  the pad's identity and its protocol, which that database does not hold.
- **A test build with the simulated pads compiled in.** The hook then
  could not be tried on the image that ships, and the boot test would run
  a kernel that differs from the one it is meant to cover. The pads are
  small, and the file is behind a setting, as the ACPI test hook is.
- **Leave a pad that fails a command half set.** A device on the port
  must be left in one state the kernel knows: a pad whose protocol fails
  is reset and read as a mouse, and the log says which command failed.

## Consequences

- A laptop with a Synaptics or Elantech pad of the kinds above lists a
  touchpad and, where it has one, a TrackPoint in `hardware inputs`,
  and the desktop reads the fingers as it reads a Precision Touchpad's.
- ALPS pads, Elantech versions 1 and 2, Synaptics pads before version 4
  and ForcePads, the multi-finger protocols of Focaltech, Cypress, BYD and
  Sentelic, and the SMBus paths of newer Synaptics and Elan pads work as
  mice. Each is a row of `docs/deferred.md`, with setting a pad back to
  mouse mode and enabling it after sleep (Phase 22b).
- The real pads may differ from the documents, which is why the stream is
  checked byte by byte, dropped and probed again, and why a pad that
  misbehaves can be made a mouse with `i8042.touchpad=mouse`.
- QEMU's mouse is still read as a mouse by `input-ps2`, which answers
  neither touchpad question as a pad would; `input-ps2-pads` swaps it for
  each simulated pad in turn, reads each stream through
  `hardware inputs --record`, and gives the port back at the end.
