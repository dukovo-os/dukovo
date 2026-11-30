<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0886. The magnifier is a view: a larger scale from a moved origin

- Status: Accepted
- Date: 2026-11-29

## Context

A person with low sight needs a part of the screen larger than any
setting of size makes it: 2 times to read, 8 or 16 to find a single
letter. The window server draws each screen from its scene at the
screen's scale, and draws its own frames, menus and text for the
pixels of the screen they show on (ADR 0878).

## Decision

- **A magnified screen shows a part of itself, its view.** The layout
  does not change: programs, maximize and the zones see the screen as
  it was, and the pointer's place is its place on that screen.
- **Drawing a view is drawing at a larger scale from a moved
  origin.** The screen asks the scene for its pieces at the screen's
  scale times the magnification, each moved up and to the left by the
  whole pixel nearest to where the view's corner falls. The damage
  tracker reckons at that scale, so a still view draws nothing and a
  change draws its own rectangles, as on any screen.
- **What is the window server's own is drawn for the pixels that
  show.** While a screen is magnified, the frames on it, the menus
  and lists opened on it and the notifications are drawn for the zoom
  nearest to the scale times the magnification, up to the 4 times a
  zoom goes to, and enlarged from there. Where they lie does not
  change. A program's pixels are enlarged, smoothed unless
  `magnifier.smooth` is false, where a whole factor shows each pixel
  as a square.
- **Super+Plus turns it on and enlarges, Super+Minus reduces, and
  Super+Esc turns it off;** Super with the wheel steps it too. The
  steps are `magnifier.step` percent, from 100 to 1,600. The
  magnifier enlarges about the pointer, so the thing under it stays
  under it. At 100 percent the screen shows as it is.
- **The view follows what the person works on,** by
  `magnifier.follow`: the pointer, the thing with the keyboard, the
  text cursor and the reader's mark. For the pointer it moves when
  the pointer comes within an eighth of the view of its edge, or
  keeps the pointer centered, by `magnifier.pointer`. For the others
  it moves so that the thing is inside it, centered if it fits, and
  stays there until the pointer moves. A program says where its focus
  and its text cursor are with the accessibility protocol's `spot`
  (ADR 0880), which is asked for only while the view follows one of
  the two.
- **The pointer's picture is drawn at the magnified size,** up to the
  plane's 128 pixels. Its place is counted from the same whole pixel
  as the picture, so its tip is over the enlarged pixel a press
  reaches.
- **A magnified screen shows no program's buffer directly** (ADR
  0728).
- **It magnifies the screen the pointer is on.** The others show as
  they are.
- **What lies far outside the frame is left out before the renderer
  is asked.** The renderer counts a scaled picture's place in sixteen
  bits and a fraction, and a screen 2,560 pixels wide is 40,960
  across at 16 times. Of a picture that reaches more than 8,192
  pixels outside the frame, whole pixels of its own are left out, as
  many as keep the rest at its size wherever some number does.

## Alternatives

- **Enlarging the finished picture.** It is one copy with a filter,
  and every letter is a blur from the first step. The scene can draw
  its own things for any scale already.
- **Telling programs a larger scale while the magnifier is on.** They
  would lay out anew at every step, and windows would no longer fit
  the screen they are on.
- **Counting the pointer's place from the view's own corner, a
  fraction of a pixel.** The picture cannot begin at a fraction, so
  the tip and the pixel under it would part by up to half a pixel.

## Consequences

- At 2 and 4 times, text the window server draws is as sharp as on a
  screen of that scale. Text a program drew is only as sharp as its
  buffer.
- A move of the view draws anew whatever is not plain ground.
  Following by the edge moves the view less often than keeping the
  pointer centered, which is why it is the default.
- The row `desktop_magnified_move` of `ob bench --desktop` reports what
  a window moved by the mouse takes for each motion with the screen at
  twice its size, beside the same motion with the magnifier off;
  nothing gates it.
- A menu that is open while the magnification changes stays as it was
  drawn until it is opened again.
- A picture shown so large that one pixel of its own is thousands of
  the frame's across is given to the renderer whole: no pixel is
  divided.
- The view's settings are the person's, in `windowd.json(5)`, and the
  keys write the magnification back there.
