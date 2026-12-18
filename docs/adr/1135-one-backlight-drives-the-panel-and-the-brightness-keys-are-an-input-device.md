<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1135. One backlight drives the panel, and the brightness keys are an input device

- Status: Accepted
- Date: 2026-12-12

## Context

A laptop's panel is dimmed in one of two ways. The firmware offers ACPI
video: `_BCL` lists the levels, `_BCM` sets one and `_BQC` reads it, and
its notifies 0x86, 0x87, 0x85, 0x88 and 0x89 report the brightness keys.
Or the graphics device dims it itself, on Intel's south display PCH
through a PWM whose duty is a register. Two backlights for one panel fight
over it, and on Intel firmware `_BCM` often only posts to the graphics
OpRegion's mailbox, which a graphics driver services and Dukovo has none
of, so the level it sets never reaches the panel. Windows 8 firmware also
handles the keys itself and expects the operating system to leave the
level alone.

The graphical session needs to read the brightness and set it (sessiond,
a later change) and to hear the keys. It must not wait for the firmware:
`_BCM` is AML, which on a laptop may wait on the embedded controller.

## Decision

- **One backlight at most.** Native is chosen whenever Intel's panel PWM
  is found; else ACPI video when `_BCL` lists two levels or more and
  `_BQC` moved after the first `_BCM`; else none. The other is not
  registered. The boot setting `backlight=video` or `backlight=native`
  overrides the choice, and a name the machine cannot serve gives none,
  with the reason in the log. `Backlight:` says what was chosen and why,
  in one line. The ACPI video check sets a level, reads `_BQC` and sets
  the level back, so it runs only when the choice needs it: not on a
  machine with the panel PWM.
- **The class** `/kernel/class/backlight/NAME/` is read-only as the whole
  `/kernel` tree is, and has Linux's `type` (`firmware` or `raw`),
  `max_brightness`, `brightness` (the level last set) and
  `actual_brightness` (what the hardware says; the read fails when it
  does not say).
- **The device file** `/devices/backlight/NAME` is root's and the
  display group's, mode 0660 (amended 2026-12-18: it was root's alone,
  mode 0600; the group's one member is sessiond's account, as for the
  display's control file, ADR 1120), and takes the `control` request
  BACKLIGHT_SET (`abi/backlight.ridl`) from a caller that holds it with
  the write right: root, and a service whose service file grants the
  path. The request returns at once. It
  stores the level in one word, so that a later request replaces one not
  yet written, and wakes the ACPI notify thread, which writes it after
  its round of uACPI's work. Writes are one at a time, no lock is held
  across the AML, and nothing is allocated on the way. A machine started
  with `aml=off` has no such thread; its only backlight is Intel's, whose
  write is a register, and the caller does it.
- **ACPI video** (`acpi_video0`, `firmware`). A video bus is a present
  device with `_DOD` or `_DOS`, as Linux's `acpi_is_video_device` takes
  it; its children with `_ADR` or `_BCL` are the output devices. The
  first output device with `_BCL` and `_BCM` is the panel's. Its levels
  are `_BCL`'s list after its first two entries, sorted and without
  repeats, and `brightness` is an index into them. Firmware whose `_BQC`
  answers an index rather than the level is found out once at start, as
  Linux's `acpi_video_bqc_quirk` does: the check sets the brightest level
  (the dimmest when `_BQC` already said it), reads `_BQC` and takes its
  answer for the level or for its place in `_BCL` after the first two
  entries, in the firmware's own order, as Linux counts it; one that is
  neither does not follow `_BCM`, and `actual_brightness` then reads the
  level last set, as Linux's does.
- **The brightness keys.** The output device's notifies 0x86, 0x87, 0x85,
  0x88 and 0x89 become KEY_BRIGHTNESSUP, KEY_BRIGHTNESSDOWN,
  KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO and KEY_DISPLAY_OFF, each
  pressed and let go, on the input device `Video Bus` (BUS_HOST, keys
  only). It is registered whenever a video bus exists, whichever backlight
  is chosen: Windows 8 firmware sends the keys while the native backlight
  does the dimming.
- **`_DOS`** is called on each video bus with Linux's argument: bit 2
  (the firmware leaves the level alone) on Windows 8 or later firmware,
  the output bits 0. Windows 8 or later is the firmware having asked
  `_OSI("Windows 2012")` or a later interface, which uACPI's
  `uacpi_latest_queried_vendor_interface` says once the namespace is
  initialized.
- **Intel's panel PWM** (`intel_backlight`, `raw`). On an Intel display
  controller on the first root bus whose ISA bridge is a Sunrise Point,
  Kaby Point or Cannon Point PCH's, `BLC_PWM_PCH_CTL1` (0xC8250) and
  `BLC_PWM_PCH_CTL2` (0xC8254) in the controller's BAR 0: the period is
  CTL2's high 16 bits and `max_brightness`, the duty its low 16 bits and
  `brightness`. The PWM is used only when the firmware left it on (CTL1
  bit 31 set and a nonzero period); the kernel never turns it on or
  changes its frequency, which are a graphics driver's. Only the page
  that holds the two registers is mapped. The PCH is told by the ISA
  bridge's device ID masked with 0xFF80: Sunrise Point-LP 0x9D00,
  Sunrise Point-H 0xA100, Kaby Point 0xA280, Cannon Point-LP 0x9D80 and
  Cannon Point-H 0xA300.
- **The logic that touches no hardware** is `kernel/lib/backlight`, tested
  on the host: the `_BCL` lists, what `_BQC` answers, the choice, the
  PWM registers and the PCH families.

## Consequences

- A machine whose firmware leaves the PWM on dims through it and never
  runs `_BCM`; the keys still arrive on `Video Bus`, so sessiond sees
  them on a Windows 8 laptop whose firmware dims the panel itself.
- On a machine with ACPI video alone, a boot that needs the check of
  `_BQC` makes the panel flick to the test level and back once.
- A level written while the notify thread runs a long `_BCM` waits for it;
  so do the batteries' and the lid's notifies behind it.
- Whatever changes the level behind the kernel's back (the firmware on a
  key) shows in `actual_brightness` and not in `brightness`, so the
  service that sets the level reads `actual_brightness` first.
- sessiond owns the brightness (amended 2026-12-18, Phase 22a's step
  L2b). It takes the one backlight in the class, steps it in 16 steps on
  a square curve, so that the steps look even, never below 1 percent of
  `max_brightness` for a firmware backlight and 5 percent for a raw one,
  which may turn the panel off; it trusts the level it set for a second
  before it reads `actual_brightness` again, since the kernel writes it
  later; it saves the level two seconds after the last change in
  `/system/state/sessiond/backlight` and sets it again at its first start
  after boot; and it dims the panel to 30 percent of the level 15 seconds
  before idle turns the screens off, and back on input. The brightness
  keys reach it while the graphical console is in front: windowd asks
  it for a step on the screen link, and its own screens hear the keys
  themselves; a text console's keys are consoled's. `brightness` asks
  on its socket.
- A PCH family whose controller works differently, or a machine whose
  firmware leaves the PWM off, has no native backlight and, without ACPI
  video that works, none at all; `backlight=video` or a graphics driver
  is the way out.
- The `acpi-power` boot test reads the class on QEMU's graphics device
  with a video bus whose `_BCL` lists ten entries, sets a level through the
  device file and sees the notifies 0x86 and 0x87 as brightness keys.
