<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0938. The boot tests run on twenty-four shards, and each machine keeps memory beside the boot archive

- Status: Accepted; thirty-two shards since [1341](1341-the-boot-tests-run-on-thirty-two-shards.md); amends [0421](0421-a-pull-request-runs-the-boot-tests-its-changes-reach.md) and [0929](0929-a-boot-shard-builds-the-system-before-its-tests-and-the-tests-timeout-counts-only-them.md)
- Date: 2026-12-23

## Context

Main's boot tests failed from two causes that grow with the system.

**Memory.** GRUB loads the boot archive, the whole system, into the memory
of a machine that starts from it, as most boot tests' machines do. The
archive takes 409 MiB on d0f56d21, and eleven tests gave such a machine
512 MiB. On d80eae51 the archive grew by 10 MiB: `admin-commands` then had
its services stopped for want of memory, and `swap` a child that found
nothing left to swap out. Both failed in words that do not name the
archive, and on main alone: the pull request that added the 10 MiB ran
neither. `certificates` and `dirty-limit` had failed the same way before.

**Time.** On twenty shards the boot tests took 35 minutes each by
`test/times.txt`, some four more go into the test images before the first
test, and the step stops at 45: a shard with one slow machine or one test
run again passed it. Part of the 35 was the same work done several times.
The eight tests of DukUI's windows run programs that the first of them in
a run builds, about four minutes, and the shards spread the eight over
six machines, each of which built them.

## Decision

- **The machines.** A boot test whose machine starts from the boot archive
  gives it at least 1 GiB. `ob test` refuses to run any boot test while a
  machine of any of them, chosen or not, would keep less than 256 MiB
  beside the archive it built, and names the tests: so the pull request
  that adds to the archive learns of it, in those words. An installed
  system's machine, which loads the small startup archive, keeps 512 MiB.
- **`swap`** fills 1152 MiB of its 1 GiB, with an area of 1.5 GiB, which
  has room for everything it fills and its child's copies.
- **The shards.** `MOST_PARTS` is 24, about 30 minutes of tests each.
- **What tests share.** `in_shard` counts the building of DukUI's test
  programs as it counts the packing of the catalog's bundles: once a
  shard, with the first test that needs it (`PREPARATIONS` in
  `tools/xtask/src/test.rs`). It shares out the tests that need one of these
  together, as one long test, as long as they take no more than an even share
  of the whole. So the eight tests share a shard, whatever time is measured
  for each, and their lines in `test/times.txt` hold their own time alone.

## Consequences

- A run builds DukUI's test programs once and not six times, which saves
  some 20 minutes of machine time. Four more machines build the system,
  which costs more than that; the run ends sooner, and has room for a slow
  machine and for tests run again.
- The archive may grow to 768 MiB before a boot test's machine needs more
  memory.
- As the boot tests grow toward 960 minutes by `times.txt`, the room for a
  test run again goes, and `MOST_PARTS` has to grow first.
