<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0879. A frame of glass is a tint over a blurred picture of what lies beneath it

- Status: Accepted
- Date: 2026-11-29

## Context

A theme says how windowd draws a frame (ADR 0870), in three schemes
(ADR 0871) and in the window colour a person chose (ADR 0872). Every
frame so far covers what is under it: its fill is a colour.

The design of release 1.1 has a second kind of frame beside that one,
Glass. Its frame lets the desktop and the windows behind it show
through, blurred until no letter of them can be read, under a tint in
the window colour. A sheen lies over its top rows and a bright line
along its top. The window a person works in has a warm ring and a
warm light around it, a light inside its edge and the deeper of two
soft shadows. A button under the pointer glows.

windowd draws on the processor (ADR 0712). A frame is drawn once and
kept until it changes, and a test compares what it sees on the screen
pixel for pixel with what the same code draws on the machine that
runs the test (ADR 0719), so what is drawn has to be the same numbers
on both. A desktop at rest draws nothing (ADR 0714).

## Decision

- **Glass is a choice beside the scheme and the window colour.**
  `look.frame` of `windowd.json(5)` is `"basic"`, as built, or
  `"glass"`. The dark and the light scheme each have their glass. High
  contrast has none: its frames are black with one line whatever the
  key says.
- **A theme's glass is a table laid over its scheme.** `[glass]` holds
  what a frame of glass has otherwise than the same theme's ordinary
  frame, with the tables of a frame under it (`[glass.active]`,
  `[glass.inactive]`), and `[light.glass]` what differs from that in
  the light scheme. They are laid over the scheme key by key as the
  schemes are laid over one another, so a theme's file changes one
  key of the glass as it changes one key of anything. What only glass
  has is the table `[glass.pane]`: how far what lies beneath is
  blurred and how its colours are strengthened, the sheen, the
  highlight, the light inside the edge, the warm ring and light, the
  two shadows, the grain, the buttons' glow and the shadow the boxes
  cast. A `pane` anywhere else is refused.
- **A frame of glass is a tint over a picture.** The tone's `fill` is
  the tint: a colour that covers in part. Under it lies a picture of
  what the screen shows behind the frame, blurred, its colours made
  stronger and lighter by the pane's numbers. Over it come the inner
  line, the highlight, the light inside the edge, the sheen and a
  grain that keeps the smooth fill from showing bands. The title has
  its shadow all around its letters, so that it reads over whatever
  shows through.
- **The blur is whole numbers, and the same on every machine.** The
  picture is brought to a quarter of its size by the mean of each
  four by four pixels, smoothed three times along each axis by the
  mean of a run of pixels, and read back between its points. Three
  such passes are near enough to the bell curve the design is drawn
  with that the two cannot be told apart behind a tint. No number in
  it has a fraction, so the test's machine and the system draw the
  same pixels.
- **What lies beneath is looked at for each strip, on one lattice.** A
  frame is kept as four strips around its window's pixels (ADR 0719),
  and nothing of what lies under the window itself can show. For each
  strip, the pixels under it and as far around as the blur reaches
  are drawn into a picture of their own from what the screen is drawn
  from. The quarter-size points of every strip's picture are counted
  from one corner, the frame's own, so two strips that meet have the
  same pixels where they meet and no seam shows.
- **It is looked at when what is there changed, and at no other
  time.** Before the screens are drawn, the frames of glass are gone
  through from the back to the front. For each, what the renderer
  knows the pieces under its strips by, how often each changed and
  where each lies, is compared with what the frame was last drawn
  over. Only a frame over something else than before is drawn again,
  and the frames in front of it then have it beneath them as it now
  looks. A desktop at rest looks at nothing, and with Basic frames the
  pass ends at its first line.
- **What reaches past the frame's box is drawn apart from it.** The
  shadow, the warm light and the warm ring lie outside the box, as
  four more pictures around it. They cover in part, are no part of
  the frame to the pointer, and do not change with what lies beneath.
- **An elevated program's frame lets nothing through.** It keeps its
  own colours and a fill that covers (ADR 0875): what marks an
  administrator's window must not take its look from what another
  program draws under it. It has the shadow of a frame of glass.
- **Menus, lists, notices and tips stay solid.** Their words are small
  and many, and they are read at once. With Glass they cast a soft
  shadow on every side in place of the rows of shadow below them.
- **A program that draws in its title bar is told the tint over the
  desktop's own colour** as the bar's tone (ADR 0876). It is the
  colour the bar is nearest to over most of what can lie beneath it,
  and one colour is all the notice holds.

## Alternatives

- **One blurred picture of the whole screen**, which every frame takes
  its part of. It is one pass over two million pixels for each change
  anywhere, where a frame's strips are some tens of thousands, and a
  frame would show the frames behind it only if the picture were made
  again after each of them.
- **One picture beneath the whole of a frame**, under the window too.
  Nine tenths of it is never seen. The strips' pictures on one lattice
  are the same pixels where they show.
- **The blur at full size.** Sixteen times the pixels to smooth for a
  picture that has no detail left in it.
- **The bell curve itself, in floating point.** It rounds differently
  from one processor's instructions to another's, and the tests would
  have to allow for a difference.
- **Looking again at every frame the screen shows.** Simple, and it is
  what a graphics processor's desktop does. On the processor it would
  cost a desktop at rest its rest.
- **Glass for menus and notices too.** They would be harder to read
  for nothing a person asked for; the design keeps them solid.
- **A scheme of its own for Glass.** Light and dark glass would be two
  more schemes and every theme would write all four. Glass is another
  way to draw a frame in the scheme a person has.

## Consequences

- A person chooses Glass with one key, and a theme that says nothing
  of glass has the built-in theme's glass in its own colours.
- A frame of glass costs the processor when what lies under it
  changes: its strips' pixels are drawn a second time and blurred. A
  video behind a frame of glass has the frame drawn anew for each of
  its pictures. The row `desktop_glass_move` of `ob bench --desktop`
  reports what a window of glass moved by the mouse takes for each
  motion, beside the same motion with a Basic frame; nothing gates
  it, and the rows with Basic frames are what they were.
- The pointer is the card's plane over all (ADR 0715) and is never
  beneath a frame.
- A window that lies over two screens has beneath its frame what the
  screen it is drawn for has there (ADR 0878), on the other screen
  too.
- The tests draw a frame of glass on their own machine, over the
  pixels they expect beneath it, and compare the screen with it pixel
  for pixel, as they do for every other frame.
- When windowd draws with a graphics processor, the blur can be a
  shader's and can follow every frame; the theme's keys stay what
  they are.
