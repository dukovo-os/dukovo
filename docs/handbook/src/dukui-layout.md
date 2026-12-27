<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Layout

A view places elements in columns, rows and panes, and DukUI sizes them. Sizes are in logical
pixels, so they follow the screen's scale, and the layout mirrors in a language that is read
from right to left.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:columns}}
```

## Columns, rows and spacing

`col!` stacks its children and `row!` places them along the reading direction. A child may be
an `Option`, and `None` takes no room. `.spacing(..)` is the gap between children and
`.padding(..)` the room around them. Both take a step of the spacing grid: `Space::Related` for
things that belong together, `Space::Margin` for a window's edge. `Length::Fill` takes the
room that is left, `.min_width(..)` stops a column from getting narrower, and `spacer()` pushes
what follows to the end.

Room that is not the same on each side is an `Inset`: `Inset::of(4.0, 8.0)` has 4 above and below
and 8 at both ends of the line, and `.start(20.0)` sets one side of it. `.height_of(other)` has an
element as high as another one would be, with letters of any size. `row_ends(start, end)` puts two
parts at the ends of a line, and the second beneath the first where the line is too short for
both, as with large text.

## Grids

`grid` takes the column widths, then rows of cells that line up.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:grid}}
```

`grid_auto` fits as many equal columns as there is room for. `wrap` starts a new row when one
is full, and `stack!` lays elements over one another. `facts([(label, value), ..])` lists what is
known of something: labels in one column, what they say in the other.

## Splits and scrolls

`split!` puts panes side by side with handles the person drags. `pane(content)` may have a
`.min_width(..)` and a `.title(..)` and be `.collapsible()`. With `.compact_pane(pane, make)` a
compact window shows one pane at a time, with Back to the pane before it. Give a split an
`.id(..)` so that its sizes are kept.

`split![a, b].down()` puts the panes one under the other, where each goes by its
`.min_height(..)` and `.height(..)`. A pane that `.fits()` is as large as what it holds until the
person moves its handle, and never smaller: a row of details under a list, which can be pulled up
to show more.

`scroll(content)` scrolls what does not fit. A list, table or tree scrolls by itself.

## Adaptive layout

`adaptive(..)` picks a method of your component by the room the element gets, not by the size
of the window, so a narrow pane in a wide window is compact.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:adaptive}}
```

`.expanded(..)` adds a third layout. `responsive(method)` hands your method the `Room` itself,
and `system::size_class()` gives the window's class.

## Text styles

Text takes a style by name, not a font size, so it follows the person's text size.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:text}}
```

`.max_lines(n)` cuts long text after `n` lines, and `.single_line()` keeps it to one.
`.color(token)` draws it in a color of the theme, such as `Token::Bad` for what cannot be. Say it
in the words too, since many people do not see the color. For what the text says, see
[Words and languages](dukui-words.md).

## Troubleshooting

- A column is only as wide as its text: give it `.width(Length::Fill)`.
- Content is cut off at the bottom: put it in a `scroll`.
- A split forgets its sizes: give it an `.id`.
