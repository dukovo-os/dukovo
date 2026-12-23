<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1238. The window's frame goes on under a program's header

- Status: Accepted
- Date: 2026-12-23

## Context

The desktop's design draws the window of files with a header of glass: the
title bar with its tabs, the row with Back, Forward, the address and the
search below it, and the window's sides are one piece, and the page
begins under them with a line of its own. windowd draws the frame
(ADR 0720), and a program drew nothing of it but what it put in the
region of a shared title bar (ADR 0862). Below the bar the window's
content began, with the line around it, and a see-through pixel there showed
what lies behind the window.

A program could draw such a header itself: the bar's fill, its bright
edge, its color for the window in front and for one behind it, in each
look and each window color, in the same frame as windowd changes them. That is
the copy of windowd's theme that ADR 0862 kept out of programs.

The second half was DukUI's: `.title_bar(..)` was kept and drew nothing, so
no app but the terminal, which speaks the protocol itself, had tabs in
its bar.

## Decision

- **`dukovo_title_bar_v1` is version 4, with `set_glass(rows)`:** the
  frame goes on under the first `rows` rows below the bar, as wide as the
  window. windowd draws its frame there behind the program's surface, as
  it draws the bar under the region of a shared one, and the ring and the line
  around the content go around what lies below. It holds from the next
  commit, in both modes of the bar, and is not more than the window
  has. A window that fills its screen has no frame, and shows what
  it draws.
- **The program is not told what it looks like.** A see-through pixel shows
  it. What is written on it takes its color from the tone the program
  hears already (ADR 0876), since the header is the bar's own piece.
- **`share` takes `keep_full` back.** Whether an app has something for the bar
  changes while its window is open: tabs come with the second folder and go
  with it.
- **DukUI asks by the view, not by a call.** An element with
  `.extend_glass()` that begins at the window's top and is as wide
  as the window gives the rows, after each layout. The content of
  `.title_bar(..)` is laid out in the room windowd leaves of the bar, on its lower
  edge; where it does not fit, as at twice the text size, or where the person
  turned shared bars off, it is a strip at the window's top, and the
  bar stays windowd's.
- **What no control takes stays the title bar's.** A drag there moves the
  window, two presses maximize it, and the secondary button opens the window's
  menu, by the requests xdg-shell has for them.

## Alternatives

- **A blurred or see-through header through the client's own blur of what is
  behind.** It would show another picture than the bar beside it, and its cost
  is a pass over the screen for each frame of the program.
- **The hint `glass` with a height.** Hints say what a window is, and windowd
  is free to draw nothing for them; this is a part of the picture, which has to
  change with the commit whose content is drawn for it.
- **A region of any shape.** The ring and the line would have to follow it,
  and no design asks for more than a header.

## Consequences

- Atlas's tabs, address and search lie on its window's frame in every
  look and window color, and follow a change of either with no frame of
  Atlas's.
- One more piece is drawn for a window with such a header, a few rows as wide
  as the window, and only when the frame changes.
- A program of version 3 or before sees no change.
