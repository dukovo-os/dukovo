<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1341. The boot tests run on thirty-two shards

- Status: Superseded by [1348](1348-the-boot-tests-run-on-thirty-six-shards.md); amended [0421](0421-a-pull-request-runs-the-boot-tests-its-changes-reach.md) and [0938](0938-the-boot-tests-run-on-twenty-four-shards-and-each-machine-keeps-memory-beside-the-boot-archive.md)
- Date: 2026-12-26

## Context

Main's run of 4e57c317 stopped four of its twenty-four shards at the 45
minutes that a shard's tests may take. No test in them had failed. The boot
tests take some 910 minutes now, by that run and with 40 seconds for each
test that `test/times.txt` does not name, so about 38 minutes a shard. Each
shard makes its test images first, which takes another four to seven
minutes, so a slow machine or one long test passed the 45.

Two things grew. The tests of the desktop, of the SDK and of the file
manager came in, some of them ten minutes long. And the short tests, which
mostly wait for their machine to load the boot archive, take longer as it
grows: some that took 12 seconds in the middle of December take 28 to 37.

`test/times.txt` had fallen behind as well. It held 838 minutes for tests
that take 885, and the ones that it had wrong were not spread evenly.

## Decision

- `MOST_PARTS` is 32, about 28 minutes of tests each.
- `test/times.txt` has what main's run took for each test that outgrew its
  line by 15 percent and 5 seconds.

The time that a shard may take stays at 45 minutes. A longer one would need
no more machines, but each run of main would end later, and so would one with
a test that hangs.

## Consequences

- Eight more machines build the system for each run of main, some 25 minutes
  each.
- The broad sample that a change to the kernel or the C library adds to a pull
  request is 26 minutes of tests by the new times and was 20 by the old ones, so
  it takes three machines and not two.
- The boot tests may grow to about 1,100 minutes by `times.txt` before a
  shard has no room for a test that runs again.
