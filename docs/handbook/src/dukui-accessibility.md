<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Accessibility

A DukUI app is read, driven by keyboard and resized without work of its
own, as long as its elements say what they are. What the person can do
with the keyboard, pointer and touch is in dukui(7).

## Names, roles and descriptions

A widget has a role, and a button or a toggle takes its name from its
command. What has no words needs them:

- `.accessible_name(..)` names a list or a field with no visible label.
- `.description(..)` adds what a name does not say, such as a row's
  preview.
- `icon(name, description)` takes the description a screen reader reads.
  A decorative picture is left unread.

```rust
use dukui::prelude::*;

fn pin<C: 'static>() -> Element<C> {
    icon("pin", t!("note-pinned")).into_element()
}
```

A name holds the label that shows, so that a person who speaks to the
machine can say what they see. `cx.announce(text)` tells a screen reader
of a change that moves no focus.

## Keyboard and touch

Every control is reached by focus or by a shortcut, and what can be dragged
also has a Cut, Copy or Move To command. A finger has at least 24 by 24
logical pixels for every control; DukUI's own targets are 40 by 40 where
there is room.

## Contrast, text size and motion

Widgets follow the person's scheme, high contrast among them, their text
size, and their choices to reduce motion and transparency. An app's own
drawing uses the theme's colors and reads `system::accessibility()`:
`reduce_motion()`, `reduce_transparency()`, and `timeout(base)` for
something that hides by itself. Lay out with `Space` and text styles, not
fixed heights, so that text at 200 percent has room.

## The check

`app.check_accessibility()` in a test, and the Accessibility panel of the
[inspector](dukui-inspector.md), apply seven rules:

1. Every control has a name.
2. Every image and icon that is read has a description.
3. Every control has at least 24 by 24 logical pixels for a finger.
4. A control's name holds the label it shows.
5. Names tell controls apart, unless a named group around each does. Rows
   of a list, tree or table and cells of a grid are told apart by their
   places, so two notes named "Untitled" pass.
6. The keyboard reaches every control that can be used.
7. Everything that can be dragged has a keyboard twin.

Each failure names the element by its role, name and place. The check does
not judge whether a name is a good one: listen to the window with the
screen reader too, and try it at large text and in high contrast.

## Troubleshooting

- "has no name": add `.accessible_name(..)` or a label.
- Two controls with one name: put each group in a named element, or name
  them apart.
