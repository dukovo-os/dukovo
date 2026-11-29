<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0877. The pointer's pictures are drawn from a set of drawings, and programs ask for a shape by its name

- Status: Accepted
- Date: 2026-11-29

## Context

windowd had five pictures of the pointer, an arrow and four pairs of
arrows for the edges of a window, each a table of marks in its code at
one size (ADR 0715). On a screen shown at twice the size the arrow
was magnified, pixel for pixel. A person could not make it larger,
which is the first thing asked for by anyone who loses sight of it,
nor give it another colour. A program that asked for a pointer by
name got the arrow, so the terminal showed an arrow over its text,
and a program that was busy could not say so.

The pointer's plane takes a picture up to 128 pixels wide on the
cards that have room (ADR 0715), and moving it draws no frame. Both
stay as they are.

## Decision

- **A set of pointers is a folder of drawings.** Each shape is an
  SVG file whose view box is 32 by 32, and `pointers.toml` says which
  file is which shape and which point of it points
  (`windowd-pointers(5)`). The drawings are the project's own.
- **Fourteen shapes**, by the names of the CSS `cursor` property:
  `default`, `pointer`, `text`, `wait`, `progress`, `help`, `move`,
  `ew-resize`, `ns-resize`, `nwse-resize`, `nesw-resize`,
  `not-allowed`, `crosshair` and `grab`. The corner dragged the other
  way is one drawing, mirrored.
- **The set `dukovo` is built into windowd**, and installed at
  `/system/resources/pointers/dukovo` to be looked at and copied. A
  set of a person's own, in `~/.config/windowd/pointers/NAME`, is
  laid over it shape by shape, as a theme's file is laid over the
  built-in theme (ADR 0870): a set with three drawings changes three
  pointers, and what is wrong in a set is said by its table and its
  shape and costs that shape alone. `pointer.set` names the set.
- **A picture is drawn at the size it shows at**, never magnified:
  `pointer.size`, from 24 to 64 points, times the zoom of the screen
  the pointer is on, up to what that screen's pointer plane has room
  for. resvg reads a drawing and tiny-skia draws it; a picture is
  drawn once for a size and kept.
- **The pointer has a colour**, `pointer.colour`: white with a black
  edge, black with a white edge, or yellow with a black edge. A
  drawing marks what takes the colour (`class="body"`, `"edge"`,
  `"core"`, `"dot"`), and a style sheet windowd gives with the
  drawing colours those parts. What a drawing does not mark keeps its
  own colours: the ring of a busy pointer, the red of what is not
  allowed.
- **Programs ask for a shape by its name** with `wp_cursor_shape_v1`.
  A name windowd has no drawing for gets the nearest in meaning
  (`grabbing` the open hand, `col-resize` the arrows left and right,
  `no-drop` what is not allowed), and any other the arrow. A program
  may still give a picture of its own, which shows as before.
- **A busy shape turns**: `wait` and `progress` have a part that
  turns about a point once in 1.1 seconds, in 24 pictures. Only the
  pointer's plane is given a new picture; no frame is drawn. With
  `look.motion` reduced the part stands still, and a desktop with a
  busy pointer is not woken.
- **windowd's own pointers are the set's**: the arrows over a
  window's edges, and the four arrows while a window follows the
  pointer.
- **The terminal asks for `text` over text a drag would select**, and
  for `default` over its tabs, its scroll bar and the text of a
  program that takes the mouse itself.
- **A drawing is read with nothing fetched**: a file or an address a
  drawing names is not opened, a drawing or a table over 256 KiB is
  refused, and a drawing's name is a file of the set's own folder.

## Alternatives

- **Xcursor files, one for each size.** The format programs on other
  systems load. It holds pictures, not drawings: a size between two
  of a set's is one of them magnified, a colour is another set, and
  a set of the project's own would be a build step that makes
  hundreds of pictures. A set of pointers exported as an Xcursor
  theme, for a program that loads one itself, is in
  `docs/deferred.md`.
- **Pictures drawn into the image when it is built.** No drawing
  library in windowd, and no way for a person to add a set or to have
  a size the build did not think of.
- **Paths in windowd's own code.** No file format to explain, and no
  set for anyone to make.
- **Any colour for the pointer.** A colour needs an edge that shows on
  every ground, and not every colour has one. Three that do are
  enough to find the pointer by; a person who wants another makes a
  set whose drawings carry their own colours.
- **Turning the busy ring in the scene.** The pointer would be drawn
  into frames, and every screen under it redrawn 22 times a second.

## Consequences

- windowd is linked with resvg and tiny-skia. Neither is given a
  font, and a drawing with words in it shows none.
- A program written to the toolkits' habit, a shape by its name,
  shows the person's pointers at the person's size. One that brings
  its own picture shows it as it is, at the screen's zoom.
- The hot point of the arrow is its tip, 4 across and 2 down in a
  picture of 32, not the picture's corner: the plane is put that much
  up and to the left of where the pointer is.
- A pen's tool can be given a shape by the same protocol; no pen is
  offered to programs yet, so nothing comes of it
  (`docs/deferred.md`).
- More sets to choose from, and a place to choose the pointer in, are
  in `docs/deferred.md`.
