<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Charts

You say how each item of your data is drawn, as a mark. DukUI chooses the scales, writes the
axes and the legend, lets the person read the values with the pointer and the keys, and tells
the chart to the screen reader.

## A chart, a number, a meter or a table?

| What the person wants to know | Show |
| --- | --- |
| How something went over time, or how a few things compare | a chart |
| One count, such as moves made or files left | `figure(label, value)` |
| How full or how high one value is in its range | `meter(value, range)` |
| Parts of one whole, at most a handful | `sector_mark`, with `.inner_radius(..)` for a ring |
| The exact values, to sort or to take along | a [table](dukui-lists.md) |

A chart of one number is a picture that has to be read. `progress::ring()` is no chart either: it
says that work goes on ([Long work and progress](dukui-progress.md)).

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/charts.rs:chart}}
```

## The marks

| Mark | It draws | An item gives |
|---|---|---|
| `line_mark` | a line through the items | `(x, y)` |
| `area_mark` | the same with what lies under it | `(x, y)` |
| `bar_mark` | a bar for each item | `(x, y)`; a number for x and words for y lay the bars flat |
| `point_mark` | a dot for each item | `(x, y)`, with `.size_by(..)` for a third value |
| `rect_mark` | a square for each item | `(x, y)`, with `.shade_by(..)` for how much |
| `sector_mark` | a slice of a pie | `(name, value)`; `.inner_radius(0.7)` makes a ring |
| `rule_x`, `rule_y` | a line at one value | the value |
| `band_x`, `band_y` | a shaded span | a range |

An x or y is a number, a date, a time, a duration, or words, and all marks of a chart have the
same type of x. A y of `None` is no reading: a line has a gap there, and the screen reader says
"no reading". Marks are drawn from the first to the last, and an `Option` or a `Vec` of marks is
one too.

`.series(name)` names a mark's items in the legend, and `.series_by(|item| ..)` makes a series
for each key. A series has a color, a shape and a dash of its own, up to eight; name the most
important first. Marks with the same name are one series, as a line and the dots on it. `.stacked()` puts bars or areas on one another.

## Data that changes

Keep the items in `Rows`, a list that a chart can tell apart from a changed one. Change it with
`make_mut`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/charts.rs:change}}
```

A view that shows the same `Rows` again reads no item twice. More than 20,000 items are read
beside the window's own work, so a chart of a million does not hold up typing. The functions you
give a mark of `Rows` may therefore capture nothing: put what they need in the item. A plain
slice works too, and is for a few items.

When the data changes, each bar, point and slice goes to its new place in a moment, and a line
bends to its new form. That needs nothing of you, and has each thing in the same place along as
before: give a chart as many items as it had. Another number of them shows at once, and so do
readings that come several times a second, and everything for a person who has less motion.

## What the person does

The pointer over the chart shows the values there, and sends nothing. `.selection(..)` is the
item that the person presses or goes to with the arrow keys, `.selection_range(..)` what they
drag across or extend with Shift, and `.on_activate(..)` a double press or Enter. Escape lets
go. Ctrl+T shows the data as a table, which the screen reader has as an action.

`.x_visible(..)` shows a part of a long chart. The person moves it with a drag or a sideways
wheel, and sizes it with `+`, `-`, and the wheel with Ctrl. `.overview()` adds a strip with all
of the data:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/charts.rs:part}}
```

## Axes and small charts

`.x_axis(Axis::x().title(..))` names an axis, `.format(|value| ..)` writes its values in your
words, and `Axis::hidden()` leaves it out. `.x_scale(..)` and `.y_scale(..)` set what an axis
runs over; left alone, it runs between round numbers around the data. `.compact()` draws the
marks alone, for a table's cell. `.sunken()` gives such a small chart a darker field with a line
around it, for a tile where it stands between a number and words.

`.describe(..)` says what the chart shows. Without it the screen reader is told the kind of
chart, what it runs over, and where each series is lowest and highest. Those
numbers do not say what they are of, so `dukovo check` advises it for a chart
without one.

## Right to left and less motion

The axis of values stays at the left and time runs to the right in every language. The words
around them mirror. For a person who has less motion, new data shows at once.

## Three faults people make

- **The chart shows old data.** Items were changed without `Rows::make_mut`.
- **A missing reading is drawn as zero.** Give `None` for it, and the line has a gap.
- **The screen reader hears only numbers.** The chart has no `.describe(..)` that says what they
  are of.
