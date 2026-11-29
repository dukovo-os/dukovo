<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0878. What windowd draws itself is drawn for the pixels of the screen it shows on

- Status: Accepted
- Date: 2026-11-29

## Context

A screen shows a point of the desktop as one pixel or as more, from 1
to 4 in quarters (`windowd.json(5)`, `scale`; ADR 0725). Programs are
told the scale and draw for it. windowd's own drawings were not: a
frame, a panel, a notice and a tip were each drawn once, a pixel a
point, and the renderer made them larger. At twice the size every
pixel became four, so a title's letters had the steps of letters half
their size. Between whole numbers the picture was smoothed: at 1.25 a
line of one point was a pixel and a quarter, which is a pixel and a
grey one beside it, and the letters were soft. The frame and its
window's pixels were each put at the nearest pixel to their own place,
and could leave a pixel between them.

A theme's sizes are whole numbers of points (ADR 0870), and the words
are set in an outline font that can be shaped at any size (ADR 0873).

## Decision

- **A theme is taken into a screen's pixels.**
  `Theme::zoomed` multiplies every length of a theme by the screen's
  zoom and rounds it to a whole pixel, a half upwards: the border,
  the bar, a button, a panel's row, the size of the words. No length
  that is not nothing becomes nothing. The thinnest line a theme
  draws, its hairline, is one point taken the same way: a pixel at 1
  and 1.25, two from 1.5 to 2.25, three from 2.5 to 3.25, four from
  3.5.
- **A frame is laid out twice.** On the desktop, in points, from the
  theme as written: that layout says where the frame is grabbed and
  where the window is. And in the pixels of its screen, from the
  theme in those pixels and the window's own size in them: that
  layout is what is drawn. The two agree to within a pixel and are
  never mixed.
- **The frame's corner is the nearest pixel to its place, and all
  else lies from there** by the layout in pixels: the strips of the
  frame, the window's own pixels, the region of a shared title bar,
  a popup. The content meets the frame's lines at every zoom, and a
  frame dragged a point at a time is the same pixels from another
  corner.
- **A window is drawn for the screen most of it is on**, which is the
  screen its program is told to draw for. Where it lies over a second
  screen of another zoom, the same picture shows there larger or
  smaller by as much as the zooms differ, and is drawn anew once most
  of the window is on that screen.
- **Panels, the picker of layouts, notices and tips** are placed in
  points, so that they are where the pointer finds them, and drawn
  from the theme in the pixels of the screen they show on. A notice
  is drawn again when its screen's zoom changes.
- **Under a window's content that shows at another size than its own
  is the colour of the line around it.** Pixels made larger or smaller
  fade out over the last of them at each edge. What lies under the
  window would show through there, so the ground under them is the
  line's colour. A program that draws for its screen's zoom has no such
  edge, and no ground is put under it at a whole zoom.
- **At a zoom of one nothing changes**: the theme in pixels is the
  theme, the two layouts are one, and every picture is the bytes it
  was.

## Alternatives

- **Magnify, as before.** No second layout and nothing to draw again.
  It is the soft desktop at 1.25 and 1.5, the zooms most monitors of
  2560 by 1440 and laptops are set to.
- **Draw at the next whole zoom and reduce.** Letters and curves come
  out well. A line of two pixels reduced to 1.25 is a pixel and a
  quarter again: the lines are what a person sees first.
- **Scale each coordinate as it is drawn**, with one layout in points
  and a canvas that multiplies. A line from 3 to 4 points and one from
  4 to 5 round to widths of one and two pixels at 1.25: lines of one
  width in the theme would differ on the screen by where they lie.
  Lengths have to be rounded, not places.
- **Draw a window's frame once for each screen it is over.** Sharp on
  both screens of a window that lies over two. Twice the pictures to
  keep and to draw on every change of a title, for a window in a
  place it is seldom left in.
- **Lay out the desktop in pixels.** One layout. Places would no
  longer mean the same on two screens, and every program is told
  places in points.

## Consequences

- A frame's sizes on a zoomed screen are the theme's times the zoom
  to the nearest pixel, each by itself: at 1.25 a bar of 34 points is
  43 pixels and a border of 5 is 6, not 42.5 and 6.25. Parts add up
  in pixels and may differ from the sum in points by a pixel.
- A window that lies over two screens of different zoom is sharp on
  one of them.
- The letters of the consoles, which the desktop's words fall back to
  where the font is not installed (ADR 0873), have one size and are
  not made larger for a zoomed screen (`docs/deferred.md`).
- windowd keeps a frame's pictures for one zoom, and draws them again
  when the window's screen changes to one of another zoom.
- The row of `docs/deferred.md` that ADR 0725 left for this is
  closed. The pointer was drawn for its screen's size by ADR 0877.
