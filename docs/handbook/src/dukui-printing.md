<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Printing and PDF

A print job is something with pages: a text, a table, a picture, a view, or
one that you draw yourself. `cx.print` shows its pages to the person, who
chooses the paper and saves them. `pdf::write` gives the bytes of a PDF at
once. The pages are the same in both.

Dukovo drives no printer. What a person prints is saved as a PDF, which any
computer with a printer prints.

## Printing a view

A command marked `standard = Print` has Ctrl+P and the icon of Print:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:command}}
```

The job is handed over where the command runs, and the answer comes back as a
command:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:run}}
```

The view on the paper is an `Element<Static>`, which sends no command, so a
button in it does not compile. It is as wide as the paper between its margins
and goes on over the next page at the edge of a row, a paragraph or a list
item. `.keep_together()` keeps an element whole.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:sheet}}
```

`print::Text`, `print::Table` and `print::Picture` are jobs for a long text,
for rows with their headers over each page, and for one picture on a page.

## Pages of your own

A `PrintJob` says how many pages it has and draws one of them. DukUI calls it
on another thread, in any order: the page that the person looks at comes
first.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:labels}}
```

A page is measured in points, 72 to the inch. `painter.tagged` says what is a
heading, a list or a figure, for a program that reads the PDF aloud. The
other jobs do that by themselves.

## A PDF without printing

Call `pdf::write` in a task, since a long job takes a while:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:export}}
```

`Paper::default()` is the person's own paper: the one they chose in Settings,
or else Letter where that is sold and A4 elsewhere. The text of a PDF stays
text, so it can be searched, copied and read aloud.

## A picture of a view

`render::picture` draws a view without a window, for a thumbnail or a share:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:picture}}
```

## In a test

`print_dialog` gives what the app printed, and `render` draws one of its
pages, which `snapshot_image` compares with a picture kept beside the test.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/printing.rs:test}}
```

## Troubleshooting

- A test fails with "leaves "print" out of its `uses`": a command of your own
  that prints says `uses("print")` in its attributes.
- The print was canceled and no sheet opened: an AI client or a web page began
  the command, or the window has a sheet open already.
- The page is smaller than the window shows it: the view is wider than the
  paper. The sheet says by how much it was made smaller.

dukui-print(7) has the rest: every choice of paper, and the keys of the sheet.
