<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0872. A window colour turns a frame's colours by one rule, in whole numbers

- Status: Accepted
- Date: 2026-11-29

## Context

A person chooses the colour of their windows. A frame is not one
colour: its bar runs from a lit top through a knee to a shaded foot,
its buttons are glass of four stops, and it has lines, rings and marks
that were each chosen against the others. A second palette drawn by
hand for every colour a person might choose is not possible when the
person may choose any colour.

The boot tests compare the screen with the same frame drawn on the
build machine, pixel for pixel, so whatever makes the colours has to
give the same bytes on both.

## Decision

- **A theme's frame colours are written as designed for one window
  colour at one intensity** (`[designed]`), its reference. For the
  built-in theme that is Twilight at 42.
- **A person chooses a window colour and an intensity**:
  `look.colour` is one of the theme's names (`[colours]`; the
  built-in theme has eight) or any `#RRGGBB`, and `look.intensity`
  is 15 to 85.
- **Each colour of the frame is turned by one rule**, in OKLab, a
  space in which equal steps look equal:
  - its hue goes round by the angle between the chosen colour and the
    reference, and its strength is scaled by the ratio of theirs:
    as numbers of two parts, the colour times the chosen one over the
    reference;
  - its strength is scaled again by the intensity over the designed
    one, to the power of three quarters, so that the upper end does
    not glare;
  - its lightness takes a share of the difference in lightness between
    the two (`lightness`: 40 hundredths in dark, 20 in light);
  - a colour no screen can show loses strength until one can.

  A highlight stays a highlight and a foot stays a foot, in the new
  colour.
- **The title stays readable.** If the title would stand out from the
  bar under it by less than the theme's least (`contrast`, 4.5 to
  one), every turned colour of the frame is made darker under a light
  title, or lighter under a dark one, by the same amount, in steps of
  a 256th, until it does.
- **Not turned**: the close button and the title of the window a
  person works in, an administrator's frame and marks (ADR 0875),
  menus, lists, banners, tips and the icon. The reference at its own
  intensity returns every colour unchanged, which a test holds to the
  byte.
- **All of it is whole-number arithmetic**, with 30 bits after the
  point: the sRGB curve from a table, roots by integer iteration. The
  turn is worked out once when the look changes, not for each frame.

## Alternatives

- **Shift the hue in HSL or HSV.** Lightness in those spaces is not
  what the eye sees: a yellow and a blue of one "lightness" are far
  apart, and a frame turned to yellow would lose its title.
- **Mix a tint over grey frames.** Flat: the knee, the glass and the
  lit edge would all be one hue at one strength.
- **A palette by hand for each named colour.** Eight palettes in
  three schemes to keep in step, and nothing for `#RRGGBB`.
- **Floating point.** The same sums give different last bits under
  different compilers and libraries, and one bit is a failed
  comparison.

## Consequences

- Any colour a person writes gives a frame with the design's shape
  and a title that reads.
- A very light or very dark choice is pulled towards the middle by
  the title check: the frame is then not quite the colour written.
- A theme's maker draws one palette for each scheme and names its
  reference.
