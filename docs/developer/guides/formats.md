<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Numbers, dates and names

`1.234,5` and `1,234.5` are one number, and `3/4` is a day in March or in April.
Never put these together with `format!`. Give the value to a function of
`format`, and it is written in the person's language and with their settings:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/words.rs:formats}}
```

Each gives a `Text`, which goes where a message goes, and changes by itself when
the person changes their language while your window is open.

## Numbers

| Write | In American English | In German |
| --- | --- | --- |
| `format::number(1_234_567)` | 1,234,567 | 1.234.567 |
| `format::percent(0.256)` | 26% | 26 % |
| `format::bytes(1_500_000)` | 1.5 MB | 1,5 MB |

A number in a sentence belongs in the message, which also picks the plural:

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/app.ftl:message recipe-count}}
```

A size of a file is `format::file_size`, below. For exact amounts, such as money, use `Decimal` and never `f64`, which has no
exact 0.1:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/numbers.rs:Decimal}}
```

`format::currency` writes such an amount with its sign, where the person's
language has it and with as many decimals as the currency has:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/numbers.rs:currency}}
```

A person types a number in a [`number_field`](reference:number_field), which reads it
as they write it. `NumberFormat` says what the field takes:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/numbers.rs:Currency}}
```

## Days and times

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/dates.rs:month_year}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/dates.rs:date}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/dates.rs:time}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/dates.rs:relative}}
```

`DateStyle` goes from `Short`, which is `12/9/26`, over `Medium` and `Long` to
`Full`, which has the weekday. Use `Medium` when unsure: it has no digits to mix
up. Whether it says 3:30 PM or 15:30 is the person's setting.

Three kinds of time keep mistakes out:

| Type | Is | Good for |
| --- | --- | --- |
| `Date` | A day on the calendar | A birthday, a due day |
| `Time` | A time on the clock | An alarm at 7:00, wherever the person is |
| `DateTime` | One moment everywhere | When a message came |

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/time/instants.rs:now}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/time/instants.rs:TimeZone}}
```

Ask `system::now()` and `system::today()` for the time, not the standard library:
a test can set those, and a recording plays them again. "3 minutes ago" grows old
while it shows, so make such a view again
[every minute](../../handbook/src/dukui-subscriptions.md).

## How long

`DurationStyle::Clock` is `2:14`, for a player. `DurationStyle::Spoken` is
"2 minutes 14 seconds", for a sentence.

## People

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/names.rs:PersonName}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/names.rs:person_name}}
```

The family name comes first in some languages, so keep the parts of a name apart
and let `person_name` put them in order. Never ask for more parts than you need:
many people have one name.

## Files

A file is said the same way in every app, so that a person knows it again:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/files.rs:file_name}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/files.rs:file_size}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/files.rs:when}}
```

Anybody may have named a file that came with a download. `format::file_name` shows
a small box for a letter that turns text around or cannot be seen, so that a
program never looks like a picture. Show a name with it everywhere, and work with
the name as it is. `FileRef::shown_name` does the same for a file you have.

`format::file_size` counts in steps of 1,000 (KB, MB) or of 1,024 (KiB, MiB), as
the person chose in Settings, and `format::when` says "Today, 9:12 AM", or
"Today, 09:12" by a clock of 24 hours.

## Lists and order

`format::list(["Ada", "Grace", "Alan"])` writes the commas and the "and" of the
language. To sort words as people expect, compare them with `collate`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/words/order.rs:compare}}
```

Names of files, rooms or chapters have numbers in them, which people read by their
value:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/files.rs:sort_key}}
```

## Units

Ask for what the person uses, and convert:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/time/settings.rs:time_settings}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/time/settings.rs:Temperature}}

{{#include ../../../userspace/programs/sdk/examples/src/reference/time/settings.rs:Measurement}}
```

## Where words must be a String

A file's name or the clipboard takes a `String`. `format::in_words` gives the text
as the person's language writes it at that moment:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/formats/dates.rs:in_words}}
```

In a file that a program reads, write numbers and dates in one fixed form, as
`{value}` and ISO 8601 do.

## Troubleshooting

- **A test passes here and fails elsewhere**: it expects one language's form.
  `TestApp` begins in American English; say `app.set_languages(..)` in the test
  for another.
- **A time is off by some hours**: a `DateTime` was printed by itself. Show
  `format::time(when.time())`, which is in the person's time zone.
