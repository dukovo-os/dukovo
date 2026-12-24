<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Layout and spacing

The room between things says what belongs together. A person sees the groups of a window before they read a word of it.

![Right: Fields in two named sections, labels in one column, and Save as the main button](picture:userspace/programs/sdk/examples/src/design/layout.rs#layout_right "Room around the edge, more room between groups.")
![Wrong: The same fields with no margin, no groups and no main button](picture:userspace/programs/sdk/examples/src/design/layout.rs#layout_wrong "Every gap is the same, and the controls touch the edge.")

## Use the spacing grid

`.spacing(..)` is the gap between children and `.padding(..)` the room around them. Give both a step of `Space`, and the gaps follow the theme.

| Step | Points | Use |
| --- | --- | --- |
| `Space::Tight` | 3 | Parts of one control |
| `Space::Label` | 5 | A label and its control |
| `Space::Related` | 7 | Related controls and buttons |
| `Space::Unrelated` | 11 | Unrelated controls |
| `Space::Margin` | 11 | The edge of a window or a dialog |
| `Space::Section` | 16 | Sections of a page |
| `Space::Indent` | 18 | Options that depend on another |

`col!` and `row!` leave `Space::Related` between children when you give no spacing.

## Line up labels

`form![..]` puts labels in one column and controls beside them, and `section!` puts a heading over a group. Sections in one form share the column.

## One main button

Mark the button that most people want with `.primary()`. DukUI draws it as the default button, and Enter presses it in a dialog. End a form with `button_row![..]`, which orders the buttons as the desktop style does.

## Let the layout stretch

Do not fix the height of anything that holds words: text grows with the person's text size, and translations are longer. `Length::Fill` takes the room that is left. `adaptive` picks a layout by the room an element has.

## Check it narrow

Previews are also shown 400 points wide and with text at 200 percent. Look at both: fields should shrink or wrap, and no button should fall off the edge.

## What dukovo check looks for

- `small-target`: a control leaves a finger less than 24 by 24 points between its neighbors.
- `overlap`: a control covers another, or words that are not its own.
- `cut-words`: words do not show whole.

## More

- [Layout](page:guides/layout)
- [Forms](page:guides/forms)
- [Space](reference:Space)
