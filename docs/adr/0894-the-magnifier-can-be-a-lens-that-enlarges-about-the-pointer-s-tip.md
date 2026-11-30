<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0894. The magnifier can be a lens that enlarges about the pointer's tip

- Status: Accepted
- Date: 2026-11-29

## Context

The magnifier enlarges a whole screen (ADR 0886): the person sees a
part of it and loses the rest from sight. That suits reading and
typing. A person who sees the screen's layout well enough to find
their way, and needs only the thing under the pointer larger, is
better served by keeping the layout in sight.

## Decision

- **`magnifier.shape` is `screen` or `lens`.** Super+Ctrl+M switches
  between them while the magnifier is on, and the other keys are the
  magnifier's.
- **The lens is a box centered on the pointer and kept wholly on the
  pointer's screen,** `magnifier.lens` points wide and high, 480 by
  300 unless set, no smaller than 160 by 100 and no larger than the
  screen.
- **It shows the screen enlarged about the pointer's tip.** The point
  under the tip stays where it is, and everything else moves away
  from it by the magnification. So the thing under the tip in the lens
  is the thing a press reaches. There is no second pointer and no
  offset to learn, and nothing jumps when the box is held back at a
  screen's edge, because the box's place and what it shows are
  decided separately.
- **It follows the pointer alone.** Following the keyboard, the text
  cursor and the reader is the whole screen's.
- **The frame is drawn as on any screen, and the lens over it.** The
  box is a piece of the scene that shows nothing, so the damage
  tracker draws anew what the box leaves when it moves, and says when
  anything under it changed. Then the scene's pieces are drawn a
  second time into the box, at the scale times the magnification,
  from the same pictures: all of the box, whenever the box or
  anything under it changed. Around it are two points of the theme's
  `lens-border-color` and a dark line outside. The box is over the
  windows, the menus and the notifications, and under the pointer.
- **The lens is a part of what the screen shows.** A color filter
  (ADR 0887) changes it with the rest, once, and the reader's mark
  shows in it where it falls.
- **The pointer's picture is drawn at the magnified size,** with its
  tip at the pointer's true place.

## Alternatives

- **A lens that shows the area around the pointer with the pointer in
  its middle, wherever the box is.** At a screen's edge the box stops
  and its middle no longer lies under the tip: the person aims at
  one place and presses another.
- **A lens docked to an edge of the screen.** It keeps the layout
  whole but makes the person look away from where they point.
- **Following the keyboard with the lens.** A box that leaves the
  pointer needs a pointer of its own drawn in it, and the whole
  screen's view does this better.
- **Drawing only the part of the box that shows what changed.** The
  box is small, and its lines and its ground would have to be put
  back around every part.
- **Drawing the window server's own frames and text a second time for
  the lens's pixels.** A frame is kept drawn for one zoom, and the
  screen around the lens shows it at the screen's own. In the lens a
  frame is that drawing, enlarged.

## Consequences

- Near the box's edge the picture hides what lies under the box and
  is not in its source area: a ring around the source area that is
  seen only by moving the pointer. The box's size is the person's to
  choose.
- A screen with the lens on shows no program's buffer directly. With
  a still pointer over a still screen it draws nothing.
- In the lens, the window server's frames and text are as sharp as an
  enlarged picture is. The whole screen's view draws them for the
  enlarged pixels.
- The lens and the whole screen's view share their settings and their
  keys, and `windowd(1)` has one section for both.
