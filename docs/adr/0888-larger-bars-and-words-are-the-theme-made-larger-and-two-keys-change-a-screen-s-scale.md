<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0888. Larger bars and words are the theme made larger, and two keys change a screen's scale

- Status: Accepted
- Date: 2026-11-29

## Context

A person who sees poorly, or who points with an unsteady hand, needs
two different things made larger. One is what the desktop draws
itself: a title to read, and a bar and its buttons to hit. The other
is everything, the programs' own content too.

The desktop has a scale for each screen already (ADR 0725), which
makes a point of the desktop more of the screen's pixels and which
programs are told, and it draws its own frames, menus and notices
from a theme whose lengths are in points (ADRs 0870 and 0878). The
consoles have three sizes of text by the words normal, larger and
largest, and change them with Ctrl+Alt+Plus and Ctrl+Alt+Minus (ADR
0325).

## Decision

- **`look.size` makes the theme larger, not the screen.** It is
  `normal`, `larger` or `largest`, the consoles' words. Every length
  of the theme and the size of every text in it is taken times one,
  four thirds or five thirds, to the nearest whole point: a bar of 36
  points is 48 or 60, and a title of 15 is 20 or 25. The bars, their
  buttons and marks, the borders, the menus, the lists, the notices
  and the tips grow together, so that the design keeps its
  proportions. What a program draws in its window is the program's
  and stays as large.
- **It comes before the zoom.** The larger theme is a theme in points
  like any other, and is drawn for a screen's pixels as ADR 0878 has
  it, with whole pixels for its lines at every scale. A window's
  content is as many points as it was, in a frame that takes more
  room around it.
- **Ctrl+Alt+Plus and Ctrl+Alt+Minus change the scale of the screen
  the pointer is on,** by a quarter each time, from one to three. They
  are the consoles' keys for the same wish. The plus is the key of
  the equals sign with or without Shift, or the number pad's. A screen
  whose settings give it a scale above three keeps that until the
  person steps down from it.
- **The scale they set is kept as the person's own setting:**
  `screens.<key>.scale` in their `windowd.json`, where the key is the
  monitor's maker and model, so that it follows the monitor to any
  plug. If the entry by the screen's name sets a scale already, that
  one is written, since it is read over the monitor's; so it is for a
  monitor that says no name.
- **Programs are told as for any change of scale,** and the screens
  are arranged anew before the next frame: a screen at a larger scale
  is fewer points across, and its neighbors keep their sides to it.
- **A window comes back to its place.** A window on a screen whose
  area changes is put as far across and down it as it was (ADR 0725),
  to a whole point, and a second change reckoned from that point
  would leave it a point off where it began. The window server keeps,
  for a window it carried and the person has not moved since, where
  it was before, and reckons each further change from there: a step
  up and a step down end where they started.
- **What the keys did is said** to a screen reader, as "Scale 125
  percent", also when the scale was at its end and stayed.

## Alternatives

- **One setting for both.** A person who wants a larger bar to hit
  does not always want every program's content larger, which costs
  room on a small screen; and the scale alone cannot make a bar
  larger than the text of a program beside it.
- **Scaling the frames' pictures.** Lines would blur and letters
  would not be shaped for their size. Making the lengths larger and
  drawing anew costs nothing more than a change of theme does.
- **Any factor, as a number.** Three sizes are few enough to test
  each, and they are the three the consoles have.
- **Keys of the magnifier for the scale.** The magnifier shows a part
  of a screen for a while; the scale is how the screen is, and is
  kept by monitor. They are separate keys for separate things.

## Consequences

- The keys write an entry under `screens` that the person may never
  have written themselves. It is one key of one entry, and what else
  the file holds is kept as it was.
- At a scale between whole numbers a program that draws at a whole
  scale is drawn smaller by the desktop, as at any such scale set in
  the file.
