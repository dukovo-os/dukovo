<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1023. Every value an app sends has one encoding, made from the commands folder's types

- Status: Accepted
- Date: 2026-12-22

## Context

A command leaves the app that made it in several places: a script or a
client sends one, the driver of a test names one, a stored model keeps
arguments of one, and from the SDK preview (Phase 24) a command written in
another language crosses into DukUI's engine and back. Each side must read
what the other wrote, and the engine must be able to say that two commands
are the same without asking the language that made them.

Three ways were weighed. JSON everywhere has no 64-bit integers that every
reader keeps, no one form for a float, and no one order of keys, so equal
commands are not equal bytes. A CBOR library in each language gives CBOR,
but the libraries differ in the order of keys, in the width they give a
float and in what they accept, and each would read bytes from outside the
app. A format of DukUI's own would need a tool to look at it in every
language.

## Decision

- **Deterministic CBOR** (RFC 8949, section 4.2) is the encoding, made by
  the type the commands folder declares (dukui-commands(5)) and never by
  the value's type at run time. Integers have their shortest form, map keys
  the RFC's order, and a float the width its type names. An enum is its
  variant's name in kebab case, or a map of that name to its fields; a
  record is a map of its fields; `option` is null or the value; a date is
  its days and a time, a date-time and a duration their nanoseconds. A
  decimal number, a URL, a path, a color, a time zone, a weekday and an
  hour cycle are the text that dukui-commands(5) gives for them.
- **One value, one encoding.** Every field is written, also one that holds
  its default. `-0.0` is written as `0.0`. NaN has no encoding, so a command
  that would carry one is refused before `run`, with the reason. Of the
  texts a person may write for a value, `#FFF` and `rgb(255 255 255)`, only
  the one DukUI writes is its encoding, `#ffffff`. Two commands are equal
  exactly when their IDs and their bytes are. A decimal number keeps its
  places, so `12.50` and `12.5` are two values here, though Rust's `==`,
  which compares the numbers, finds them equal.
- **DukUI's own writer and reader**, and no CBOR crate. The reader refuses
  every form but the one encoding, never sets memory aside for a length it
  has not read, and is fuzzed as `dukui-value`. A value is at most 16 MiB
  long and 64 levels deep, and its lists hold at most 1,048,576 items
  together, among which the reader counts each field it fills in: a record
  of which no field is there is one byte, so its length alone would not
  bound the memory it takes.
- **Room to grow.** A reader skips a field it does not know and gives a
  field that is missing its type's empty value: zero, no text, an empty
  list or nothing. A field with no such value fails and is named: an ID, an
  enum, a date, a color or another text that is parsed, and a transform,
  whose scale of zero would show nothing. Two ranges of tags are DukUI's own: a tag from
  `0x54740000` to `0x5474ffff` may be skipped, and one from `0x54750000` to
  `0x5475ffff` must be refused, its low two bytes being the major and minor
  version of the DukUI that reads it, which the error names.
- **JSON and TOML hold the same values in their own forms.** An integer of
  64 or 128 bits is a decimal string there, since JSON's readers and TOML
  keep fewer, and a reader takes a number too when it fits. A date, a time
  and a duration are ISO 8601 text, and a float that is infinite is
  `"Infinity"` or `"-Infinity"`. In JSON a field that is missing is an
  error, unless it is an `option`. A stored file has these forms for the
  types that derive `CommandArg` or `QueryValue`; a stored type's own fields
  are written by their serde implementations.
- **A command sent by its ID** is `dynamic::Command`: the ID and the
  arguments' encoding. The app that owns the command reads it by its type,
  and refuses an ID it does not have, arguments that do not fit, and a
  value outside the command's range, each with its own error, before
  anything runs.
- **Rust commands stay Rust values inside a Rust app.** They are encoded
  only where they leave it, so an app that sends nothing pays nothing.

## Consequences

- `#[derive(Commands)]` and `#[derive(CommandArg)]` write each type's
  encoder and decoder with its folder entry, from the same description, so
  the two cannot differ.
- `dukui::dynamic` is unstable (`unstable-dynamic`) until the SDK preview,
  when the other languages build on it. `dukui-driver` sends a command by
  its ID once a program outside an app has a way in, which comes with the
  actions protocol.
- A `Secret` and a `native` value have no encoding yet: they cross as a tag
  with the C interface, and the interface file for every language,
  `dukui.wit`, comes with it, in Phase 24.
- The two ranges of tags are not registered with IANA. They are in the
  range that is first come, first served, so they are registered before
  another program reads these bytes.
- A stored model written before this encoding holds a 64-bit integer as a
  number, which is still read.
