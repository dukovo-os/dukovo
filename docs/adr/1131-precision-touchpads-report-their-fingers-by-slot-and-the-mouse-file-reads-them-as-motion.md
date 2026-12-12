<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1131. Precision Touchpads report their fingers by slot, and the mouse file reads them as motion

- Status: Accepted
- Date: 2026-12-12

## Context

A laptop's touchpad is a HID device over I2C (ADR 0235), and sometimes
over USB (ADR 0148). Its report descriptor has a Touch Pad application
(Digitizers 0x05) with a collection for each finger (0x22), as
Microsoft's Precision Touchpad collections describe one, and a Mouse
application beside it. It reports as that mouse until its Input Mode
feature is set to 3; the kernel never set it, so every touchpad was a
mouse with no taps, no scrolling and no gestures, and a clickpad's
right click was out of reach.

A window server that does what people expect of a touchpad needs each
finger: where it is, when it landed and lifted, whether it is a palm,
and the surface's size in millimeters. Linux gives programs that as its
type B multi-touch protocol (`multi-touch-protocol.rst`), and a program
ported from Linux reads it unchanged if the kernel speaks it too. The
hub (ADR 0706) kept one value an axis and dropped a value equal to the
last, which loses a second finger at the first finger's X, and held at
most 8 axes.

## Decision

- **One decoder for every Precision Touchpad**, `radix_hid::touchpad`,
  with host tests from descriptors written from the HID Usage Tables:
  it finds the Touch Pad application and its finger collections in the
  report descriptor (the HID layout keeps each collection's usage, kind
  and parent, each field's physical extents, unit and unit exponent,
  and the variable Feature fields), and turns reports into Linux's
  events. Its limits rise for a touchpad with its Mouse, Configuration
  and vendor collections: 128 Input fields, 512 usage ranges, 8
  applications, 64 collections, 64 Feature fields.
- **Turning it on** (`crate::hid::touchpad_on`): the vendor's blob
  (0xFF00:0xC5) is read once if there is one, as Linux does; the
  Contact Count Maximum and Button Type features are read; then Input
  Mode is set to 3 and the surface and button switches on, each report
  read, changed and sent back; a report the device will not give whole
  is sent from zeros with the field set, as Linux sends it. A touchpad
  without Input Mode, or that refuses it, stays a mouse, and the log
  says which. USB's driver does it as an interface starts, and HID over
  I2C as a device is set up, with GET_REPORT and SET_REPORT.
- **Its mouse**: the fields of the Touch Pad application are left out of
  what the device's mouse (`crate::hid::Port`) says it has, so a
  touchpad is one pointer in the list of devices, not also a tablet.
- **Shapes**: Width and Height become ABS_MT_TOUCH_MAJOR and
  ABS_MT_TOUCH_MINOR as the longer and the shorter side, and Azimuth
  becomes ABS_MT_ORIENTATION clockwise within a quarter turn either way,
  as Linux reports them.
- **Reading a frame**: in hybrid reporting the first report says how
  many fingers the frame has and which buttons are down; later reports
  say a count of 0, and their buttons are ignored, so a three-finger
  click across two reports does not let go in the middle. The frame
  ends when as many fingers as counted have come, or when a report with
  a count begins the next. Only the first `count` finger collections
  are read. Contact Identifiers are mapped to slots by lookup; a finger
  that lands gets the next tracking ID (wrapping at 65535), and one the
  frame does not report is lifted. If no report comes for 100 ms while
  fingers are down, every one is lifted, so a lost lift never leaves a
  finger that blocks taps and scrolling. Scan Time is not read: the
  count alone tells a new frame from the rest of one.
- **What it reports**: ABS_MT_SLOT, ABS_MT_TRACKING_ID, ABS_MT_POSITION_X
  and _Y, ABS_MT_TOOL_TYPE (MT_TOOL_PALM when Confidence is 0), and
  where the descriptor has them ABS_MT_PRESSURE, ABS_MT_TOUCH_MAJOR and
  _MINOR, ABS_MT_ORIENTATION; then BTN_TOUCH and BTN_TOOL_FINGER to
  BTN_TOOL_QUINTTAP for the fingers that are not palms, ABS_X and ABS_Y
  (and ABS_PRESSURE) for the one down longest, and BTN_LEFT, with
  BTN_RIGHT and BTN_MIDDLE for separate buttons. Its slots are what
  Contact Count Maximum says, else its most, else the finger
  collections, at most 10. Each position axis's resolution is in units
  a millimeter, from the physical extents, the unit (centimeters or
  inches) and its exponent. Its properties are INPUT_PROP_POINTER, and
  INPUT_PROP_BUTTONPAD when Button Type is 0 or it has one button, as
  Linux takes it.
- **The hub keeps fingers by slot**, as Linux does: each ABS_MT_* axis
  after ABS_MT_SLOT holds a value for each slot, starting with
  ABS_MT_TRACKING_ID -1. A driver's ABS_MT_SLOT chooses the slot and is
  not passed on itself; a value equal to the one its slot holds is
  dropped, and one that changes is passed on, after ABS_MT_SLOT when the
  slot is not the last one the readers read of. A frame holds 128
  events, so ten fingers are never split, and never between an
  ABS_MT_SLOT and its value. A device has up to 16 axes.
  `INPUT_AXIS(ABS_MT_SLOT)` answers the last slot passed on, and
  `INPUT_SLOTS` (0x494e0013, as Linux's EVIOCGMTSLOTS) fills one value
  a slot, so a reader that resumes after a pause learns which slots
  hold fingers; a paused reader is told every slot is empty.
  `INPUT_PROPS` (0x494e0012, as EVIOCGPROP) answers the properties.
- **`/devices/mouse` reads a touchpad's first finger as relative
  motion**, as Linux's mousedev does, never its absolute position: for
  a device with INPUT_PROP_POINTER, ABS_X and ABS_Y while BTN_TOUCH is
  down move the pointer by the change since the last position, 8 counts
  a millimeter (the width taken as 100 mm when the axis says no
  resolution), the fraction carried. BTN_TOUCH going down or up, and a
  change of BTN_TOOL_*, start again from the next position, so the
  pointer does not jump when a finger lands or the first finger
  changes.
- **Virtio multi-touch**: a virtio input device's properties and every
  ABS axis it has reach the hub, with a slot for each value of its
  ABS_MT_SLOT range, so QEMU's `virtio-multitouch-pci` (QEMU 8.1 or
  later) is a touchpad for tests.
- **Seeing it**: `/kernel/class/input/state` gains each device's
  `prop=`, `slots=` and `size=` (whole millimeters) before its name
  (radix-sysfs(5)).

## Consequences

- A window server reads a touchpad as a Linux program does, and works in
  millimeters on every one; the kernel only reports fingers, and taps,
  scrolling and gestures are the window server's.
- A program that reads `/devices/mouse` moves the pointer with a
  touchpad as with a mouse, and clicks with its button; it gets no taps.
- A touchpad on an older USB controller (`usb::legacy`) stays a mouse.
- The 100 ms release needs the driver's thread to wake while fingers
  are down: USB's and HID over I2C's threads sleep until the earliest
  touchpad deadline.
