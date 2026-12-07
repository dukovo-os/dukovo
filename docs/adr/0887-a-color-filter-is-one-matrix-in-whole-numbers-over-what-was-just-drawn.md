<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0887. A color filter is one matrix in whole numbers over what was just drawn

- Status: Accepted
- Date: 2026-11-29

## Context

Some people read a screen more easily with its colors inverted or in
grays, and about one person in twelve tells some pairs of colors apart
poorly or not at all: red from green for most of them, blue from
yellow for a few. Programs choose their own colors, and a person
cannot ask each of them for others.

The window server draws every screen's picture itself, in software,
and redraws only the rectangles that changed (ADR 0714). It
has no graphics processor to hand a shader to, and the kernel's
display planes take no color matrix on the hardware the desktop runs
on today.

## Decision

- **A filter is one 3 by 3 matrix with an offset,** applied to the
  red, green and blue of each pixel. The seven choices of
  `colors.filter` in `windowd.json(5)` are seven matrices: none,
  inverted, grayscale, inverted grayscale, and a correction each for
  weak green, weak red and weak blue sight.
- **Whole numbers.** A coefficient has 12 bits after the point, and a
  pixel costs nine multiplications, three shifts and three clamps.
  The same screen gives the same bytes on every machine, which the
  tests of the screen's picture rely on.
- **It is applied after drawing, to what was just drawn:** the
  rectangles the damage tracker had drawn for this frame, in the
  screen's own buffer, and the pointer's picture when that changes. A
  still screen costs nothing, and a filter that changes nothing, as a
  correction at strength 0, is no filter at all.
- **The window server reaches the screen's buffer by a mapping of
  its own.** The renderer maps the buffer's memory file and draws in
  it, and the window server maps the same pages once more for the
  filter. Pages with two ways to them are lent as cells
  (`sysapi::memory::SharedCells`), which hold whatever the renderer
  drew since they were last read, and not as the slices that the one
  mapping of a file gives. The filter takes each row out, changes it,
  and puts it back.
- **A pixel with alpha is filtered as it lies,** premultiplied: the
  offset is scaled by the pixel's alpha, so that a pointer's soft edge
  inverts to a soft edge.
- **A filtered screen shows no program's buffer directly** (ADR
  0728). The
  picture a program drew is not the one to show, so a full-screen
  window is drawn into the screen's buffer like any other while a
  filter is on.
- **The corrections are our own, worked from the published models of
  the eye's cones.** Each adds a difference the person sees poorly to
  channels they see well. For weak green, how much greener than red a
  color is goes into green and blue: a green becomes lighter and
  bluer, and a red keeps its red and loses the rest. For weak red, to
  whom a red is dark already, how much redder than green it is goes
  into blue, toward pink. For weak blue, how much greener than blue it
  is goes into red and green: a green becomes yellower and a blue
  deeper. `colors.strength`, from 0 to 100, scales what is added, and
  scales grayscale from none to full.
- **A test holds each correction to its purpose.** It works out, from
  the cones' responses, pairs of colors a person with none of that
  signal cannot tell apart, and checks that the correction leaves no
  such pair closer for them and tells most apart about as well as the
  pair differed to begin with, and that a gray stays the gray it was.
- **Every screen has the filter.** Super+Ctrl+C turns the chosen one on
  and off, says what it did to a screen reader, and keeps `colors.on`
  in the person's settings. With none chosen it changes nothing, and a
  notice says so.

## Alternatives

- **A table of 256 entries for each channel.** It inverts, but it
  cannot mix channels, which grayscale and every correction need.
- **Filtering each program's buffer as it is drawn.** Frames, menus
  and the ground are the window server's own pixels and would need a
  second path; one pass over the finished rectangles covers all of
  them.
- **Copying the frame out through the renderer and drawing it back.**
  It needs no second mapping, and costs three more passes over the
  rectangles than the filter itself.
- **Floating point.** The results would differ by a bit between
  processors, and the pass is the hot one.
- **Simulating a kind of sight,** for those who design for it. That is
  a tool for another person than this setting serves; it can be an
  eighth matrix later.

## Consequences

- The filter's cost grows with what changed, at about the cost of one
  more copy of those rectangles.
  The row `desktop_filter_frame` of `ob bench --desktop` reports what a
  frame of a window drawn anew takes through a filter, beside the same
  frame without one; nothing gates it.
- A screen with a filter on gives up the direct path for a full-screen
  window, and with it the saved copy. `windowd(1)` says so.
- When a filter goes on or off every screen is drawn whole once, and
  the pointer's picture again.
- The consoles are not filtered: a filter there is a row in
  `docs/deferred.md`.
