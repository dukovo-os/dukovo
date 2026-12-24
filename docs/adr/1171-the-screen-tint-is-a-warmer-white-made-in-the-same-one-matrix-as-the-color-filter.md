<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1171. The screen tint is a warmer white made in the same one matrix as the color filter

- Status: Accepted
- Date: 2026-12-20

## Context

Light that is bluer than a lamp's keeps some people awake and tires
their eyes late in the day. A person wants the screens' white warmer
in the evening, by a switch or by the hours, and a screen reader's user
or a person with a color filter wants it with the filter they already
have.

The window server draws every screen's picture in software and
applies a color filter to what it just drew, as one matrix of whole
numbers (ADR 0887). It has no graphics processor to hand a color
ramp to, and the kernel's display planes take none on the hardware the
desktop runs on today. The boot tests compare a screen with the screen
the host expects, pixel for pixel, so the tint must give the same bytes
on every machine.

## Decision

- **A tint is a matrix of three gains on the diagonal,** the same
  `Filter` a color filter is, from the new crate `screen-colors`, where
  the filters' matrices moved from `window-frame` so that windowd, the
  boot tests on the host and DukUI's golden images apply the same
  ones.
- **A filter and a tint are one matrix.** A tint is a gain for each
  channel, none over one, and `Filter::tinted` scales each row of the
  filter by its channel's gain in whole numbers, with the rounding a
  pixel's channel has: the screens show the filter first and the tint
  over what it made, and a tint costs a screen nothing beyond a filter.
  The most a channel may be is scaled by the gain too, so a color the
  filter carries beyond what a channel holds is held where two passes
  would hold it. A test holds one pass within one in a channel of two
  passes for colors all over the cube, none left out. A general product
  of two filters is not offered: the hold between them would be lost.
- **Warmth, 0 to 100, is spread evenly over the mired** (a million over
  the temperature) from 6500 K, the screen's white, to 2000 K.
  Equal steps of mired look like equal steps of change in a white.
- **The gains are a table of whole numbers, for every tenth warmth,**
  with the warmths between interpolated in whole numbers. A test works
  the table out again from the light of a glowing body: the Planckian
  locus in CIE 1931 x, y by the cubic fits of Kim and others (2002), linear
  sRGB by the standard matrix, divided by the same for 6504 K so that
  warmth 0 is the screen's own white, scaled so that red, the largest
  channel, is one, and encoded with an exponent of 1/2.2. Each entry is
  held within 2/4096 of that. Red stays at one, so a tint only takes
  light away.
- **A tint has hours:** `tint.from` and `tint.to`, "HH:MM" in the
  system's time zone, both or neither, which may cross midnight. They
  begin at the first and end before the second. The same time in both
  is never, and is said to be wrong.
- **windowd sleeps until the next time the hours begin or end.** It is a
  deadline on the monotonic clock beside the other deadlines of the
  desktop, so a desktop at rest wakes for nothing. At that time, when
  the settings are read, when the clock is set, when the link of the
  time zone leads elsewhere, when the computer wakes and when the session
  is unlocked, the answer is worked out again from the wall clock, and
  the screens are drawn anew only if what they show changed. The offset
  of the time zone at the deadline is counted in, so that a change to or
  from daylight saving time moves the deadline with the wall clock.
- **The zone's rules are read from the file its link leads to,** by the
  library that DukUI and timerd read them with, since the C library's are
  those of the zone a program read first. The code is
  `settings_file::hours`, which the theme that goes by the time of day
  uses too (ADR 0871).
- **There is no shortcut key.** No key is free that the reserved list of
  the global shortcuts allows without a review; the Settings page of
  Phase 25 gives the switch.

## Alternatives

- **A shortcut key.** None is free (see above). The Settings page is
  the place for a switch.
- **A fade between the states.** Every step is a redraw of every
  screen whole, as each change of the filter is, and some dozens of
  them at the hour would cost more than the tint.
- **Hours from sunset and sunrise.** They need where the machine is, and
  Dukovo has no location service.
- **A table for each channel,** as a color ramp of 256 entries. The
  matrix is there already, and a ramp would be a second pass for what
  a gain on the diagonal does.
- **Floating point.** The results would differ by a bit between
  processors, and the boot tests compare pixels.

## Consequences

- When the tint turns on or off, or its hours begin or end, every screen
  is drawn whole once, and the pointer's picture again, as for a
  filter (ADR 0887).
- A screen with a tint on gives up the direct path for a full-screen
  window, as one with a filter does (ADR 0728).
- windowd holds one timer of the wall clock that rings when the clock is
  set, and wakes for it at no other time.
- The consoles are not tinted: a tint there is a row in
  `docs/deferred.md`.
- `screen-colors` is a crate with no dependencies, so DukUI's test
  tools can use the matrices without windowd's.
