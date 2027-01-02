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

Room that is not the same on each side is an `Inset`: `Inset::vertical(4.0).horizontal(8.0)` has 4
above and below and 8 at both ends of the line, and `.start(20.0)` sets one side of it. `.height_of(other)` has an
element as high as another one would be, with letters of any size. `row_ends(start, end)` puts two
parts at the ends of a line, and the second beneath the first where the line is too short for
both, as with large text. `first_fit([whole, shorter, shortest])` shows the first of several
versions of a part that has room, as a strip of tools whose words leave in a narrow window. It goes
by how long the words are in the person's language, which a width written in the code does not.

## Grids

`grid` takes the column widths, then rows of cells that line up.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:grid}}
```

`grid_auto` fits as many equal columns as there is room for. `wrap` starts a new row when one
is full, and `stack!` lays elements over one another. `facts([(label, value), ..])` lists what is
known of something: labels in one column, what they say in the other. `button_row!` has
the buttons that end a form, the default one first. It puts
them in the desktop style's order at the line's end, and one under the other
where the line is too short for all of them, as a dialog does with its own.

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
`system::is_full_screen()` says whether the window has the whole screen; the
view is built again when it goes there or comes back.

While the keyboard on the screen lies over the foot of a window, the content is
laid out in the room above it, and what the person types into is
scrolled into that room and back again when the keyboard goes. A dialog goes
above the keyboard and comes back, and a menu or a list that opens meanwhile opens clear of it. A
view does nothing for this. One that wants to know reads `system::insets().bottom()`, the
logical pixels covered. In a test, `app.set_keyboard_inset(300)` covers as much
and `app.set_keyboard_inset(0)` leaves it.

Where a page picks its columns by its room and scrolls, put `scroll` inside of
`responsive`: a closure that makes the columns for the `Room` it is handed gives them
back in a `scroll`.

With `scroll` around `responsive`, the scroll bar takes from the room: two columns
that fit without a bar become one that is too tall, which brings the bar, and the
page goes from one to the other.

`Room::scale()` is how many device pixels a logical pixel is, the display's scale
times the text size, as `cx.scale()` has it on a canvas. A board whose tiles begin on
whole device pixels is laid out by it, and the presses, the canvas and the screen
reader's nodes then take one and the same place for a tile:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:tiles}}
```

## A window of pages

Settings, statistics and a guide are pages beside a list of them.
`nav_pane(&open, make, rows)` is the list, and `.beside(page)` puts the page that
is open next to it. The page scrolls by itself, begins at its top when another one
opens, and has the room at its sides that a page has. In a narrow window a
combo box above the page stands for the list.

A list of many pages in groups takes `.one_group_at_a_time()`: a press on a
group opens it and closes the one opened before, its arrow (or Right) keeps it
open, and a letter goes on to the next row that begins with it.
`.on_middle_press(Cmd::Another)` sends a command for the value of the row
that the middle button presses, as to open its page in a window of its own.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/walks.rs:pages}}
```

A tool with a head and a long page, as Help is, is made of these parts:

- Its head is a `row!` with `.extend_glass()`, so it stands on the glass of the
  window's frame: `button(command).ball()` for Back and Forward,
  `address_bar(icon, &path, make)` for where the person is, and a `search_field`
  with `.magnifier_at_end()`.

  ```rust
  {{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/navigation.rs:address_bar}}
  ```

- Below it, `nav_pane(..).beside_filling(page)` gives the page all the room beside
  the pane, and the page scrolls itself. A `rich_text`, a list or a table with
  `.height(Length::Fill)` lays out only what is in view there. In a `.beside(page)`
  it has no height to fill.
- `.apart()` on a row leaves room above it, for groups that need no title, and
  `.count(254, words)` shows a number at its end.

A page that scrolls and stands by itself has the same room at its sides with
`scroll(page).around(Inset::page())`. `divider()` draws the line between a page and
the buttons under it.

## Numbers and days

What an app counts reads the same in every app with these:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/walks.rs:week}}
```

- **`week(day).marked(days)`** is the week that `day` is in, with its days marked
  that count. It begins with the first day of the person's week, and
  `system::week_of(day)` gives its seven days in that order.
- **`figure(label, value)`** is a number with what it counts, and `.tile()` puts it
  on a tile. A screen reader reads both as one.
- **`outcomes(went_well, letter, description)`** shows how the last ones went, the
  oldest first. Each that went well has the letter, so it takes no eye for color.
- **`facts(rows).at_ends()`** has the labels at one end and the values at the
  other, as on a receipt.
- **`line_box([box_line(words), ..])`** shows lines in one box with a hairline
  between two, for what was done or who may do something. A line has an `.icon(..)`,
  something `.before(..)` it such as a time, columns `.beside(..)` its words and a
  control `.at_end(..)`. The columns line up in all lines, each as wide as the
  widest thing in it, and go under the words where the box is narrow. A line that
  is `.chosen(true)` is on the selection, and `.on_choose(command)` lets a press
  beside its controls, Enter and Space choose it, and the up and down arrows go to
  the next such line. Give each a `.key(..)` when lines come and go.
- **`link(command).caption()`** is a link in small words, for the end of a caption
  that says something and leads to it: "36 times this month. See each".
- **`button(command).pill(icon)`** has round ends and small words, for one of
  several ways on from a page, in a `wrap(..)`.

`shelf(title, cards)` is a titled row of cards that moves sideways, for the few worth showing
first, and `.see_all(command)` adds the link to the rest. The row is one stop for Tab, the arrows
move along it, and another Tab goes to the buttons in the card. Two fingers move it sideways, and
where more cards wait on a side, a button there shows them:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/walks.rs:shelf}}
```

Thousands of cards in sections are a `grid_list` with `.sections`, which draws only what is seen.

`pager(index, count, make, Self::page)` shows one of several pages, such as an app's pictures,
with a button at each side and, with `.dots(true)`, a dot for each, or "Page 3 of 50" where the
dots are too many. The arrow keys and a swipe sideways turn the page as well. The method is called
for the page shown alone, and the component keeps the index. When fewer pages are left than the
index says, the pager shows the last one and sends `make` with it:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/walks.rs:pager}}
```

`zoomable(content, &view, make)` shows a picture, a map or a page as it fits and lets the person look
closer. The component keeps the view, a `Transform`, and `make` takes the next one, so a button, a
script or an AI client zooms by the same command. Everything a person expects works by itself: Ctrl
with the wheel zooms about the pointer, a double press zooms to the place and back, Zoom In, Zoom Out
and Actual Size do it from the keyboard and the menus, and a drag, two fingers and the arrow keys move
what is larger than its room. It never shows empty room beside a picture that could fill it, and it
draws a picture anew for the size it shows at, so that a photo gets sharper as one comes closer.
`.scale_range(1.0..=16.0)` says how far it goes:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/poster.rs:zoomable}}
```

In a pager the picture moves first, and the page turns where the picture is at its edge.

`picture_compare(&old, &new, &view, make)` shows what a change did to a picture. As it is, the two
stand beside each other, the old one where reading starts: on the left, or on the right in a window
that reads from right to left. `.slider(at, make)` lays one over the other with a line that the person drags
or moves with the arrow keys, and `.difference(found)` paints what differs over the quiet new picture
and says how much that is. Both pictures have one scale and one corner, so that a picture that grew
looks larger, and both zoom together as a `zoomable` does, by the view that the app keeps. What differs
takes time to find, so the app asks for it in a task,
`cx.spawn_compute(move || PictureDifference::of(&old, &new), Compared)`, and gives `None` until it is
there. Pictures that cover more than 64 megapixels together are not compared, and the control says so.

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/containers.rs:compare}}
```

`full_view(content, close)` shows something as large as the window until the person presses Escape or
the button of `close`. It goes on top of the page in a `stack!`, and nothing under it is in reach
meanwhile. With `.opens(command)` a pager sends that command when its page is pressed, which is how a
row of pictures opens large:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/poster.rs:full_view}}
```

What lies over the picture in a `zoomable` zooms with it. A canvas there draws in the picture's own
points at any zoom, and its pointer events come in the same points, with every point that a pen
reported, so a mark stays where it was drawn. `mark.is_near(at, 8.0)` says whether a press at `at`
meets a line, and `shape.contains(at)` whether it is in a filled shape. `crop_frame(part, make)` over
the picture is the frame that says which part to keep: it has a handle on each corner and edge, the
arrow keys move it, with Shift its right and lower edge, and the screen reader reads and sets the four
edges. The part is a `Rect` in the picture's points:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/markup.rs:crop_frame}}
```

`text_table(titles, rows)` is a table of a few rows to read, with nothing to select
and nothing to sort. What is under the first title begins its line, and the other
columns end theirs. In a narrow room the widest columns give way, and their words
wrap. `.as_text()` gives it for the clipboard, where a spreadsheet
takes it as cells:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/walks.rs:table}}
```

Lists that are long or that the person sorts are a `table`, as
[Lists, tables and trees](dukui-lists.md) has it.

## Text styles

Text takes a style by name, not a font size, so it follows the person's text size.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/layout.rs:text}}
```

`.title()` is the head of a page, `.large_title()` the name of an app on its first
page, `.heading()` the head of a section and `.subheading()` one of a part of it.

`.max_lines(n)` cuts long text after `n` lines, and `.single_line()` keeps it to one.
`.color(token)` draws it in a color of the theme, such as `Token::Bad` for what cannot be. Say it
in the words too, since many people do not see the color. For what the text says, see
[Words and languages](dukui-words.md).

## Small round labels

`badge(words)` sets a few words in a pill, such as "today" beside a day. It is
muted until `.tone(..)` gives it the accent or the color of success, caution
or danger; the words say it too, since not everyone sees a color.

## Over a dark picture

A photo, a video or a night sky stays dark in the light scheme, and words on it
have to be light there too. `.scheme(Scheme::Dark)` draws an element and all in it
in the dark scheme, whatever the person's: words, controls, plates, the focus ring,
and the menus and popovers that open from it. In high contrast it stays high
contrast. What a panel of the desktop opens, such as a menu of the taskbar, lies
over the screen and stays in the person's scheme.

It draws no ground of its own. A canvas in it hears of the scheme by
`cx.scheme()`, and a game's loop by `frame.theme()`; `system::scheme()` is the
person's.

## Troubleshooting

- A column is only as wide as its text: give it `.width(Length::Fill)`.
- Content is cut off at the bottom: put it in a `scroll`.
- A split forgets its sizes: give it an `.id`.
