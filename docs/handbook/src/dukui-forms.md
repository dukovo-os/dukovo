<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Forms

A value control shows a value and sends a command when the person changes it. The control
takes the value and a function that makes the command, so the value itself stays in your
component or model.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:form}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-forms.ftl:words}}
```

## Choosing a control

Dates, colors, fonts and files have [a chapter of their own](dukui-fields.md), as have
[work that takes long](dukui-progress.md) and [a form of several pages](dukui-flows.md).

| Function | For |
| --- | --- |
| `toggle(bool, ..)` | On or off |
| `choice(value, ..)` | One of a few variants of an enum |
| `stepper(n, ..)`, `number_field(n, ..)` | A number; `.unit("pages")` on the field says what it counts, at the end of its box |
| `slider(value, ..)` | A number on a range, with `.value_shown()` after the track as well; `.track_drawn(&key, draw)` draws a track of your own under its thumb, and `.field()` a number field beside it |
| `range_slider(range, ..)` | A least and a most, with two thumbs that `.gap(..)` keeps apart |
| `rating(stars, ..)`, `rating_shown(stars)` | Stars out of five that the person sets, or that others gave |
| `date_field(date, ..)`, `time_field(time, ..)` | A day or a time of day, typed as the person writes one |
| `date_range_field(days, ..)` | A first and a last day |
| `shortcut_field(shortcut, ..)` | The keys of something, set by pressing them |
| `color_well(color, ..)` | A color, from the chooser that it opens |
| `font_field(&family, ..)` | A font, from a list in which each is written in itself |
| `file_field(file, ..)`, `folder_field(folder, ..)` | A file or a folder that the person chose, from the system's chooser |
| `calendar(date, ..)` | A day; `.marked(days)` marks some, `.tiles()` fills a page with them |
| `text_field`, `text_area` | Text |
| `password_field` | A password |

`form!` stacks controls with their labels in a column before them, and puts the labels above
when the window is narrow. `section!` adds a heading over some rows. `labeled(label, element)`
puts words that are no control in a row of the same columns. `form_row(control, beside)` is a row
with two controls, such as a field and the button that fills it: the first keeps its label and its
place in the columns.

A `toggle` has four looks. `.switch()` is for a setting that holds at once, and `.as_button()` for
something that stays on in a tool bar. `.as_option()` is for a bar in which one button acts and the
others say how, such as **Area**, **Window** and **Pointer** beside **Take it**: options are round
at their ends and a little lower, so that the square button stands out. A command's icon stands
before the option's label. An option with more than two values is a
`menu_button(label, menu).as_option()` with `menu::radio_items` in its menu.

`.bare()` leaves out the label of a check box or a switch, for a column of them in a `line_box`
whose lines say what each is for. A screen reader still reads the label, so give each a name of its
own with `.accessible_name(..)`, such as "Browser: allowed".

A label is one line and is cut where the room ends. `.wrapped()` shows it on as many lines as it
needs, for a box whose label is a sentence in a window that can be narrow.

## The values and their commands

Each control's label comes from its command's message, so a screen reader knows which label
names it. A `range` on a number bounds what the control accepts.
A choice takes an enum that derives `CommandArg`, and each variant's label is a message of its
own. `.of(values)` lists some of them. `.drawn(..)` shows each as a picture the app draws, of which
a screen reader reads nothing: `.describe(..)` says what the picture shows beyond the value's name,
such as the words on it, or an empty text where the name tells all. A second press on a drawn one,
and Enter, send what `.on_activate(PlayCommand::Level)` gives, as in a list; the first press
chooses it. A choice that is `.segmented()` shows its answers side by side where there is room for
them, and is a combo box where there is not, in every language and at every size of text. An answer
takes its words with 12 pixels at each side, and 75 pixels at least: a choice of four needs about
300 pixels, more where an answer is a long word. A choice that is `.listed()` shows its answers as
lines in a box, the chosen one on the selection, for a page that shows on one side what the other
side is about. `.icon(..)` names an icon for each line and `.trailing(..)` gives the few words at its
end, such as how many there are of it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:state}}
```

## Phone numbers, cards and codes

`.pattern(..)` on a text field puts the spaces into a phone number, a card number, an IBAN, a
postal code, an IP address or a code of your own as the person types, and leaves out what cannot
be in it. Your command gets the value without the spaces. `check` says what is wrong with a
value, for `.error(..)`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:InputPattern}}
```

## Keyboard shortcuts

A `shortcut_field` waits for the next keys once it is pressed. `.taken_by(..)` says who has the
keys already, and the command that takes them from there.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:shortcut_field}}
```

## Passwords

`password_field` holds a `Secret`. Its text is not copied from the field, a screen reader does
not read it, and `Debug` prints `Secret(..)`, so it stays out of logs. The command that carries it
has a label like any other, which names the field, and `command_state` can say why nothing may
be typed:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:secret}}
```

With other arguments the label may say what the secret is for: `Passphrase { disk: String,
#[value] passphrase: Secret }` reads `Passphrase for { $disk }`.

The derive sees the `Secret` and keeps the command to the person. No script, client or page can
send it: an AI client that tries hears that the person has to type it in the window. The command
palette leaves it out, a recording holds an empty `Secret`, no message can use it, and `cx.undo`
refuses a command that carries one. Hold the secret in a field of its own, not in an `Option`:
`Secret::default()` is the empty one. Call `expose_secret()` only to pass the text straight to
what checks it, then put an empty `Secret` in its place, which wipes the text.

## Checks and errors

Check what was typed in your own code, and give the field `.error(Some(message))`. The message
shows under the field, and the screen reader reads it and says that the value is refused. `None` clears it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:error}}
```

A number field refuses text that is no number, or one out of range, and says why by itself.

## Stopping a bad value

Use `command_state` to dim the command that would use a bad value, with the same reason. Then
neither the button nor its key can send it,
and the person reads why. A test tries it as a person would.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:check}}
```

The button stays dimmed until the name is good:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:test}}
```

## Undo and settings

Record the inverse in `run`, and a run of typing in one field is one undo step.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:undo}}
```

For preferences, derive `Settings` on a stored model: each field gets a command that a control
can send. See [Settings pages](dukui-settings.md).

## Troubleshooting

- A field goes back to its old text: the command's arm in `run` does not store the new value.
- A label is missing: the command has no message in the Fluent file.
- A button can be pressed with a bad value: `command_state` does not check it.
