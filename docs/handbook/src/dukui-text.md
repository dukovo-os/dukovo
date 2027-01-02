<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Rich text

`rich_text(&text)` shows a text to be read: headings, lists, quotes, notes,
code and tables, as one page. Help, the descriptions in a store and the
answers of an assistant are such texts. The gallery's page "Text to read" has
all of it:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/reading.rs:reading}}
```

## `rich_text`, `text` or `text_table`?

| What there is to show | Use |
| --- | --- |
| A label or a sentence of your own | `text(..)` |
| A page with headings, lists or links, or words that came as Markdown | `rich_text(..)` |
| Some tens of rows of words and numbers to read and copy | `text_table(..)` |
| Rows that the person sorts or chooses, or thousands of them | a [table](dukui-lists.md) |

## The text

A `RichText` is a value: it is cheap to clone, equal when it says the same,
and goes into a command, a stored model or JSON. It comes from Markdown or
from a builder:

| Call | What it does |
| --- | --- |
| `RichText::from_markdown(source)` | Reads CommonMark with tables, tasks, struck words and notes (`> [!NOTE]`) |
| `RichText::from_markdown_mapped(source)` | Tells also which lines of the source each block came from |
| `RichText::builder()` | Begins an empty text to add blocks to |
| `text.to_markdown()`, `text.to_html()`, `text.to_plain()` | Writes it |
| `text.outline()` | Its headings, each with the name that a link to it has |

Reading never fails. HTML in the source stays text and never runs; only the
tags `<b>`, `<strong>`, `<i>`, `<em>`, `<s>`, `<del>`, `<u>`, `<ins>`,
`<code>`, `<kbd>`, `<br>` and `<span class="ok">` with the name of a color,
all without other attributes, are styles. What was read and is written as
Markdown again reads as the same text.

A text of 10 MB takes a while to read: read it in a task, never in `run`.

## The page

The page scrolls itself where its room has an end, and lays out only what is
in view. In a `scroll(..)` it is as tall as all of its text.

| Method | What it adds |
| --- | --- |
| `.measure(..)` | How wide the lines are: at most 75 characters, at the start side or in the middle, or as wide as the room |
| `.on_link(make)` | The command for a link, where the app opens it itself |
| `.pictures(from)` | Where the pictures are: `Pictures::in_assets("help")` or `Pictures::in_folder(path)` |
| `.remote_pictures(RemotePictures::Ask)` | A button that loads the pictures of this text that are on the web: the first 100 at `https` addresses. Nothing is fetched before it is pressed. With `RemotePictures::Explain` each says only that it is on the web and isn't loaded |
| `.code_colors(parts)` | The colors of code, as `CodeColors` of `dukui-code` gives them |
| `.find(&find)` | The places a `Find` found, and the chosen one brought into sight |
| `.scroll_to(anchor)` | The heading to show at the top, as for a page that opens at one |
| `.on_place(make)` | The command that tells the app under which heading the person reads |
| `.on_scroll(make)` | The command that tells the app which block is the first in view, as the person scrolls |
| `.on_tick(make)` | The command for a press on the box of a task, with its block and whether it is ticked from then on |
| `.scrolls_with(editor, &lines)` | The ID of the editor beside the page that holds its Markdown: each goes where the person scrolls the other |
| `.small_headings()` | Smaller headings, for a page in a tool's window |

A list of headings goes to the one that the person picks with
`cx.reveal("guide", heading.block())`, where `"guide"` is the text's `.id(..)`.
It works in a `scroll(..)` too, and again for the heading picked last.

To open a page where the person left it, keep the last heading that `.on_place`
told, by the page, and give it to `.scroll_to` when the page shows again. A
heading that `cx.reveal` goes to is told at once, also one so near the end that
it cannot stand at the top. A text in a `scroll(..)` tells no place, since it
does not know what of it is in view.

When the text changes while a person looks for words in it, find them again and
have them stay where they are:

```rust
let mut find = Find::new(&self.page, &self.words);
find.stay_at(&self.find);
self.find = find;
```

An editor of the Markdown beside the page goes to a line in the same way:
`cx.reveal("source", line)`, with the line counted from 0. Where the page takes
the editor's place, `SourceMap` leads from the line to its block and back.

The box of a task changes the Markdown that the page was read from.
`SourceMap::tick` gives the edit, so what the person wrote around the box stays
as it was, and the change can be undone as any other:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/reading.rs:writing}}
```

Without `.on_tick` the boxes only show.

A heading in the person's language over a text, such as "Results for", is a
`text(t!(..)).title()` above the `rich_text`: words that are written into a
`RichText` do not change with the language.

A link for which the app has no command scrolls to its heading when it is one
of the text (`#maps-on-your-computer`). One to a page (`https`, `http`) or to
mail (`mailto`) opens in the person's own program for it, and a tip and the
screen reader say its address, without what could make it pass for another.
Every other link leads nowhere, and its words are words.

A link to a file beside the text has its path in `Link::file()`, without a
heading after `#`. An address and a path from the root have none. The path is
the text's word alone: join it to the text's own folder, and open what it names
only as the person would.

A text of someone the person does not know, such as a review, is shown with
`text.basic()`: its paragraphs, lists, strong words and links are left, and
nothing in it can pass for a part of the app. Give it a room that has an end,
or cut it before: in a `scroll(..)` all of a text is laid out.

A picture that is not there, and one of the web, shows its description. No
address in a text leads out of the folder that the app named. A picture from
the web tells its server who reads and when, so none is asked for unless the
app offers it and the person presses the button. DukUI cannot load one from
the web yet, which the button says.

Each paragraph reads the way of its own first letter, so English in an Arabic
page has its full stop at the right end, and an Arabic quote in an English
page has its bar at the right. Code always reads from the left.

Code and tables that are wider than the page scroll sideways by themselves:
with a touchpad, with the bar under them, and with Left and Right while the
keyboard is on a link or a button in them.

On paper (`print::View`) a text goes on from page to page between its lines,
and the PDF has its headings, lists and tables.

The person chooses words across all blocks with the pointer, with Shift and
the arrows, and with Ctrl+A. Ctrl+C copies them at once as plain text, as
Markdown and as HTML, so each program takes the one it reads best. Tab goes
from link to link, and Enter follows the link. Of a table the cells that are
chosen are copied. When the app shows a changed text, what is chosen and what
is in view stay where the two agree.

The screen reader is told of headings with their levels, of items with their
places in their lists, of tables, notes, code and links, for what is in view.

## Three faults people make

- **The window stops while a long text is read.** `from_markdown` is called in `run` or in `view`.
  Read the text once, in a task, and keep the `RichText`.
- **A stranger's text looks like part of the app.** Show it with `.basic()`.
- **A page of many screens is slow to show.** It stands in a `scroll(..)`, where all of it is laid
  out. Give the text room that has an end and it scrolls itself.
