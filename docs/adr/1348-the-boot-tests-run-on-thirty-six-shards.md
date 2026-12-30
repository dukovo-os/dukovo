<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1348. The boot tests run on thirty-six shards

- Status: Accepted; supersedes [1341](1341-the-boot-tests-run-on-thirty-two-shards.md); amends [0421](0421-a-pull-request-runs-the-boot-tests-its-changes-reach.md) and [0938](0938-the-boot-tests-run-on-twenty-four-shards-and-each-machine-keeps-memory-beside-the-boot-archive.md)
- Date: 2026-12-28

## Context

Main's run of b0aa8526 stopped a shard at the 45 minutes that its tests may
take, and no test in it had failed. Its other shards took 38 to 44.

The boot tests take some 1,140 minutes now, with what the first test of a
kind makes for the rest and with 40 seconds for each test that
`test/times.txt` does not name: 35 minutes a shard, and four to seven more
for its test images. ADR 1341 put the limit of thirty-two shards at 1,100.

The tests that build DukUI's programs were kept in one shard, as each shard
that has one of them builds the programs again, for five minutes. Together
they are now longer than a shard's even share, and were then shared out one
by one, over three shards.

## Decision

- `MOST_PARTS` is 36, about 31 minutes of tests each.
- `test/times.txt` has the middle of what main's last three runs took for
  each test that had outgrown its line.
- Tests that need the same thing made first, and are longer together than an
  even share, go in as few shards as hold them.

The time that a shard may take stays at 45 minutes, for the reasons in
ADR 1341.

## Consequences

- Four more machines build the system for each run of main.
- The boot tests may grow to about 1,260 minutes by `times.txt` before a
  shard has no room for a test that runs again.
