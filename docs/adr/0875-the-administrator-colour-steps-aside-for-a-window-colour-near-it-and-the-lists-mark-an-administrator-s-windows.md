<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0875. The administrator colour steps aside for a window colour near it, and the lists mark an administrator's windows

- Status: Accepted
- Date: 2026-11-29

## Context

A window of a program that runs as an administrator has a frame in a
colour of its own, amber, with a shield and the word Administrator in
its bar, so that a person can tell what they type into (ADR 0843).
That worked while every other frame was blue. A person may now choose
any window colour (ADR 0872), amber among them: every window would
then look like an administrator's.

The list of windows (Alt+Tab) and the list offered beside a snapped
window showed an administrator's window as any other: an icon and a
title.

## Decision

- **An administrator's frame is never turned** by the window colour.
- **When the chosen window colour is near the administrator colour,
  the administrator colour steps aside**: the scheme's
  `[elevated-alternate]` table, a violet in the built-in theme, is
  laid over `[elevated]`. Near is: both colours have a hue to speak
  of, and the two hues lie within 50 degrees of one another. The
  colour compared is the line of the administrator frame, which is
  its colour at its fullest in every scheme.
- **The alternate changes the colours and keeps the marks**: the
  shield and the word are where they were.
- **The lists mark an administrator's window**: the shield stands in
  the icon's place and the word ADMINISTRATOR at the row's end, in the
  colours the frame's word has. On the row that is chosen, where the
  word would not read on the row's fill, it takes the colour of the
  row's key hint.
- **High contrast takes no window colour** (ADR 0871), so nothing
  steps aside there: an administrator's window has a double ring in
  its own accent, with the shield and the word.

## Alternatives

- **Refuse amber as a window colour.** A person's choice refused for
  a reason they cannot see, and `#RRGGBB` would need a rule for
  "too near" all the same.
- **Mark by the shield alone and let the colours meet.** The colour
  is what a person sees first, from across the room.
- **A second fixed administrator colour chosen by the person.** One
  more setting whose only right answer is "not like the other one".

## Consequences

- With any window colour, an administrator's window is told apart by
  its colour, its shield and its word, in the frame and in the lists.
- A theme's maker draws the administrator frame twice in each scheme
  that takes a window colour.
- A person who changes the window colour across the 50 degrees sees
  the administrator's frames change from amber to violet. Both say
  the same thing in the same place.
