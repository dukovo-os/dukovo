<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Words and languages

The words a person reads come from Fluent files, not from your code. The English file is
checked when the app is built. Other languages are read when the app runs, and a message that
one lacks shows in English.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/words.rs:view}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-words.ftl:words}}
```

## Messages

Put messages in `i18n/en-US/main.ftl`. `t!("id", name = value)` looks one up, and a missing
message or argument stops the build. A command's label is the message named after it, with
attributes such as `.tooltip`. Write whole sentences: never join parts, because word order
differs between languages.

## Plurals and arguments

A plural is a choice on a number. English uses `one` and `other`, and other languages use more
forms, which each translation lists for itself. An exact number such as `[0]` wins over a
form. DukUI isolates each argument, so a name in another script does not reorder the sentence.

## Marks in a sentence

`<b>` makes words of a message strong and `<i>` stresses them, so each translation marks the
words of its own sentence:

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-words.ftl:marks}}
```

`text(t!("erase", disk = name))` shows the marks, and a screen reader, a title and a button have
the words alone. An argument never makes a mark: a disk named `<b>` shows as that. Write
`{ "<b>" }` where a message is to say it. For headings, lists and links there is
[text to read](dukui-text.md).

## Another language

A translation is a folder such as `i18n/de` with the same message IDs.

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/de/guide-words.ftl:words}}
```

`dukui::i18n::check()` fails on a message that English no longer has, on arguments that
differ, on a broken plural, on a mark that is not closed, and on a message without the marks that
its English has.

## The person's own words

Text that a person wrote, such as a file's name or a sender, is never translated. Wrap it in
`Text::data(..)`. `Text::verbatim(..)` is for fixed words that are the same in every language,
such as a product's name.

## Numbers, dates and names

Use `format` and never build these strings yourself. It follows the person's settings.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/words.rs:formats}}
```

`format::date`, `time`, `relative`, `currency` and `person_name` cover the rest.

A file has its own: `format::file_name` for a name that anybody may have given,
which shows a box for a letter that would deceive, `format::file_size` in the
steps the person chose, `format::when` for its date, and `format::sort_key` for
its place in a list.

## Right to left and long words

In Arabic or Hebrew the whole layout mirrors and `row!` runs from the right. Each text reads by
its own letters, so a file's name or a sentence that is not translated yet keeps its signs in
their places there. Do not rely on "left" and "right" in your messages. Translations are often
much longer than English, so let text wrap and give columns room. Two test languages show both
problems: `en-XA` accents and lengthens the English, and `ar-XB` runs it from the right. Set
them in a test, or with the Switches panel of the [inspector](dukui-inspector.md).

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/words.rs:test}}
```

## In a program with no window

A program with no window, such as an app's command in a terminal, reads a text
with `Translations::of_person().format_plain(&text)`: in the languages of the
session's variables (`LANG` and its neighbors), from the bundle that the program
is in.

## Troubleshooting

- The build says that a message is missing: add it to the `en-US` file.
- A translation shows in English: its ID or its folder name differs.
- A translation does not fit: avoid fixed widths, and try `en-XA`.
