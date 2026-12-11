<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1113. A managed person installs what a manager allows

- Status: Accepted
- Date: 2026-12-11

## Context

Anyone installs bundles for themselves, in their own `applications`
folder, and bundled(8) shows them a sheet of what each asks for (ADR
0384). A managed account's rules (ADR 1110) say whether its person
installs freely, asks a manager first, or installs nothing.

## Decision

- Before it installs a bundle for a person, bundled asks authd(8) with
  `install-check`: the person, the bundle's ID, its publisher's key, its
  name, version and publisher, whether it is an update, and what it asks
  for (all of it for a first install, what is more for an update).
  bundled asks for a first install and for an update that asks for more;
  an update that asks for no more is of an app allowed already, and is
  not asked about.
- authd answers `allowed` for a Standard account, for the rule `allowed`,
  or for an app a manager said yes to before, by its ID and key, and for
  an update that asks for more, by its version too. Under `never` it
  refuses. Under `ask`, the default, it files an ask (ADR 1111) and
  answers `asked N`; the install stops, saying that the ask waits for a
  manager, and the person installs it again once one says yes.
- An update that waits for a manager waits as one that waits for the
  person's yes, and the history says so once.
- A bundle whose ID another key takes (ADR 0592) is a first install: a
  yes to one publisher's app is no yes to another's.

## Consequences

- The sheet the person reads is the sheet a manager is told of: the
  bundle's name, its publisher and what it asks for.
- A program a person copies into their home and runs is not a bundle,
  and is not checked yet; a later rule of the kernel's, on which programs
  a managed person runs, closes that.
- Installs for everyone are root's, as before.
