<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1026. Every visible string is translated, the person's data, or formatted, and Fluent formats it where it is read

- Status: Accepted
- Date: 2026-12-18

## Context

A DukUI app shows text to a person in the person's language, to a
screen reader, to a log and to a client that drives the app in English.
A string that was formatted when it was made, and kept, shows in the
language of that moment for ever: an error kept in state stays in the
old language after the person changes it. A literal typed into a view
is a string nobody translated.

## Decision

- **Everything a person reads is a `Text`**, and a `Text` is one of
  three things: a message made by `t!` (an ID and its arguments, never
  words), words from the person's data shown as they are, or words
  marked `Text::verbatim` that are never translated. A `String` is
  data. A `&str` is none of them, so a literal does not compile as
  text, and searching for `verbatim` finds every exception.
- **A `Text` is formatted where it is read.** `Translations::format`
  turns it into words when it is drawn or sent to the screen reader,
  in the person's languages as they are then; a client's error and the
  log read it through English. A `Text` kept in state follows a change
  of language, and a change of language rebuilds every view.
- **Messages are Fluent** (`fluent-bundle`, with `fluent-langneg`
  choosing among languages). English is built into the program: `t!`
  and `#[derive(Commands)]` embed each message's English source, with
  the terms and messages it refers to, so there is no registry and no
  build script. A reference that no English file defines stops the
  build. DukUI's own messages (IDs that start with `dukui-`) are built
  in too, in English.
- **The other languages are files in the bundle**, read at run time:
  `i18n/<language>/*.ftl` for the app, and
  `libraries/<name>/i18n/<language>/*.ftl` for each library the bundle
  gathered. A translation is added without rebuilding the app. The
  app's messages win over a library's in every language.
- **A message falls back by itself.** The person's languages are tried
  in order, then the English the program carries, so a half-done
  translation shows English only where it is missing. A translation
  that cannot be formatted with the arguments its message has is passed
  over for the next language. A translation reads the bundle's English
  terms where it defines none of its own.
- **Arguments are isolated.** Bidi isolation marks go around each
  argument, so a name in another script cannot reorder the sentence
  around it.
- **Direction comes from the person's first language**, by its script
  where the tag names one, by the script its language takes in the
  tag's region where that reads the other way (`pa-PK` is written in
  Arabic letters), and by its language otherwise. Layout mirrors from
  it (`.keep_direction()` opts a piece out).
- **`dukui::i18n::check()` is a test helper.** It reads the crate's
  `i18n/` folders and fails on a message the English no longer has, a
  message whose arguments differ from the English, a plural select
  whose keys are not plural categories, or a number it cannot format.
  A select is a plural when it selects on `NUMBER(..)` or its English
  keys are all plural categories, so one on a gender passes.

## Alternatives

- **Translating when a string is made.** Simple, and wrong after a
  change of language for anything kept.
- **A registry or a build step that collects messages.** Makes the
  English a second place to keep in step with the source; embedding it
  at the call keeps one.
- **Gettext catalogs.** Plurals and agreement are left to the
  program's own code, where Fluent's messages carry them.
- **Shipping every language inside the program.** Adds a language only
  by a new build and a new release.

## Consequences

- A literal reaches the screen only through `t!`, `Text::data` or
  `Text::verbatim`, and a reviewer can see which.
- A bundle may carry any number of languages with no change to the
  program, and a language with no file shows English.
- Number, date and list formatting, and the test languages `en-XA` and
  `ar-XB`, come with the formatting work that brings ICU4X's data. Until
  then golden images of right-to-left layout set the direction directly.
