<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Accessibility

People use an app with a screen reader, a keyboard alone, their voice, large text or high contrast. An app that works for them works better for everyone.

![Right: Three chores, each with a colored dot and a word for its state](picture:userspace/programs/sdk/examples/src/design/accessibility.rs#accessibility_right "The word says it. The color helps.")
![Wrong: The same chores with colored dots alone](picture:userspace/programs/sdk/examples/src/design/accessibility.rs#accessibility_wrong "Which is late? Not everyone can tell these colors apart.")

## Name everything

Buttons and toggles take their names from their commands. Give a list or a field with no visible label `.accessible_name(..)`, and a picture that carries meaning a description.

## Never by color alone

Show a state with a word or a shape as well as a color. `swatch(color, description)` draws a color and tells a screen reader what it means.

## Reach everything by keyboard

Every action is reached by focus or by a shortcut. What can be dragged also has a Cut, Copy or Move To command. A finger gets at least 24 by 24 points for every control.

## Let text grow

Lay out with `Space` and text styles and no fixed heights, so that text at 200 percent has room. Read `system::accessibility()` in your own drawing, and stop motion when the person reduces it.

## Say what changes

`cx.announce(text)` tells a screen reader of a change that moves no focus.

## What dukovo check looks for

- `nameless`, `names` and `labels`: every control has a name, the name tells it apart and holds the label it shows.
- `contrast`: words reach 4.5 to 1 against what is behind them, or 3 to 1 for large words.
- `out-of-reach` and `drags`: the keyboard reaches every control and can do what dragging does.
- `small-target`: a finger has at least 24 by 24 points.

`app.check_accessibility()` in a test applies the same kind of rules. Neither judges whether a name is a good one, so listen to each window with the screen reader.

## More

- [Accessibility](page:guides/accessibility)
- [swatch](reference:swatch)
- [Testing](page:guides/testing)
