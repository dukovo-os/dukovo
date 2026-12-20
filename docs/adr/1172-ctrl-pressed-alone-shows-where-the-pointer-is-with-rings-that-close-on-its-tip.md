<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1172. Ctrl pressed alone shows where the pointer is, with rings that close on its tip

- Status: Accepted
- Date: 2026-12-20

## Context

On a large screen, on several, or for a person with low sight, the
pointer is easily lost: it is small, and it may be over something of
its own color. Shaking it, or moving it to a corner, takes time and
moves it from where it was. The roadmap's Phase 23 asks for a pointer
locator that shows where the pointer is when Ctrl is pressed.

## Decision

- **`pointer.locate` turns it on; it is off as built.** A tap of Ctrl
  is common in some programs, and a person who does not need the
  rings should not see them.
- **A tap is Ctrl, left or right, pressed with no other key held and
  let go within a second,** with no other key, button, wheel, scroll or
  gesture of a touchpad between. The key reaches the program as ever:
  the locator takes nothing from it. It sees the keys as the person
  presses them, before sticky keys make of them what the programs are
  told, so with sticky keys on a tap both latches Ctrl and shows the
  rings.
- **Rings close on the pointer's tip for 600 milliseconds,** their
  radius from 64 points to 8, fast at first and slowing, so the eye is
  drawn from a wide circle to the tip. They follow the pointer while
  they show, and another tap starts them again. With motion reduced,
  one ring stays still at 32 points for as long.
- **They are drawn in front of everything the screen shows and under
  the pointer,** on the screen the pointer is on, in the color of the
  screen reader's mark (ADR 0883) with a dark line at each side of it,
  so they show on any ground and a theme needs no color of its own for
  them.
- **They are a picture of windowd's own, drawn anew for each frame**
  while they show, in software: the damage tracker draws again only
  their box. Once their time is over the frame is drawn without them,
  and the screen is as it was.
- **Their sizes are the screen's.** On a magnified screen they are
  drawn as much smaller as the screen is enlarged, for pixels as fine
  as it shows, so they show as large as on a screen that is not. Only
  the screen the magnifier enlarges counts: on another, the rings are
  drawn at their size. A lens shows them enlarged about the tip with
  what is under it, made smaller where the lens is too small for the
  widest, so that they show whole.

## Alternatives

- **A larger pointer for a moment,** as some systems do when the
  pointer is shaken. Shaking moves the pointer from where it was, and
  a pointer twice as large is still small on a screen of 4K.
- **A dimmed screen with a spot of light around the pointer.** It
  hides what the person was looking at, and redraws the whole screen
  twice in software.
- **The pointer's own picture, with rings drawn in it,** on the plane
  the pointer is shown on. The plane is 128 pixels at the most, too
  small for rings that start wide, and not every card has one.
- **A key of its own.** Ctrl alone is the key people know from other
  systems; a chord would be one more to learn.

## Consequences

- While the rings show, the screen the pointer is on is drawn every
  frame, as during a fade; a desktop at rest draws nothing.
- `desktop-seeing` boots the desktop and checks that a tap shows the
  rings only about the tip, that the screen is as it was once they are
  gone, and that Ctrl held for another key or a tap with the setting
  off shows nothing.
