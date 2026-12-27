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
300 pixels, more where an answer is a long word.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:state}}
```

## Dates, times and ranges

The fields of dates and times hold a whole value at all times: the person changes the day, the
month or the year by itself, and your command gets the new date. `.range(..)` bounds the days, and
`.shortcuts(..)` offers ranges such as the last 7 days beside the calendar.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:date_range_field}}
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:time_field}}
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:range_slider}}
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

## Colors

A `color_well` shows a color and opens a chooser under itself: a field and a bar to drag on, a box
for the code, and the colors of `.swatches(..)`, which are the theme's named ones when you give
none. Your command gets the color with each move, and one undo takes back all of them. The box
takes `#5C8FCB`, `rgb(92 143 203)` and the names that CSS has. `.alpha()` adds a bar for how much
the color lets through, and `.readable_on(token)` says whether words in the color can be read on
that ground and offers the nearest color that can. `.eyedropper()` adds Pick from Screen where the
system has a magnifier to pick with.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/choosers.rs:color_well}}
```

In a test, `TestApp::pick_color_at((x, y))` picks the color that the window shows there.

## Fonts

A `font_field` holds a `FontFamily`, which is a family's name, and opens a list with a search. The
fonts that write the person's language come first and the others by their scripts. The list has the
system's fonts and none that the person installed, since the fonts of a computer tell it from
another. `.size(points, ..)` adds a box for the size of the letters. A family that a document or a
setting names and that is not there keeps its name in the field, which says that it is missing;
text in it shows in the system's font. Give the name to `TextStyle::font`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/choosers.rs:font_field}}
```

## Files and folders

A `file_field` shows the icon and the name of a file with a button after it, and a `folder_field`
those of a folder. The button opens the system's chooser, and a file dropped on the field goes the
same way: your command gets it once, as an `Option<FileRef>`, and with it the right to read that
file and no other. A cancel sends nothing. `.kinds(..)` says which files the chooser offers, and a
drop of another kind is refused with a sentence under the field. `.clearable()` lets the person
take the file away, and the command then holds `None`. The whole path is in the tip and is read
out. A file that is gone since keeps its name in the field, which says that it is missing.

A `FileRef` is no argument that another program or an AI client can give, so mark the command
`internal`. An internal command has no label, so `.accessible_name(..)` names the field, in the
form as for a screen reader. Nor is `command_state` asked about it: while the field cannot be
used, say why with `.unavailable(Some(reason))`, which dims it and takes the focus and drops from
it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/paths.rs:file_field}}
```

A test answers the chooser with `TestApp::answer_file_chooser`, cancels it with
`cancel_file_chooser`, and drops files with `drop_files`. For a file that is chosen once and not
kept in a form, such as one to open, use `cx.choose_file`
([Files](dukui-files.md)).

## Passwords

`password_field` holds a `Secret`. Its text is not copied from the field, a screen reader does
not read it, and `Debug` prints `Secret(..)`, so it stays out of logs. A command that carries
a `Secret` is internal, so give the field its name with `.accessible_name`. Call
`expose_secret()` only to pass the text straight to what checks it.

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

## A flow of steps

A setup, an import or an account to add is a short row of pages that ends in
one action. `pages(..).steps(..)` shows the steps above the pages, and
`Page::step_buttons` ends each page with Back and a main button, which is
Next or, on the last page, what the flow does. Enter presses it. While a page
is not complete, `command_state` says why, and the button is dim. Give
`.leave_asks(..)` a command only while leaving would lose something: closing
the window and quitting then ask first. Mark that command `#[command(confirm)]`
and a Cancel button that holds it asks the same.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/work.rs:steps}}
```

## Work that goes on

A copy, a download or a backup shows with `job_view`, and several with
`job_list`: an icon, a sentence whose names are bold, a bar, the amount, the
speed and the time left, and the buttons of its state. What a `Job` is not
given does not show. A `Pace` is fed with what is done and when, smooths the
speed and keeps the time left from jumping; let it `rest` while the work is
paused. The screen reader hears the start, each quarter, the end, and at once
a failure.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/work.rs:job_view}}
```

A window with much work, such as the one of Atlas, says more: `Job::plain`
leaves the icon out, `.status(..)` puts words of your own over the bar ("The
drive is full. Make room and go on"), `.button(..)` adds what no other button
says, and `.below(..)` holds what folds out, such as a small chart of
`pace.speeds()`. A job that did all but a part of its work is
`JobState::Partly`. In a `job_list`, the arrows go from job to job, Space
pauses one or has it go on, and Delete sends what `.on_delete(..)` was given,
which asks before it throws work away. What `.on_arrows(..)` was given tells
that the person goes through the list, for a window that closes by itself
once the work is done.

## A ruler of time

`time_ruler(range, at, make)` goes along a span of time, such as a recording
or the last hour of a chart: ticks on the clock of the person's zone, one
place chosen, and time running to the right in every language. `.trim(..)`
adds two ends that never cross, `.moments(..)` marks named times, `.gaps(..)`
marks spans with nothing there, and `.behind(..)` draws behind the ticks. The
arrows go by one step, with Shift by ten, Page Up and Page Down to the next
named moment.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/work.rs:time_ruler}}
```

## Undo and settings

Record the inverse in `run`, and a run of typing in one field is one undo step.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/forms.rs:undo}}
```

For preferences, derive `Settings` on a stored model: each field gets a command that a control
can send. See [Settings in DukUI apps](dukui-settings.md).

## Troubleshooting

- A field goes back to its old text: the command's arm in `run` does not store the new value.
- A label is missing: the command has no message in the Fluent file.
- A button can be pressed with a bad value: `command_state` does not check it.
