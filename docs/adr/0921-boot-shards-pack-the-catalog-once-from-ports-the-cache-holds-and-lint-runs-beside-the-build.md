<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0921. Boot shards pack the catalog once, from ports the cache holds, and lint runs beside the build

- Status: Accepted
- Date: 2026-12-01

## Context

With the ports cached ([ADR 0920](0920-ci-names-its-ports-cache-by-the-ports-stamps-and-a-phase-branch-s-pushes-keep-it.md)),
a boot shard on 2026-12-01 still spent about 20 minutes before its first
test, and a third of that went on work another step or another shard
also did:

- Its `./ob ports` step built bat and ripgrep again, about two minutes.
  The ports cache keeps their builds, but packing their bundles reads
  the notices of the crates they link from Cargo's registry, and CI's
  Rust cache prunes the registry to the workspace's crates.
- The same step packed every bundle of the catalog, about three minutes,
  one after another, and the tests packed them all again for a shard
  with a test that installs them.

The job that lints, builds and makes the images took about 28 minutes,
ten of them formatting and Clippy, and the Windows file sharing and
VirtualBox jobs boot its images only after it ends.

Building independent ports at once would shorten a build of every port
too, but each port installs into the one sysroot the next ones build
against, and a port's configure script takes whatever it finds there:
built at once, a port would find another that is not among those it
needs, or half of one, depending on which finished first.

## Decision

- **A port's crates are fetched by themselves.** When a port's build is
  kept but the crates it links are not in Cargo's registry, ob fetches
  each from crates.io, checked against the SHA-256 the port's own
  `Cargo.lock` records, into `target/ports/sources/crates`, where it
  fetches the crates recipes pin and which the ports cache holds. Their
  notices are read from there when the registry lacks them.
- **Bundles are packed at once**, as many as the machine has CPUs. Each
  is packed from a folder of its own into a file of its own.
- **A boot shard builds and packs no ports of its own** when the cache
  the Ports job named restores: every port is up to date in it, and the
  tests pack the catalog's bundles when one of the shard's tests
  installs them. Its `./ob ports` step runs only when another cache
  restores instead.
- **Lint is a job of its own**, beside the job that builds the system,
  its docs and its images.
- Ports are still built one at a time.

## Consequences

- A boot shard starts its tests about five minutes sooner, and the
  shards together use about 100 fewer runner minutes a run.
- The images the Windows file sharing and VirtualBox jobs boot are ready
  about ten minutes sooner. Lint needs a runner of its own, which builds
  ob and restores the ports again, about three minutes.
- A test that installs the catalog's bundles must make
  `needs_packing` true, as before; no step packs them for every shard any
  more, so one that does not fails on CI as it does on a fresh checkout.
- A crate whose source is in neither place is fetched with the network,
  as building the port again did.
- Building ports at once waits for each port to build against a sysroot
  of only the ports it needs.
