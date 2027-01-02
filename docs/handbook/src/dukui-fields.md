<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Fields for dates, colors, fonts and files

A day, a color, a font and a file are not text that the person types and your code parses. Each
has a field that holds a whole, valid value and sends your command another one.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/fields.rs:fields}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-fields.ftl:words}}
```

## Which one

| The person gives | Use | Rather than |
| --- | --- | --- |
| A day they know, such as a birthday | `date_field` | a calendar to page through |
| A day they look for by its weekday | `calendar`, shown on the page | a field that hides it |
| A first and a last day | `date_range_field` | two fields that can cross |
| A time of day | `time_field` | a text field |
| A moment in a recording or in the last hour | `time_ruler` | a slider of seconds |
| Any color | `color_well` | a field for a code |
| One of the few colors your app has | `color_well(..).swatches(..)`, or a `choice` | any color at all |
| The font of a document | `font_field` | a list of names of your own |
| A file or folder that the form keeps | `file_field`, `folder_field` | a path in a text field |
| A file to open once | `cx.choose_file` ([Files](dukui-files.md)) | a field |

## Dates, times and ranges

The fields of dates and times hold a whole value at all times: the person changes the day, the
month or the year by itself, and your command gets the new date. `.range(..)` bounds the days, and
`.shortcuts(..)` offers ranges such as the last 7 days beside the calendar.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:date_range_field}}
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:time_field}}
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/stay.rs:range_slider}}
```

## Colors

A `color_well` shows a color and opens a chooser under itself: a field and a bar to drag on, a box
for the code, and the colors of `.swatches(..)`, which are the theme's named ones when you give
none. Your command gets the color with each move, and one undo takes back all of them. The box
takes `#5C8FCB`, `rgb(92 143 203)` and the names that CSS has. `.alpha()` adds a bar for how much
the color lets through, and `.readable_on(token)` says whether words in the color can be read on
that ground and offers the nearest color that can. `.eyedropper()` adds "Pick from Screen", with
which the person points at any color of their screen, large under a magnifier. Your app needs no
permission for that, as it is given that one color and nothing else of the screen. It is the color
that was drawn there: neither the night tint nor a color filter that the person has on is in it.
In a test `app.answer_color(Some(color))` points at one, and `None` leaves with Escape.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/choosers.rs:color_well}}
```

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

For a menu of fonts of your own, `system::fonts()` gives the same families, each with its scripts
and its faces (a weight and whether it is italic). It holds the system's fonts and those your app
added. A person cannot install a font on a Dukovo yet, and nobody asks them for
`PermissionKind::Fonts`. `may_be_more()` is true until an app has that permission: say under
your menu that there may be other fonts.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/system/machine.rs:fonts}}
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
form as for a screen reader. While the field cannot be used, `command_state` says why for its
command, as for any other, or the view does with `.unavailable(Some(reason))`: both dim it and
take the focus and drops from it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/widgets/paths.rs:file_field}}
```

A test answers the chooser with `TestApp::answer_file_chooser`, cancels it with
`cancel_file_chooser`, and drops files with `drop_files`. For a file that is chosen once and not
kept in a form, such as one to open, use `cx.choose_file`
([Files](dukui-files.md)).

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

## Search words and chips

Where a search field takes more than words, such as `harbor by:kofi in:src`,
`SearchQuery::read(text, &names)` tells words, words between quotes and named
parts (`name:value`, `-name:value`) apart, each with its place in the text,
and `without(index)` gives the text a part's cross leaves. Let the chip's
command hold that text and not the index, which names another part once the
text has changed. A name you did not give is a word, so paths, times and
addresses stay as typed.

`filter_chip(words, on, command)` shows what was understood: `.removable()`
has a cross and answers Delete and Backspace, and `.menu(open)` has the sign
of a menu. Put the chips in a `wrap`.

```rust,ignore
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/choices.rs:chips}}
```

## What the kit does by itself

- Keys. In a date or time field, Left and Right go between the parts, Up and Down step the current
  one, and digits and the first letters of a month type into it. Alt+Down or F4 opens the calendar
  of a field of days. Every other field is reached with Tab and pressed with Enter or Space.
- Formats. Dates, times and numbers are written as the person writes them.
- The screen reader reads each field by its label, with its value in those formats.
- Right to left, the form and its fields mirror. A ruler of time does not: time runs to the right
  in every language.

## Three faults people make

- **A field goes back to the old value.** The command's arm in `run` does not store the new one.
  A field keeps no value of its own.
- **A file field does not build or has no name.** A `FileRef` cannot come from another program,
  so the command is `internal`, and an internal command has no label. Give the field
  `.accessible_name(..)`.
- **A day out of bounds is checked by hand.** Give the field `.range(..)`, and the person cannot
  choose such a day. Keep `.error(..)` for what only your app knows.
