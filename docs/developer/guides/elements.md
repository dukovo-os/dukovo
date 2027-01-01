<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# What every element takes

A view is a tree of elements. A button, a column, a picture and what a function
of yours returns all have the same methods, which say where the element goes, how
it looks and what it answers. Each method gives back the element, so you write
them one after another:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/app/component.rs:Component}}
```

The order rarely matters. Where it does, as for the options of a widget such as
`.primary()`, the widget's own come first: `.padding` and the others turn a
button into a plain `Element`.

## Room and size

| Write | For |
| --- | --- |
| `.padding(Space::Margin)` | Room inside the edge, around the content |
| `.spacing(Space::Group)` | The gap between the children of a column, row or grid |
| `.width(Length::Fill)` | All the width there is. `Shrink` is the default, `Share(2)` twice a neighbor's part, `Fixed(240.0)` logical pixels |
| `.min_width(..)`, `.max_width(..)` | Limits, as for a line of text that is no longer than people like to read |
| `.aspect_ratio(16.0 / 9.0)` | One shape at every size |
| `.shrink_priority(1)` | Who keeps its size longer when there is too little room |

Use `Space` rather than numbers. Its steps grow with the person's text size and
are the ones that the system's own windows have. [Layout](../../handbook/src/dukui-layout.md)
says how the parents share out their room.

## Place

`.align(Align::Center)` places what a column or a row holds, across it.
`.align_self` and `.center` place one element in the room its parent gives it.
`.overlay(badge, Anchor::TopEnd)` pins something small to a corner without
taking room. `.offset`, `.scale` and `.rotate` move what is drawn and leave the
layout alone.

There is no left and right: `Start` and `End` follow the direction of the
person's language, and the whole window turns around with it.

## Look

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/style/surfaces.rs:Border}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/style/surfaces.rs:Ground}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/style/surfaces.rs:Corner}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/style/surfaces.rs:Scheme}}
```

`.border`, `.ground`, `.shadow` and `.clip` take names from the theme, not
numbers, so they fit every scheme and are lines where the person wants high
contrast. A pane of tools beside the content has `.ground(Ground::Pane)`. In a
`choice(..).drawn(..)` the chosen one has `.border(Border::Chosen)` around it if
it is a picture, and `.ground(Ground::Chosen)` under it if it is a row of words.
[Colors and themes](colors.md) has the colors.

## Words

| Write | For |
| --- | --- |
| `.tooltip(t!("..."))` | A word after the pointer rests, or the focus comes. A control with a command has one already, unless it would only repeat what the control shows |
| `.accessible_name(..)` | What the screen reader says where nothing on the element says it |
| `.description(..)` | What it reads after the name |
| `.live(Politeness::Polite)` | Words that the screen reader says as they change |
| `.read_as_one()` | Parts that mean one thing, such as a number with its unit, read together |
| `.heading_level(2)` | The outline of a long page, by which a screen reader jumps |

## Data that is still on its way

`.placeholder_while(loading)` draws soft bars where the words will be, so the
window keeps its shape. Build the element from a sample value of a usual length.
The screen reader says "Loading", and nothing in it can be pressed until then.

## What it answers

| Write | For |
| --- | --- |
| `.context_menu(Self::row_menu)` | A menu at the secondary button, the Menu key and Shift+F10 |
| `.popover(self.open, .., \|\| self.panel())` | A small panel at the element |
| `.hover_card(\|\| self.about())` | More about something the pointer rests on |
| `.drag(Self::carry)`, `.drop(&kinds, ..)` | [Copying and dragging](clipboard.md) |
| `.offer(command)` | A shortcut that works while the element shows |
| `.initial_focus()` | Where typing goes when the window opens |

## The window it is in

Some methods speak for the whole window and may stand on any element of it.
`.window_title(..)` names it, `.edited(true)` puts the mark for unsaved changes
on its close button, and `.taskbar_progress(Some(0.4))` shows how far long work
is on the taskbar.

## Names and keys

`.key(id)` in a list of your own making keeps a field's text and focus with its
item when the items move. `.id("title")` names an element so that `run` can call
`cx.focus("title")`. `list`, `table` and `tree` do the first by themselves.

The [reference](reference:IntoElement) has every method.

## Troubleshooting

- **`no method named primary`**: a method that every element has came before it.
  Put the widget's own options first.
- **The two halves of an `if` have different types**: end each with
  `.into_element()`, or put an `Option` in the column, which shows nothing for
  `None`.
- **`Length::Fill` does nothing**: the parent shrinks to its content. Give the
  parent `Length::Fill` too, or a size.
