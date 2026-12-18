<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1132. The window server turns a touchpad's fingers into the pointer, clicks, scrolling and gestures

- Status: Accepted
- Date: 2026-12-18

## Context

ADR 1131 gives the desktop a Precision Touchpad's fingers by slot, and ADR
1138 gives it those of a Synaptics or Elantech pad on PS/2. Until windowd
reads them, a touchpad is a mouse that moves the pointer and clicks: no
tap, no two-finger scroll, no pinch, and nothing that tells a palm or a
resting thumb from a finger. A pointing stick (a TrackPoint) is a mouse
with three buttons and no way to scroll.

People who come from Windows, macOS or Linux with libinput know how a pad
should feel, and a pad that feels different is called broken. The rules
are many and small: a curve for the pointer's speed, how long and how far
a tap may go, which of the pad's parts is a button, what a palm is. They
are easy to get slightly wrong and hard to see wrong, so they need real
streams to test against. The Dell Inspiron 15 5570 (ADR 0009) gave
recordings of its pad, made with `hardware inputs --record`, and its
fingers rolled further than libinput's tap limit as they lifted.

The Dell's firmware also names a PS/2 mouse beside its I2C touchpad, so
the pad's legacy PS/2 side is listed as a "PS/2 mouse" beside the I2C pad;
both are kept, as Linux keeps both.

## Decision

- **The rules are a library of their own, `touchpad`**
  (`userspace/programs/touchpad`), not a module of windowd. It reads no
  device, keeps no clock and tells no program anything: windowd gives an
  `Engine` the frames and the time and does what the acts say. Every rule
  is a function of frames and times, so it is tested on any host, with
  frames written by hand and with the Dell's recordings
  (`touchpad/recordings/`). windowd feeds it every device that the hub
  kinds a touchpad (`Kinds::TOUCHPAD`), and feeds a pointing stick
  (INPUT_PROP_POINTING_STICK) through its `stick` module.
- **The pointer moves on libinput's measured curve.** The speed is in
  millimeters a second over the last three frames: about 10 pixels for
  each millimeter (scale 1) between 7 and 130 mm/s, down to 0.3 of that
  below 7 mm/s, and rising to 5 times at 520 mm/s and over.
  `touchpad.speed` (-1 to 1) multiplies it by 2 to the power of the
  value. The pointer stays put until the finger leaves a box of 0.2
  millimeter around the last point that moved it.
- **A tap is a finger down and up within 180 ms that moves less than 2
  mm.** One finger is a left click, two a right click, three a middle
  click (`touchpad.three_finger_tap`, `"middle"` or `"off"`); four or more
  do nothing. The limit is Chrome OS's. libinput's 1.3 mm missed real taps
  on the Dell, whose fingers moved 1.4 to 6.7 mm as they lifted. The press
  is sent at the lift and the release 180 ms later, unless a finger lands:
  that is tap and drag, which holds the button, and lifting releases it,
  or with `touchpad.tap_drag_lock` the next tap does. A second quick tap
  that does not move is a double click, and no program sees a double click
  before a drag. A touch that lands while the pad is pressed, or that the
  pad calls a palm after it landed, is no tap. `touchpad.tap` turns taps
  off.
- **A clickpad's click is read by `touchpad.click`.** `"fingers"`: one
  finger is the left button, two the right, three the middle, and a
  resting thumb is not counted. `"areas"`: the bottom 15% of the surface,
  its right 40% the right button and the rest the left. `"both"`, as built:
  two or more fingers by fingers, one finger by area.
- **The top strip of a pad with INPUT_PROP_TOPBUTTONPAD is the
  TrackPoint's buttons.** The top 10 mm is left for 40% of its width,
  middle for 20% and right for 40%, whatever `touchpad.click` says, and
  those buttons go through the pointing stick's rules.
- **Two fingers moving together scroll.** They scroll when their
  directions are within 30 degrees and they move more than 1.5 mm. One
  axis scrolls until the other has moved 5 mm from the start. A
  millimeter is 10 pixels, times 2 to the power of `touchpad.scroll_speed`;
  `touchpad.natural_scroll` turns the direction around. The scroll goes to
  programs as `wl_pointer` axis events with source `finger`, no
  `axis_value120` (which counts a wheel's notches and would make toolkits
  scroll in steps), and `axis_stop` on each axis that scrolled when the
  fingers lift.
- **windowd scrolls on for a program that cannot hear the stop.** A
  program whose `wl_pointer` objects are all below version 5 hears no
  `axis_stop`, so windowd goes on scrolling for it, slowing (decaying
  exponentially over 0.35 s) and stopping under 20 pixels a second or
  after 2 s. A touch that lands ends it.
- **A pinch is two fingers whose distance changes 8 mm before they move 5
  mm together.** windowd gives the keyboard to the window under the
  pointer, presses Ctrl for it unless Ctrl is held, sends one wheel notch
  for each 10% change in size (fingers apart is away from the person, as
  zoom in), and releases its own Ctrl at the end. A Ctrl the person
  presses during the pinch is down already and from then on theirs: it
  goes up when they let go of it. Once Ctrl is up, the pinch zooms no
  more.
- **Swipes are three or more fingers moving more than 8 mm within 30
  degrees of an axis**, and are turned on and off by `touchpad.gestures`,
  true or false. A swipe is armed after 25 mm and acts when the fingers
  lift, or at once above 150 mm/s; coming back under 20 mm cancels it.
  Three fingers right or left go through the windows as Alt+Tab does
  (right is next): the list shows when the swipe is armed, each further 25
  mm steps it, resting holds the choice, lifting takes it, and coming back
  puts the list away. Three up show the list of windows, or bring back
  what three down took away. Three down show the desktop: every window
  that shows is minimized, and up again brings them back with the one used
  last in front; down again while the desktop shows changes nothing. Four left go to the next desktop and four right to the
  previous. Four up and four-finger taps do nothing yet.
- **Palms are not fingers.** A touch the pad calls a palm (MT_TOOL_PALM)
  never counts. A touch that lands in the band at either edge, 6% of the
  width (10% with `touchpad.palm` `"strict"`), and does not move 5 mm
  inward within 200 ms neither taps nor scrolls, and moves the pointer once
  it comes in. A touch that lands within 300 ms of a key of the machine's
  own keyboard (500 ms when keys come fast) is a palm; Shift, Ctrl, Alt
  and Super, and keys pressed with one of them held, do not count as
  typing, so Ctrl+click works. A key read after the touch landed is not
  counted against it, and the keys a keyboard lets go of all at once, as
  its events are lost, are let go of here too. With `"strict"` there are no taps for 500 ms
  after typing. On a clickpad a thumb is a resting touch (moved less than 2
  mm) in the bottom 15% while another finger moves, or one that landed 180
  ms or more before another. `touchpad.palm` is `"off"`, `"normal"` (as
  built) or `"strict"`.
- **The machine's own keyboard is one on the PS/2 controller (BUS_I8042),
  or one on the touchpad's bus with the touchpad's vendor number.** Of the
  devices read at once, the keyboards are read first, so a key and a
  touch that come together are judged in the order they happened.
- **A box is scrolled by its middle.** A semi-MT pad (INPUT_PROP_SEMI_MT)
  reports two corners of a box, not fingers: scrolling and swipes follow
  the box's middle, and it never pinches.
- **A pointing stick moves the pointer on the mouse curve times 2 to the
  power of `trackpoint.speed`** (-1 to 1). The middle button held while the
  stick is pushed scrolls (`trackpoint.middle_scroll`, as built); a middle
  press let go within 200 ms with no push is a middle click.
- **`touchpad.enabled` is `"on"`, `"off"` or `"off-with-mouse"`.** The last
  turns the touchpads off while a USB or Bluetooth mouse is plugged in; a
  pointing stick, or another PS/2 pointer, does not count. The touchpad
  key (KEY_TOUCHPAD_TOGGLE, F21, or Super+Ctrl+F24 as Windows touchpad
  drivers send it) turns them the other way and shows a notice, "Touchpad
  off" or "Touchpad on"; a machine with no touchpad ignores it. A mouse
  that comes or goes, or a new setting, undoes what the key did. Until
  inputd has handed out every device it has (READY), the mice are not all
  known and the touchpads stay as they were. Turning the touchpads off,
  and a touchpad that goes away, release any button they hold and end what
  their fingers were doing. windowd logs `desktop:
  the touchpads are heard` or `not heard`. The on-screen level of the
  design's section 4.22 comes with L2b.
- **Lost events end what the fingers were doing.** When a touchpad's
  events are lost (SYN_DROPPED) or paused (SYN_PAUSED), the engine stops,
  every key and button is let go, the pointing sticks forget a held middle
  button, and windowd reads the fingers again from the device. Fingers
  already down then tap nothing.
- **The settings are the keys `touchpad.*` and `trackpoint.*` of
  windowd.json** (`windowd.json`(5)). A wrong value is said and the key
  keeps what it had, as every other key does.

Departures from the design as approved:

- The rules are the library `touchpad`, not `windowd/src/devices/touchpad`,
  so they build and test anywhere.
- The tap's move limit is 2 mm, not 1.3 mm.
- A box (semi-MT) scrolls by its middle, and never pinches.
- Keys pressed while a modifier is held are not typing, not only the
  modifiers.
- A new touch ends windowd's coasting scroll.
- `touchpad.gestures` is true or false, as every other switch is, not
  `"on"` or `"off"`.

## Alternatives

- **Take libinput's code.** ADR 0715 kept libinput out. The behaviors and
  the numbers are facts to measure against, and they are written here
  from the recordings and the documents, not copied.
- **Keep the rules in windowd.** They would build only for the target and
  be tested only with the desktop around them. A library has no
  Wayland, no clock and no device in it, so a recording of a laptop runs
  through it on a plain host.
- **Keep libinput's 1.3 mm for a tap.** It missed real taps on the Dell
  and is not what Chrome OS uses, which is 2 mm.
- **Send finger scrolling as wheel notches (`axis_value120`).** Toolkits
  then scroll in steps. Finger scrolling is smooth and says so by its
  source.
- **Leave the programs that cannot hear `axis_stop` to stop dead.** A
  fling would end at the lift in them, and not in the others.

## Consequences

- A laptop's touchpad taps, clicks, scrolls, pinches and swipes as people
  expect, and its pointing stick scrolls, in every program, with no
  change to the program.
- The Dell lists a "PS/2 mouse" beside its I2C pad; that is the pad's
  legacy side, and the two are both kept.
- Every number above is a constant in the `touchpad` library with a test,
  so a change of feel is a change of one constant and one test, and a new
  recording can be added to the tests.
- Pinching works by pressing Ctrl for the window, so a program sees a
  Ctrl and wheel notches, not a gesture, until a later phase sends the
  pinch itself. Four fingers up and four-finger taps wait for the desktop's
  overview and notification center (Phase 25).
- The Dell's network card (Realtek 10ec:8136) corrects about 185 PCIe
  errors a minute, which filled the log. The hardware-error log limit of
  [0662](0662-the-kernel-reads-the-firmware-s-error-reports-and-keeps-one-record-of-hardware-errors.md)
  now backs off: a part whose window left errors out gets a window twice as
  long, up to 64 minutes, and a minute again after it has been quiet for
  twice its window.
- Related records: [1131](1131-precision-touchpads-report-their-fingers-by-slot-and-the-mouse-file-reads-them-as-motion.md),
  [1133](1133-the-i8042-s-second-port-is-read-as-a-ps-2-mouse-when-acpi-names-one.md)
  and [1138](1138-synaptics-and-elantech-touchpads-are-read-in-their-own-protocols-on-the-i8042-s-second-port.md).
