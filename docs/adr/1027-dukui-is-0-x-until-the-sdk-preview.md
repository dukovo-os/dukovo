<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1027. DukUI is 0.x until the SDK preview

- Status: Accepted
- Date: 2026-12-12

## Context

DukUI's API is what apps are written against for years, in Rust and in
every language projected from it (ADR 1021). The first apps written on
it are Dukovo's own, built while the kit grows over several phases. A
promise of stability made with the first crate would hold every early
mistake for a decade; no promise at all leaves app authors with nothing
to plan on.

## Decision

- **DukUI is versioned 0.x until the SDK preview** (Phase 24). Breaking
  changes are allowed before then; each is listed in the change log
  with how to update, and the system's own apps are updated in the same
  pull request.
- **From 1.0, no breaking change within a major version.** New things
  are additions; a deprecated thing stays until the next major version,
  for at least two minor versions, with a warning that says what to use
  instead.
- **The gates come early.** `cargo semver-checks` runs in CI on `dukui`
  and `dukui-macros` from the first crates, as advice until 1.0 and as a
  gate from it; the C interface's soname carries its major version.
- **The API leaves room from the start.** In the crates apps depend
  on, `dukui` and `dukui-macros`, public enums and option structs are
  non-exhaustive, options are builder methods, traits apps must not
  implement are sealed, and no dependency's type appears in the public
  API. The crates beneath them, such as `dukui-platform` and
  `dukui-tokens`, are seen by no app and change with them.
- **Protocols follow Wayland's rule** in every version: a new version
  adds, never changes (ADR 1020).

## Alternatives

- **1.0 with the first crates.** Every early mistake would be kept for
  a major version, or broken against the promise.
- **0.x with no date.** App authors would have no point from which
  their code keeps building.

## Consequences

- The kit can change shape while Dukovo's own apps prove it, at the
  cost of updating those apps with each change.
- Breaking changes are visible as they happen, in the change log and in
  semver-checks' advice, so the 1.0 review starts from a list.
