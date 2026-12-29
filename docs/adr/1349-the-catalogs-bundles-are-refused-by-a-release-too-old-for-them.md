<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1349. The catalog's bundles are refused by a release too old for them

- Status: Accepted; amends [0625](0625-a-bundle-may-hold-linux-programs-which-run-in-a-linux-view.md)
- Date: 2026-12-29

## Context

Most programs that `ob ports` builds have the C library of the same tree in
them, which asks the kernel for what that tree's kernel knows. A kernel
refuses a flag it does not know, so such a program can fail on a release
older than the one it was built with. Those built for 1.0.0-alpha.2 do on
1.0.0-alpha.1: their C library names two flags as it opens a file,
`changes_by_owner` and `writes_by_user` (radix-directory(2)), that the older
kernel does not know, and no file opens.

*requires_os* is there to say so. But 1.0.0-alpha.1 does not look at it, and
it names a release by its number alone, so it cannot tell one alpha from the
next.

The C library could ask again without the flags. That would mend the opening
of files and nothing else: epoll(7) and the other calls that are new since
1.0.0-alpha.1 would still fail, in programs that count on them because they
were there when the programs were built.

## Decision

`ob ports` writes manifest version 2 into every bundle, also into one that
uses nothing version 2 adds. 1.0.0-alpha.1 reads version 1 only: it refuses
the bundle before anything changes, says to update Dukovo, and keeps the
version it has.

## Consequences

- An update of all bundles on 1.0.0-alpha.1 names those it could not take
  and goes on with the rest. A bundle new to the catalog waits for the
  update of the system.
- The catalog's bundles of version 1 stay as they are, and run on both.
- This works for 1.0.0-alpha.1 alone. A later release whose bundles do not
  run on 1.0.0-alpha.2 needs a *requires_os* that tells the alphas and betas
  of a release apart, or manifest version 3 (docs/deferred.md).
