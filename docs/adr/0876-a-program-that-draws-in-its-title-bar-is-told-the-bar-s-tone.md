<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0876. A program that draws in its title bar is told the bar's tone

- Status: Accepted
- Date: 2026-11-29

## Context

A program may draw a part of its window's title bar (ADR 0720), and
the bar's own fill lies under that part (ADR 0862), so that a program
which leaves pixels see-through shows the window's colour without
knowing the look. That was enough for a ground. It is not enough for
what the program draws on the ground: the terminal's tabs have words
and edges of their own, pale ones, made for a dark bar. On the light
scheme's pale bar they could not be read, and on high contrast they
were grey on black.

ADR 0862 turned down telling a program the bar's colours: a gradient,
a colour for each state and an event for each change would be an
interface as wide as the theme. That still holds. What a program
needs is far less.

## Decision

- **`dukovo_title_bar_v1` is version 2, with one new event,
  `tone`**: the scheme (dark, light or high contrast), and two
  colours as 0xRRGGBB, the ground and the words.
- **The ground is one colour**: the bar's fill in the middle of the
  bar's rows, of the window a person works in. **The words are the
  title's colour** there. windowd has seen to it that the words read
  on the ground (ADR 0872). The bar of a window not worked in is
  quieter, and what reads on the ground reads there.
- **The fill still lies under the region.** The tone does not replace
  ADR 0862: a program draws nothing for the ground, and uses the two
  colours to choose its own words, edges and washes.
- **`tone` is sent before the first `bar` event**, and again when a
  value changes: another scheme, theme or window colour. A `bar`
  event and a configure follow each time, and the program draws as
  the tone says from the commit that answers the configure, with the
  frame that is drawn the new way.
- **A program that binds version 1 hears nothing new**, and a program
  of version 2 on a window server of version 1 binds 1 and draws as
  for the dark scheme. A scheme a program does not know is drawn as
  dark.
- **The terminal draws its tabs by the tone**: as before on dark;
  pale tabs with dark words on light; black tabs with whole white
  edges, the one in front edged in the accent, on high contrast. Its
  page keeps its own colours.

## Alternatives

- **The whole theme, or the bar's gradient.** Turned down in ADR
  0862, for the reasons there.
- **Only the scheme.** A program would have to guess a ground for a
  person's own window colour, and a pale yellow bar in the dark
  scheme is still a dark scheme.
- **A setting the program reads.** windowd.json is the person's file
  and windowd's; a sandboxed app cannot read it, and would not hear
  of a change.
- **The desktop portal's colour scheme.** That is for a program's own
  page, comes with the portals in a later release, and says nothing
  of a bar.

## Consequences

- The interface is three numbers. A look may change everything else
  about a bar without a program hearing of it.
- A program that ignores the event draws as it did, on whatever bar a
  person chose: toolkits get it right once, in the UI kit's tab bar.
- The protocol has its first second version: both sides bind the
  lower of the two they know.
