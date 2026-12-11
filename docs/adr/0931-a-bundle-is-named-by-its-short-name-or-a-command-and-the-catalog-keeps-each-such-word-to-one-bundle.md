<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0931. A bundle is named by its short name or a command, and the catalog keeps each such word to one bundle

- Status: Accepted
- Date: 2026-12-11

## Context

`bundle install ID` takes a full ID (ADR 0383), and so do `remove`,
`info`, `update` and the rest. People know an app by its short name,
which names its folders (ADR 0930), or by the command they run: `bundle
install meander`, `bundle install rg`. A catalog's targets say each
bundle's ID, version and name, not its commands. Two bundles of one
catalog may share a last part or a command today, and nothing stops a
catalog from listing both.

## Decision

- **An installed bundle** is named, wherever a subcommand names one
  (`info`, `remove`, `forget`, `update`, `rollback`, `hold`, `unhold`,
  `history`, `run`, `grant`, `revoke`), by its full ID, its folder name
  (`notes-2`, `node@24`), or a command that exactly one bundle installed
  for the asker or everyone adds, tried in that order; last, by the
  folder name an ID bound to a key there would have, as one removed with
  its data kept is. A command that several bundles add, such as the lines
  of one ID, is answered with their IDs to choose from. bundled turns the
  word into the full ID first, so each request is served as before; what
  programs ask (`ask`, `watch`, `folders`) keeps full IDs. `run` of a
  command runs that command.
- **A catalog bundle** (`bundle install`, `bundle sheet`) is a full or
  base ID a catalog lists, as before; or else every bundle of the
  catalogs read whose short name, with `@LINE` for a line, or one of whose
  commands is the word. One ID installs as its ID would: one line's full
  ID when the word names one line, else the ID, whose newest line
  installs. The bundles of several IDs are named in the answer, each with
  its catalogs, and none is installed; the person names one by its ID.
- **An operand is a file** only with a `/` or the `.dkv` extension, so a
  word is never taken for a file of that name in the working folder.
- **Targets list commands**: `custom.commands`, sorted, left out when a
  bundle has none. A system that reads `custom` field by field passes
  over it. bundled keeps them in a `commands` file beside its index of a
  catalog, not in the index, whose lines the release before reads (ADR
  0454).
- **Dukovo's catalog keeps words to one bundle.** `catalog-repo sign`
  refuses targets in which a short name or a command belongs to two
  base IDs, before the key is asked for; lines of one ID share theirs. A
  listed target without `commands` takes them from its bytes in the store
  when it has them.

## Consequences

- `bundle install meander` works for every bundle of Dukovo's catalog,
  and `bundle remove meander` for every installed one.
- A word can still name two bundles across catalogs, or the folder name
  `-2` an app got on one machine; both answer with the IDs to choose
  from, and the folder name is shown by `bundle list` and `bundle info`.
- A target signed before this decision is found by its short name, and by
  its commands only once a signing fills them in.
- `bundle install notes` in a folder that holds a file `notes` looks in
  the catalogs; `bundle install ./notes` installs the file.
