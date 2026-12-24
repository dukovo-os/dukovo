<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Layout and text

A view places elements in columns, rows and panes. Sizes are in logical
pixels, and the whole layout mirrors in a language read from right to
left. The gallery, dukui-gallery(1), shows the widgets in place.

## Columns, rows and spacing

`col!` stacks its children down and `row!` places them along the reading
direction. A child may be an `Option`, and `None` takes no room.

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/window.rs:component}}
```

- `.spacing(..)` is the gap between children and `.padding(..)` the room
  around them. Both take a step of the spacing grid: `Space::Related` for
  things that belong together, `Space::Margin` for a window's edge.
- `.width(Length::Fill)` and `.height(Length::Fill)` take what is left.
  `.min_width(px)` keeps a column from getting narrower.
- `spacer()` pushes what follows to the end.

`grid`, `grid_auto`, `wrap` and `stack` cover grids, rows that wrap and
elements laid over one another.

## Splits and scrolls

`split![a, b]` puts panes side by side with handles the person drags. A
pane made with `pane(content)` may have a `.min_width(..)`, a `.title(..)`
and be `.collapsible()`. In a compact window a split shows one pane at a
time. Name it with `.id(..)` so that its sizes are kept.

`split![a, b].down()` puts the panes one under the other, where each goes by
its `.min_height(..)` and `.height(..)`. A pane that `.fits()` is as large as
what it holds until the person moves its handle, and never smaller: a row of
details under a list, which can be pulled up to show more.

`scroll(content)` scrolls what does not fit. A list, table or tree scrolls
by itself and needs no `scroll` around it.

## Adaptive layout

`adaptive(compact).regular(..).expanded(..)` picks a method of the
component by the room the element is given, not by the window, so a narrow
pane in a wide window is compact. `responsive(method)` hands the method
the `Room` itself, and `system::size_class()` gives the window's class.

## Text styles

`text(..)` takes a style by name, not a font size, so it follows the
person's text size:

```rust
use dukui::prelude::*;

fn summary<C: 'static>(count: usize) -> Element<C> {
    col![
        text(t!("summary-title")).heading(),
        text(Text::data(&count.to_string())).caption().single_line(),
    ]
    .spacing(Space::Related)
}
```

`.max_lines(n)` cuts long text after `n` lines.

## Translated text

`t!("id", name = value)` looks up a Fluent message in
`i18n/<language>/*.ftl`, checked at compile time against `en-US`, with its
arguments. `Text::data(..)` wraps the person's own words, which are never
translated, and `Text::verbatim(..)` fixed words that are the same in
every language. `format::date`, `format::time` and their neighbors write
dates and numbers as the person's settings say.

## Troubleshooting

- A column is as narrow as its text: give it `.width(Length::Fill)`.
- The build says a message is missing: add it to the `en-US` file.
- A translation does not fit: try the test languages from the
  [inspector](dukui-inspector.md)'s Switches panel.
