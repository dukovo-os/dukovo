<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0923. A crate ob fetched counts only whole, and every ports restore drops the Rust cache's leftovers

- Status: Accepted
- Date: 2026-12-01

## Context

Since [ADR 0921](0921-boot-shards-pack-the-catalog-once-from-ports-the-cache-holds-and-lint-runs-beside-the-build.md),
a job that packs a kept port's bundle fetches the crates the port links
into `target/ports/sources/crates` when Cargo's registry does not hold
them. CI's Rust cache saves all of `target/`, after a cleanup that
deletes what is not Cargo's and goes on past what it cannot delete, so a
folder ob fetched there can come back with part of its files.

On 2026-12-01 a boot shard fetched onig_sys for bat, and its Rust cache
then saved what its cleanup left of that folder. The next push's boot
shards restored that cache, and ob counted the folder as the crate,
since it looked only for the folder. Packing bat then found no
`oniguruma/COPYING`, the notice of the C code the crate builds, and six
shards failed before their first test.

Every job that builds ports already dropped `target/ports` after the
Rust cache restored and before the ports cache did, for the same reason
with Go's module cache. The jobs that only pack the bundles did not.

## Decision

- **A crate ob fetched counts only when it is whole**: when the files
  in its folder are those ob noted beside it as it unpacked them, as
  for a release archive. A folder that lost a file is fetched again.
- **Every restore of the ports drops what the Rust cache kept of their
  sources first.** `.github/actions/restore-ports` removes the folder
  that holds them before it restores, so the jobs that pack the bundles
  do as those that build the ports did. The Ports job keeps its own
  step, as its nightly run restores nothing.

## Consequences

- A job builds and packs the ports on what the ports cache restored,
  never on the Rust cache's leftovers, and outside CI a crate that lost
  a file is fetched again rather than failing the bundle's licenses.
- Checking that a fetched crate is whole lists its files, a few
  milliseconds a crate each time the licenses are read.
- The Go and Linux suites, the soak run and the benchmarks drop their
  own step for this, which the action now takes.
