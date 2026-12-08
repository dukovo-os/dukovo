<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0925. ob clean keeps the build key, and an administrator may forget a key that is lost

- Status: Accepted
- Date: 2026-12-03

## Context

ob signs the bundles it packs with the build's key,
`out/bundles/build.key`, which it makes the first time
([ADR 0370](0370-ports-the-catalog-carries-are-packed-as-bundles.md)).
A computer binds an app's ID to the key of its first install, and keeps
that binding after the app is removed, so that no other key can take
the ID later
([ADR 0383](0383-bundled-installs-from-the-catalogs-an-administrator-trusts.md),
[ADR 0591](0591-removing-a-bundle-leaves-only-its-data-and-its-services-accounts-come-back-to-it.md)). Only the publisher's own
rollover file, or a catalog that vouches for the publisher, moves it
([ADR 0592](0592-a-catalog-that-vouches-for-an-apps-publisher-may-take-its-id-and-a-publisher-may-move-its-app-to-a-new-key.md)).

`ob clean` removed all of `out/`, the key with it. On 2026-12-02 a
checkout was cleaned, as [ADR 0924](0924-ob-lists-the-files-each-port-installs-and-removes-them-before-the-port-is-built-again.md)
asks once, and its next build made a new key. A game built there
before had been installed on a computer for everyone; the new build of
it was refused, "only its publisher's key may install it", and so would
every update of every bundle installed from that checkout. The old key
was gone, and nothing on the computer could forget the binding.

## Decision

- **`ob clean` keeps the build key.** It removes all of `out/` but
  `out/bundles/build.key` and `build.pub`, also with `--all`. A
  checkout signs its bundles with one key for as long as it exists.
  Two checkouts have two keys: `OB_BUNDLE_KEY` gives them one.
- **`bundle forget ID [--for-everyone]` forgets a binding.** It forgets
  the key, and the catalog, that the ID is bound to for the asker, or
  for everyone, which is an administrator's through `elevate`, and
  what that place's feed withdrew of it. A bundle of the ID signed by
  any key then installs as one of a key the computer does not know:
  after the sheet's warning, and bound to that key from then on.
- **Only a binding no bundle uses.** No bundle of the ID, of any of its
  lines, may be installed in the place: `bundle remove` comes first, so
  an installed app never runs under a binding it no longer has. A
  person's own binding and everyone's are forgotten apart, as they are
  made.
- **The old publisher's leavings go, as when a catalog takes an ID.**
  What its app kept in the place is set aside, never deleted, in the
  folders ADR 0592 names, and what people allowed its key is
  forgotten, so that another publisher's app starts with neither.
- **It is recorded.** `bundle history` keeps the key and catalog
  forgotten and since when they were bound, and the audit log says
  so.

## Consequences

- A checkout cleaned after this change packs bundles that install over
  those it packed before.
- A key lost before it, or a key of another checkout, needs `bundle
  remove` and `bundle forget` once on each computer, for each app.
- Anyone who can run `elevate` can move everyone's ID to a new key.
  They could already remove the app and install anything; what this
  adds is that the sheet's warning, not a refusal, then stands between
  the new key and the ID.
