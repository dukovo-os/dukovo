<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The editor of code

`code_editor(&document, make)` is an editor of a `TextDocument` for code and
other text whose lines count: the same control as `text_editor(..)`, in the
font whose letters are all as wide, with what follows. It stays as quick in
100 MB as in a page, as it lays out and looks at what is in view alone. The
gallery's page "Editor of code" has all of it:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/source.rs:editor}}
```

| Method | What it adds |
| --- | --- |
| `.decorations(&decorations)` | Colors, grounds, wavy lines and boxes on ranges of the text |
| `.diagnostics(&diagnostics)` | Mistakes, warnings and notes, each with its words and the commands that mend it |
| `.about(method)` | What the app says of the word the person rests on |
| `.line_numbers(true)`, `.gutter(&marks)` | Line numbers, and signs beside lines with a command each |
| `.folds(&folds)` | Parts that fold: by indentation, or as the app says |
| `.wrap(true)` | Lines wrapped with their indentation; without it they scroll across |
| `.indent(..)`, `.indents_after(..)`, `.pairs(..)`, `.comments(..)`, `.lists(true)` | What Tab, Enter, brackets and Toggle Comment do |
| `.show_spaces(true)` | A dot in each space and an arrow through each tab |
| `.letter_size(px)`, `.taller_lines(times)`, `.proportional(true)` | Letters and space between lines as the person reads best, and the font of the interface for text that is no code |
| `.on_select(make)` | What tells the app where the cursor is and what is selected, for a foot that says so |
| `.on_scroll(make)`, `.follow_end(follow, make)` | What tells the app where the text is, and keeps a log's end in view |

## Marks

The app makes `Decorations`, `Diagnostics`, `GutterMarks` and `Folds` for the
document as it is when it looks at it, keeps them in its state, and gives
them to each view, which costs nothing. It need not make them again with each
key: the editor moves the marks with their text until new ones come, also
where the app looks at the text on another thread and answers late.

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/source.rs:look}}
```

F8 and Shift+F8 go from one diagnostic to the next, and the screen reader
says each as the cursor comes into it. Ctrl+F1 shows the card of the place
the cursor is at, as resting the pointer there does.

## Finding

The find bar is part of the editor, and the app does nothing for it. Ctrl+F
opens it, Ctrl+H with Replace, and F3 and Shift+F3 go from match to match,
with the bar closed too. Replace All is one edit and one step of undo.

A pattern is written as Rust's `regex` crate has it, and no pattern can make
the editor hang. `^` and `$` are the ends of a line. In what replaces a match,
`$1` and `${name}` are what a group found, `\n` is a line break and `\t` a
tab. A match that is longer than 64 KB can be passed over.

Ctrl+G goes to a line: `12`, or `12:5` for a letter in it.

## What does not show

A space of no width, a sign that turns the order of the letters around, and
other characters that do not show always have a small mark in code, whose
name is on a card and is said as the cursor comes to it. So a text reads as a
program reads it. The document keeps the characters as they are.

## The keyboard

Tab indents, so it does not leave an editor that can be changed: F6 does. The
arrows with Ctrl and Shift move whole lines. Every command is in the command
palette and can have another shortcut.

## The colors of code

What finds the colors of code is in `dukui-code`, a crate that the SDK brings
beside `dukui`. An app names it in its `Cargo.toml` by the version that its
`dukui` has, in a line written by hand: `cargo add` would look for it on
crates.io. The crate has no grammar in it: a program of the system's reads the
code, in a process that holds nothing but a socket to the app.

## Code in a text to read

`CodeColors` gives the code in a [`rich_text`](dukui-text.md) the same colors,
each block in the language that its writer named:

```rust
let colors = self.colors.clone(); // CodeColors::new(&self.text, draw)
rich_text(&self.text).code_colors(move |block, range| colors.of(block, range))
```

`draw` is called when the parser has said more: it sends the app a command,
after which the app shows the text again.

## The colors of a text once

`colors(name, &document)` is a task that ends with the colors of a whole text
that nobody edits, in the language of the file `name`, as `Decorations` for an
editor or for a side of a [`diff_editor`](dukui-versions.md):

```rust
cx.spawn(colors("src/main.rs", &self.text), Command::Colored);
```

Two of them at a time, one for each side, are read by one parser, which forgets
a text when its task ends or is canceled with the page that began it. A text
over 20 MB, one in no language that has a parser and one that takes too long
come back plain. The parser stays for 20 seconds after the last text, so many
files one after the other need only one.

`structure(name, &document)` and `names(name, &document)` are tasks of the same
kind, for a program that has to know more of code than its colors: the lists of
a text, with whether their order has a meaning, and the names that it defines
and uses. [Bringing two versions together](dukui-versions.md#a-merge-of-two-versions)
takes both. They are empty where there is nothing to tell.
