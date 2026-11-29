<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0842. A reserved permission is defined by the release that brings it, in the manifest version there is

- Status: Accepted
- Date: 2026-11-28

## Context

ADR 0221 reserved the names of the permissions that later releases
bring, each "for the version that defines them", and the reader told a
manifest that asked for one that it comes with its release, "in a
later manifest version". Read plainly, release 1.1 would have to make
a manifest version 2 to let a bundle ask to show windows, and so would
every release after it that brings a permission: 1.2, 1.5, 1.6 and on.

A new manifest version is a heavy thing. Every manifest that wants the
new permission must be rewritten for it, every tool that reads
manifests must know two shapes, and a manifest of the new version is
refused whole by a system that is one release behind, though all it
lacks may be one permission the bundle marked optional.

A permission is not a change of shape. The list of permissions is
data (`bundle::permissions::LIST`): a name, the words the system
shows, how it is asked about and what it takes. The reader already
refuses a permission it does not give by its name, and says which
release brings it.

Release 1.1 needs two: `display` and `clipboard.read` (ADR 0841).

## Decision

- **A release that brings a reserved permission defines it in the
  list, in the manifest version there is then.** The manifest's
  version changes when its shape does: a field added, or one that
  means something new.
- **A Dukovo that lacks a permission refuses the bundle by that
  permission's name** and names the release that brings it:
  "`display` comes with Dukovo 1.1: this Dukovo reserves its name".
  The message no longer speaks of a later manifest version.
- **Release 1.1 defines `display`** ("Show windows", given at install)
  **and `clipboard.read`** ("Read the clipboard while not in front",
  asked about on first use). Neither takes anything besides `need` and
  `why`.
- **`background`** ("Keep running when its windows are closed") **is
  reserved for release 1.6**, not 1.1. Nothing in 1.1 closes a program
  whose windows are closed, so there is nothing for the permission to
  allow until the desktop shell starts and ends apps.
- This amends ADR 0221's rule for reserved permissions. Its rule for
  reserved fields stands: `entries`, `actions`, `display` (the field,
  what a bundle's windows ask of the desktop), `runtime` and `plugins`
  come with a manifest version that defines them.

## Alternatives

- **Manifest version 2 for release 1.1.** The cost above, paid again
  at each release that brings a permission, for no change of shape.
- **A field that says which release a manifest needs.** The
  permissions a manifest asks for say it already, one by one, and a
  system answers for each.

## Consequences

- A bundle that asks for `display` installs on Dukovo 1.1 and later,
  and is refused by name on what came before. A bundle that asks for
  it as optional is refused there too: the reader does not pass over a
  name it reserves, so that an older system never runs a program with
  less than its manifest was checked against.
- manifest.json(5) lists the two under the permissions and no longer
  under the reserved names.
- The list defines 31 permissions and reserves 18.
