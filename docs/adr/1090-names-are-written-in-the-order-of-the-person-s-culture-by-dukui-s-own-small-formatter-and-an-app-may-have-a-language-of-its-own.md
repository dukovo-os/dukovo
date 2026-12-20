<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1090. Names are written in the order of the person's culture by DukUI's own small formatter, and an app may have a language of its own

- Status: Accepted; built in part: names and a language for one app (Phase 23a, 3b); measures in the person's units wait for Phase 27, and lines as print sets them (justified, hyphenated and balanced lines, and ruby) for Phase 28
- Date: 2026-12-20

## Context

"Tanaka Hanako" and "Hanako Tanaka" are one person. A Japanese name in a
Japanese interface is written family name first and in an English one
given name first; an avatar's initials are a family name's first
character in one language and two letters in another. An app that joins a
given and a family name with a space is wrong for a quarter of the
people it shows.

ICU4X's person name formatter is experimental, and DukUI's text, numbers
and dates already go through ICU4X, so the data for names would be one
more compiled-in table with an interface that may change.

A person who reads their system in one language may read one app in
another, as Windows and Android allow, and the app should need no code
for it.

## Decision

- **`format::person_name(&name, NameStyle)` is DukUI's own small
  formatter.** A `PersonName` holds a given and a family name and the
  optional middle names, prefix, suffix and nickname. The formatter writes
  the family name first when both the language of the name and the
  language of the reader put it first, as Japanese, Chinese, Korean,
  Vietnamese, Hungarian and Khmer do, and the given name first otherwise, so a
  Japanese name reads "田中花子" in a Japanese interface and "Hanako
  Tanaka" in an English one. `NameStyle::Short` gives the name a culture
  uses alone, `Medium` the usual form, `Long` adds the prefix and the
  suffix and `Initials` gives an avatar its letters. A name an app holds
  as one string is shown as it is: `PersonName::from_one(text)` keeps it
  whole. The languages that put the family name first are a short list
  over what CLDR says about name order, kept beside the formatter; any
  other language is given name first.
- **A language for one app comes from windowd.** The person chooses it in
  Settings, windowd keeps it as `locale.apps` (an app's ID and a language,
  in `windowd.json`) and tells the app's windows that language as the first
  one of their look. `system::locale()` gives it, every component is built
  again as on any change of language, and the app writes nothing for it.
  `App::languages()` lists the languages the app's bundle carries, so the
  app's own preferences page may offer the same choice.
- **The rest of the record waits for its phases.** Measures
  (`format::measure` and its units, in the person's system) come with
  Phase 27's apps, and lines as print sets them with Phase 28.

## Alternatives

- **ICU4X's experimental person names.** One less table of ours, and an
  interface and data that may change under us; the list is short.
- **A name as one string.** What most apps do, which is wrong for the
  names this record is about.
- **A setting in each app.** Each app would write the choice, its storage
  and its page; the one setting also lets the system's pages and the app
  agree.

## Consequences

- The formatter replaces itself with ICU4X's when its person names are
  stable; the call and its styles stay.
- A language not in the list is given name first until the list gains it.
- A language chosen for one app reaches DukUI's formatters and messages
  through the same path as the person's own language, so numbers, dates
  and lists follow it too.
