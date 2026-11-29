<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0862. The bar's own fill lies under the region of a shared title bar

- Status: Accepted
- Date: 2026-11-29

## Context

In the region of a shared title bar (ADR 0720) the frame windowd
draws is see-through, and the program's surface shows behind it. Until
now nothing lay behind the surface there: a pixel of the region that
the program left see-through showed whatever was behind the window,
another window's text or the desktop.

A program with tabs draws shapes in its region, with round corners and
gaps between them. To have the bar's colour around them it would have
to draw the bar's fill itself: the right gradient for the window in
front and for one that is not, in each of windowd's looks, changed in
the same frame as the frame around it. Each program would carry a copy
of windowd's theme, and each would be wrong after the next change to
it.

## Decision

- **Under the region lies the bar itself**, as it shows beside the
  region, without a title, drawn by windowd behind the program's
  surface: the rows of the frame's fill and, where the region reaches
  the bar's last rows, the ring and the line the frame draws around
  the window's content. It is drawn for the window in front or not as
  the frame is, and changes with it.
- **The line under the bar is the program's to cover.** A tab that
  joins what is below it, as the terminal's tab in front does, is
  drawn over the ring and the line; beside it they run on.
- **A program's pixels lie over it.** One that covers all hides it,
  one that covers a part is laid over it, and one that covers nothing
  shows it. A program whose region is solid sees no change.
- **The protocol's text says so** (`set_region`), in version 1. No
  request, event or version is added: no release has shipped the
  protocol, and a program written for the old words draws as before.
- **Nothing lies under the window's content.** A see-through pixel
  there shows what is behind the window, as before: a program may
  want that, and the content is not a part of the frame.

## Alternatives

- **Tell the program the bar's colours** in the `bar` event. A
  gradient, a colour for each state, and an event for each change of
  look: an interface as wide as the theme, for every toolkit to get
  right.
- **Have the program draw its tabs on a ground of its own choosing.**
  The bar would be two colours wherever a look does not match the
  program's guess, which is what a shared bar is meant to avoid.
- **Draw the fill in the frame's own strip, under the region's
  place.** The frame lies in front of the surface, so it must stay
  see-through there; the fill has to be a piece of its own, behind.

## Consequences

- The terminal draws its tabs and nothing else in its region (ADR
  0861), and the UI kit's tab bars will do the same.
- One more piece is drawn for a window that shares its bar: a few
  rows of the region's width, redrawn when the frame is.
- What a program shows through its region is always the window's own
  bar: nothing behind the window can be read through it.
- A look of step 7 changes what lies under every program's tabs with
  no change to the programs.
