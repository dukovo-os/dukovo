<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Drawing by hand

A canvas is for what no widget draws: a chart, a map, a clock's face, a game's
board. Try the widgets first, since they bring the keyboard, the screen reader
and the theme with them.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/canvas.rs:CanvasCx}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/canvas.rs:canvas}}
```

The function gets a `Painter`, whose origin is the canvas's top-left corner, and
a `CanvasCx`, which knows its size, the colors and the direction. Lengths are
logical pixels, as everywhere: the same picture is sharp on every screen.

## Shapes

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/layout/drawing.rs:RoundedRect}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/layout/drawing.rs:Line}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/layout/drawing.rs:Path}}
```

`fill` paints the inside of a shape and `stroke` its line. `Rect`, `RoundedRect`,
`Circle`, `Line` and `Path` are shapes, and a type of yours that implements
`Shape` is one too.

## Paint

A color is a paint, and so is a gradient:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/painting.rs:Paint}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/painting.rs:StrokeStyle}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/painting.rs:Shadow}}
```

`painter.clip`, `.transform`, `.opacity` and `.blend` take a closure and hold for
what it draws, so nothing has to be put back afterwards.

## Words

`cx.text(..)` draws a line of text at a point. To center a label or to keep two
apart, measure first: `cx.layout_text(text, &style, None)` gives a layout with its
size, and `cx.draw_text` draws it. Take the words from `t!` and
[`format`](formats.md) as elsewhere.

## Colors

Draw with `cx.color(Token::Accent)`, not with fixed colors. The picture then
follows the scheme by itself. In high contrast, `cx.high_contrast()` is true, and
two things that differ only in color must differ in shape or have a word.

## When it is drawn again

A canvas is drawn again each time its component's view is. `.redraw_when(&key)`
draws it only when `key` changed, which is worth it for thousands of shapes.
Prepare what is costly in `run` or in `compute`, and only draw in the closure.

For something that moves, ask for the frames while it does, and for none while it
stands still:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/time/frames.rs:Frame}}
```

`subscriptions` returns `frames(GlobeCommand::Turn)` as long as the globe turns.
Work with the frame's time, never with a count of frames: screens run at 60, 120
or 144 of them each second. [Motion and sound](motion.md) has more.

## A canvas that answers

`.on_pointer` turns what the mouse, a finger or a pen does into commands, and
`.on_key` the keys. What the screen reader finds is up to you: each thing in the
drawing is a node with its place, its role and its name.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/canvas.rs:CanvasNode}}
```

A canvas that is one picture, such as a chart, is described as a whole:
`.describe(t!("downloads-chart"))`. Say what it shows: "Downloads by month. March
is highest."

People who use the keyboard need a way to all that the pointer can do. A button
beside the canvas or a [command with a shortcut](../../handbook/src/dukui-commands.md)
is enough.

## Test it

A node is found by its role and name, as a button is:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/drawing/canvas.rs:fn a_stop_added_to_the_map_can_be_found}}
```

A [golden image](../../handbook/src/dukui-testing.md) catches a drawing that went
wrong. The [Clock sample](page:samples/clock) is a whole app with a face drawn by
hand.

## Troubleshooting

- **Nothing shows**: a canvas has no size of its own. Give it `.width` and
  `.height`.
- **It runs past its edge**: draw within `cx.size()`. A canvas does not clip.
- **It is mirrored, or should be**: a chart's axis or a map keeps its direction in
  every language with `.keep_direction()`. Something that points along the text
  asks `cx.right_to_left()`.
