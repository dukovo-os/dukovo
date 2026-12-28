<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Accessibility

A DukUI app is read by a screen reader, driven by keyboard and resized
without extra work, as long as its elements say what they are. You give
names to what has no words, keep every action within reach of the keyboard,
and let a test hold the window to these rules.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:names}}
```

## Names and descriptions

A button or a toggle takes its name from its command. What has no words
needs one. `.accessible_name(..)` names a field with no visible label, and
every list, grid and table, also under a heading: say what it holds, such as
"Files". `.description(..)` adds what a name leaves out, such as a row's
preview. `icon(name, description)` takes the words a screen reader reads; a
decorative picture is left unread.

[Keys and roles](../../developer/guides/element-keys.md) says what a screen
reader calls each element, and what the element does with the keys.

A name holds the label that shows, so that a person who speaks to the
computer can say what they see. When something changes without moving the
focus, `cx.announce(text)` tells a screen reader:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:announce}}
```

Words that show and change need no call. `.live(Politeness::Polite)` on the
element has the screen reader say them as they change, after what it is
saying; `Assertive` says them at once, also as they first show, and is for
errors. Polite words of one element are heard once a second at the most, the
newest ones.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:live}}
```

## Keyboard and touch

Focus or a shortcut reaches every control, and commands give you both: a
button is focusable, and `#[command(shortcut = "Ctrl+Enter")]` adds keys to
it. What can be dragged also has a Cut, Copy or Move To command, so that it
can be moved without a pointer.

A finger needs at least 24 by 24 logical pixels for every control. DukUI's
own targets are 40 by 40 where there is room, so a widget of your own is the
thing to measure.

A `.context_menu(..)` needs nothing more from you: the Menu key and Shift+F10
open it for what has the focus, and a screen reader offers it on the element, on
each row of a list and on each part of a canvas.

## Contrast, text size and motion

Widgets follow the person's color scheme, high contrast among them, their
text size, and their choices to reduce motion and transparency. Lay out with
`Space` and text styles rather than fixed heights, so that text at 200
percent has room.

What you draw yourself uses the theme's colors and reads
`system::accessibility()`: `reduce_motion()`, `reduce_transparency()`, and
`timeout(base)` for something that hides by itself.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:motion}}
```

Two more choices need nothing from an app that uses the widgets. A person who asks for more time
gets three times as long with tips and notes that go by themselves; `timeout(base)` gives yours the
same. A person who has the arrow keys follow the order of mixed-direction text gets that in every
text field.

## The check

`check_accessibility()` in a test, and the Accessibility panel of the
[inspector](dukui-inspector.md), apply the same rules. Every list, grid and
table has a name, every control has a name and room for a finger, every
image and icon that is read has a description, a name holds the label it
shows, names tell controls apart, and the keyboard reaches every control and
every drag.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/accessibility.rs:check}}
```

Call it in each state that a test reaches. It does not judge whether a name
is a good one, so also listen to the window with the screen reader, and try
it at large text and in high contrast.

## Troubleshooting

- "has no name": the control has neither a label nor a name. Add
  `.accessible_name(..)` or a label.
- Two controls with one name: they cannot be told apart. Put each group in
  a named element, or name them differently. Rows of a list, tree or table
  and cells of a grid are told apart by their places.
- A screen reader says nothing after a change: nothing moved the focus.
  Make the words that changed `.live(..)`, or call `cx.announce`.
