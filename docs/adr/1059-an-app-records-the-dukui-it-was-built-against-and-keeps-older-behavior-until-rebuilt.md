<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1059. An app records the DukUI it was built against and keeps older behavior until rebuilt

- Status: Accepted
- Date: 2026-12-12

## Context

DukUI keeps growing: new widgets, new input, new rules, new protocols and
fixes to how things look and behave. Every app written against it must keep
building, running and behaving as its developer tested it, in every
language. A semantic version number says whether the API broke, but not
whether a default, a layout rule or the meaning of a key changed under an
app that did not change.

Two other ways were weighed. Never changing behavior freezes every mistake
into the kit. Changing behavior for every app at once breaks apps without
a rebuild, and the developer finds out from a user.

## Decision

- **An app records what it was built against.** The build writes the DukUI
  version into the bundle's manifest as `dukui.built-against`. The version
  is DukUI's own API version, separate from Dukovo's release, and is 0.x
  until the SDK preview (ADR 1027). A Rust app carries its own DukUI, and
  the record still decides what lives outside it: windowd, actionsd and the
  system's dialogs. Every other language also reads it for `libdukui.so`.
- **A change in behavior waits for a rebuild.** A minor version that
  changes what an existing app shows or does adds a named switch in the
  `gates` module. The runtime asks that one switch, never comparing
  versions where the behavior differs. Each switch is a row of
  `docs/dukui/behavior-changes.md`, which a test renders from the switches
  and fails on any difference, so a switch without its row does not pass.
- **Some changes are not gated:** a fix that makes DukUI do what the design
  says, a security fix, an accessibility fix, and the system's look, which
  the theme's tokens carry.
- **An app asks for the feature, never for the version.**
  `system::supports(Feature)` says whether the machine has a feature and
  this DukUI knows it. `Feature` is `#[non_exhaustive]`, a feature added
  later is false on an older DukUI, and no API gives app code the version.
- **Tests run as any version** and with any answer: the test hooks
  `set_built_against` and `set_supports` apply to the calling test's thread.
- **The promise has more parts**, decided here and built later: an
  old-apps suite that keeps every release's samples and runs each against
  the next; previews opted into in each language's own way; names DukUI
  keeps for itself; versions on every format DukUI writes, with a rule for
  what an older reader does with a newer one; deprecations with a
  replacement a machine applies (`dukui fix`, `migrations.toml`); and
  old majors of `libdukui.so` kept installed beside the newer one.

## Consequences

- DukUI's first gated change adds the first row to the table and the first
  caller of `gates::is_on`; until then the table is empty.
- This record, the switches with their table and `system::supports` come
  with the macros and commands folder, as do the `format` key and the
  reserved names. The skippable parts of the value encoding are its two
  ranges of tags (ADR 1023).
- The old-apps suite, `dukui fix`, `migrations.toml`, previews in every
  language, the element stream's versions, the versioned worlds of
  `dukui.wit` and the policy for how long a major version lasts come in
  Phase 24, when 1.0 makes the promise.
- Until the manifest has the `dukui.built-against` key, a Rust app is read
  as built against the DukUI it is compiled with.
- Every gated change costs a row, a test of both behaviors and a later
  migration note, which is the price of not breaking an app.
