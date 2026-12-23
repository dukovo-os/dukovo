<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0929. A boot shard builds the system before its tests, and the tests' timeout counts only them

- Status: Accepted; amends [0928](0928-a-pull-request-s-jobs-start-from-main-s-build-of-the-system-and-cargo-builds-only-what-changed-since.md); twenty-four shards since [0938](0938-the-boot-tests-run-on-twenty-four-shards-and-each-machine-keeps-memory-beside-the-boot-archive.md)
- Date: 2026-12-06

## Context

Each boot shard's `./ob test boot` step has a 45-minute timeout, so that
a test that hangs fails the shard with its logs rather than running for
the job's six hours, and the step built the system before its first
test. On main, which runs every boot test on twenty shards (`MOST_PARTS`
in `tools/xtask/src/test/affected.rs`), the boot tests now take some 660
minutes by `test/times.txt`, about 33 a shard, and the build from
nothing 12 to 17 minutes of the same step. Main's runs on 2026-12-06
failed on shards whose tests all passed, or were still passing, when the
45 minutes ran out: 2 and 8 on 7b2c75a8, 2, 8, 16 and 17 on 1ebf9a37,
and 8 and 17 on dbedd552.

Since [ADR 0928](0928-a-pull-request-s-jobs-start-from-main-s-build-of-the-system-and-cargo-builds-only-what-changed-since.md),
main's first shard already built the system in a step of its own, to
save it; the other shards, and every shard of a pull request, built it
inside the timed step.

## Decision

Every boot shard runs `./ob build --release` in a step of its own, with
a timeout of 30 minutes, before `./ob test boot`, which finds the system
built. The 45 minutes of the test step count only the tests, as their
comment says, and the build's own timeout still stops a build that
hangs. Main's first shard saves the build, made from nothing, as before.

Main's other shards still build from nothing rather than start from
main's last build: a restored build is what pull requests trust, and
main is where a build from nothing shows what a restored one could hide.

The job that deletes main's older builds runs its step in `bash` with
`pipefail`, so that a listing of the caches that fails fails the job
rather than deleting nothing.

## Consequences

- Main's shards no longer fail for the time the build takes, and a
  shard's job takes as long as before. A pull request's shard spends
  about a minute in the build step with main's build adopted.
- A shard's tests may take 45 minutes before the timeout stops them,
  about 12 more than a twentieth of them takes today: room for a test or
  two run again by `--retry`. As the boot tests grow toward 900 minutes
  by `times.txt`, that room goes, and `MOST_PARTS` has to grow first.
