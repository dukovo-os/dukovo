<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1134. The lid is an input device that reports closing and opening

- Status: Accepted
- Date: 2026-12-12

## Context

The kernel finds each lid of the firmware's namespace (`PNP0C0D`, ADR
0201) and reads its `_LID` method when someone looks:
`/processes/acpi/button/lid/*/state` answers `open` or `closed`, and the
log has a line when the firmware notifies one. No program can wait for the
lid to close. The session service of the graphical session (ADR 1120) must
hear it, to lock the session and turn the screens off, and to turn them on
again when the lid opens; polling a file for it would keep a service awake
for a lid that moves a few times a day.

Input already has the shape that fits: a device that says what changed,
frames that readers wait for, and a switch kind (EV_SW, SW_LID) with
Linux's numbers, so that a program that reads Linux's input events reads
it unchanged (ADR 0706). Firmware also notifies a lid when nothing
changed, and a program that locked the screen on every notify would lock
it on an open lid.

## Decision

- **Each ACPI lid is an input device named `Lid Switch` on `BUS_HOST`,
  with the switch SW_LID**, where 1 is closed and 0 open. Its place is
  `acpi-` and the lid's name in the namespace, as `acpi-LID0`. It has no
  keys, axes or lights.
- **Its first state is read from `_LID` when the device is added.** A
  closed lid reports SW_LID as 1 at once, so that a reader that opens the
  device later finds the state in the device's switches (INPUT_BITS), and
  one that was there reads the report. An open lid reports nothing, as a
  switch is off until it goes on. A lid whose `_LID` cannot be read is
  taken to be open.
- **A notify of 0x80 reads `_LID` again and reports only a change.** The
  kernel keeps the state it last read and says nothing when the new one is
  the same. The log line (`Lid: LID0 closed`) and the file
  `/processes/acpi/button/lid/*/state` stay as they are.
- **The device is read where every input device is**, through
  `/devices/input/N`. inputd hands each device that has switches and no
  keys or axes to the session service, untied from the screen in front,
  because a lid carries nothing private and must be heard whoever has
  the screen (amended 2026-12-18: done in Phase 22a's step L2b, which
  amends ADR 0707 the same way). The session service reads the switch's
  state (INPUT_STATE) when the device is handed to it and again when its
  reports resume after a pause or a loss, and acts on a change it missed.

## Consequences

- A program reads the lid through `/devices/input/N`, and the input
  class's state in `/kernel/class/input/state` lists it with the other
  devices, as `Lid Switch`.
- Machines with no lid have no such device, and QEMU has none: the
  `acpi-power` boot test's SSDT has one, with test methods that close and
  open it (`LIDC`, `LIDO`) through the kernel's test hook, and shows that
  closing reports SW_LID and that a notify that changes nothing reports
  nothing.
- Closing the lid does nothing in the kernel itself: locking and turning
  the screens off belong to the session service, and sleeping on closing
  comes with sleep (Phase 22b). sessiond locks the session in front when
  its person's `session.lock_on_lid` is on, and turns the screens off;
  opening the lid, or a key or a click while it is closed, turns them on
  (amended 2026-12-18). The `session-laptop` boot test closes and opens
  QEMU's test lid with a person signed in.
