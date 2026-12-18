<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1088. An app's own layout is two methods with no effects, and a view beyond its window uses the same layout

- Status: Accepted
- Date: 2026-12-18

## Context

Stacks, grids, wraps and splits cover most windows. Some arrangements
are an app's own: photos in columns of equal width, a radial menu, a
timeline whose items sit at their times. If an app could place children
by any code it liked, with effects and with its own order, it could also
scramble the reading order and the focus order, fail to mirror for
right-to-left text, and make layout cost depend on how often it is
called. The same views must also become other things than a window: a
picture, a paginated PDF, and, inside an app, a preview of a file the
app holds.

## Decision

- **A layout is a plain value with two methods.** `size` gets the room
  its parent allows and says how big the layout is; `place` gets the
  bounds it was given and places every child. Neither has effects: they
  read their fields, the room and the children (`Children::space` gives
  a spacing token's size in the person's theme), and nothing else, so
  DukUI may call them at any time and as often as a pass needs. An app
  uses a layout with `layout(..)` and gives a child a value of its own
  type with `.layout_data(..)`, read with `Children::data::<T>`.
- **Children are measured through DukUI.** `Children::measure` is kept
  for the pass, so asking twice with the same constraints costs
  nothing. A child asked under more than two different constraints in
  one pass fails a debug build; a release build lays it out anyway.
- **The order of the children is the reading order and the focus
  order**, whatever their places. A child that is not placed is not
  shown and is not in the accessibility tree.
- **Points are logical pixels from the layout's start corner**, so
  DukUI mirrors a layout for right-to-left text itself, unless
  `Layout::mirrors` returns `false`, as for a clock face.
- **A layout is tested alone** with `testing::layout_of`, which gives
  the places it chooses for children of given sizes, and in its window
  like any element.
- **Views beyond their window use the same layout.** Any view becomes a
  picture or a paginated PDF by the layout the window uses, and a file
  an app holds is previewed inside the app from the file service's
  snapshots, never by running the previewing app's code in the app.
  Layout lands with this decision; pictures and pages of views come in
  Phase 24, and previews inside apps in Phase 26.

## Alternatives

- **Layout by callback with free access to the widget tree.** Gives an
  app everything, including the means to hide a control from the
  keyboard or the screen reader.
- **Constraints only, with no layout of the app's own.** Leaves apps
  with the choice of an overlay of fixed places, which neither mirrors
  nor follows the text size.
- **Previewing a file by loading the program that opens it.** Runs one
  app's code inside another and widens what a file can do to the app
  that previews it.

## Consequences

- A layout cannot scramble the keyboard or the screen reader, and it
  mirrors for right-to-left languages with no code of its own.
- A layout places every child, so it suits up to a few hundred children.
  Lists and grids of thousands lay out only what is in view.
- A layout's methods run once per layout pass for the containers that
  changed, not once a frame.
