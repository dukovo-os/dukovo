<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Flows

A flow is a short row of pages that ends in one action: a setup, an import, an account to add.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/work.rs:setup_flow}}
```

## A flow, a form or a dialog?

| What the person does | Use |
| --- | --- |
| Sets a few things in any order | one [form](dukui-forms.md) |
| Answers one question | a [dialog](dukui-windows.md) |
| Goes through steps where a later one depends on an earlier one | a flow |
| Moves through pages with no end, such as folders or articles | `pages(..)` without `.steps(..)` |

A flow costs a press for each page. Two or three steps that each fit a window are better than six
short ones, and fields that do not depend on each other belong on one page.

## The steps

A setup, an import or an account to add is a short row of pages that ends in
one action. `pages(..).steps(..)` shows the steps above the pages, and
`Page::step_buttons` ends each page with Back and a main button, which is
Next or, on the last page, what the flow does. Enter presses it. While a page
is not complete, `command_state` says why, and the button is dim. Give
`.leave_asks(..)` a command only while leaving would lose something: closing
the window and quitting then ask first. Mark that command `#[command(confirm)]`
and a Cancel button that holds it asks the same.

The path is yours: `Next` adds a page to it and Back takes one away. A step is the page at the
same place in the path, so give as many titles as the longest path has pages. A page left with
Back keeps what was typed, since your component holds it.

## What the kit does by itself

- Keys. Enter presses the main button, Escape goes back when nothing on the page takes it, and so
  do Alt+Left and the back button of a mouse. The focus moves into a new page, to the control
  marked `.initial_focus()` or else the first, and Back returns it to where it was.
- A row of steps too narrow for its titles says "Step 2 of 4: What" instead.
- The screen reader is told the step, and reads each page as a group named by its title.
- Right to left, the steps and the buttons mirror, and the pages slide the other way.
- For a person who has less motion, pages fade instead of sliding.

## Three faults people make

- **Next can be pressed on an empty page.** `command_state` does not say that the page is not
  complete. Return `CommandState::unavailable(why)` there, and the button is dim and says why.
- **Closing the window asks when nothing was typed.** `.leave_asks(..)` is always given a command.
  Give `None` until there is something to lose.
- **Cancel throws the work away at once.** Its command is not marked `#[command(confirm)]`.
