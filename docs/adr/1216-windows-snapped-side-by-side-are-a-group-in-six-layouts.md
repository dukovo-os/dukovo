<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1216. Windows snapped side by side are a group, in six layouts

- Status: Accepted
- Date: 2026-12-23

## Context

Halves and quarters (ADR 0727) leave a wide screen with windows too wide to
read, and offer nothing between two and four. And windows that were snapped
side by side are used together: after a third window came in front, each of
the pair has to be found again by itself.

## Decision

- **A column of thirds is a zone** beside halves and quarters. The two lines
  where the thirds meet are splits of the desktop, at one third and two
  thirds until an edge is dragged, each third at least an eighth wide.
- **There are six layouts:** halves; two thirds and one third; three
  columns; quarters; one large and two stacked; a quarter, a half and a
  quarter. A screen offers those that fit its work area: three columns from
  1,920 points wide, the last from 2,560, and a screen that is taller than
  wide only halves, quarters and one large with two.
- **Three ways lead in:** the maximize button's picker; Super+Z, with a
  digit for the layout and a digit for the zone; and the snap bar, which
  comes down at the top middle when a dragged window stays within 48 points
  of the top for 150 milliseconds. Straight to the top edge still maximizes,
  and `windows.snap_bar` turns the bar off.
- **The other windows are offered for every free zone** of the layout.
- **Windows of a desktop in zones that do not overlap are a group.** A
  window that snaps joins it and takes the place of one whose zone it
  overlaps. One that is moved out, maximized, closed or taken to another
  desktop leaves it; a minimized one stays. A group of one is none.
- **The desktop shows a group as one preview** beside those of its windows,
  and showing the group brings all of them.
- **A group is kept with its windows' places** (ADR 0848), and is there again
  after a sign-in for the windows that are put back.

## Alternatives

- **Layouts a person draws, or a grid of any size.** It needs an editor and
  a way to choose among what was drawn, for what six layouts nearly always
  give.
- **Every layout on every screen.** Three columns of a small screen are too
  narrow for most programs, which then draw wider than their zone.
- **The snap bar at the first touch of the top edge.** A drag that means to
  maximize would open a choice instead; the wait and the strip below the
  edge keep the two apart.
- **Groups made by hand.** Snapping already says which windows belong
  together.

## Consequences

- Amends ADR 0727, whose zones are halves and quarters and whose picker has
  three layouts, and ADR 0848: the file of the places also keeps each
  window's group and the columns where the thirds meet. A file without them
  reads as before.
- A group is windowd's: desktopd is told its number with each window and
  asks to show it.
- A program with a least width can be wider than its third.
