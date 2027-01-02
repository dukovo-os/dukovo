<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0920. CI names its ports cache by the ports' stamps, and a phase branch's pushes keep it

- Status: Accepted; a build of every port is split over four machines, since [1450](1450-ci-builds-every-port-on-four-machines.md)
- Date: 2026-12-01

## Context

[ADR 0560](0560-ci-builds-the-ports-once-a-run-and-runs-a-failed-boot-test-again.md)
builds the ports once a run, in a job every other job waits for, and
caches them. In the week to 2026-12-01 a pull request's run still took a
median of an hour to its gate, and 26 of 55 runs built every port, 36 to
71 minutes of it, one port after another. Four causes made those builds.

- **The cache was evicted.** A ports cache is about 1.9 GB, and the
  repository's Actions cache held 10 GB, which GitHub trims by age. A
  pull request's own cache was gone by its next push: one built all 75
  ports on three pushes in a row under the same key.
- **The key did not name what the ports are built from.** It named a
  hash of `ports/`, `abi/` and `rust-toolchain.toml`, then one of all of
  `tools/`, so a change to any of ob's files gave a new key while the
  ports stayed as they were. A run that found its key still restored the
  whole cache and ran `./ob ports` to learn that nothing was to be built.
- **A phase branch had no cache.** CI runs on pushes to `main` alone, and
  a pull request finds only the caches of `main`, of the branch it merges
  into and of its own runs. Every pull request into a phase branch whose
  system call headers or C library differ from `main`'s built every port
  on its first push.
- **Downloads failed for hours.** GitHub's release downloads answered
  HTTP 618 for much of 2026-11-30. curl's `--retry` tries again only
  after 408, 429, 500, 502, 503 and 504, so a port fetched from a release
  failed its run at once.

## Decision

- **`./ob ports stamps` prints each port's stamp** without fetching or
  building anything: the stamp `./ob ports` compares to decide whether
  to build a port again. A stamp counts only what ob writes before the
  first port builds (the port's directory, the toolchain's wrappers and
  cross files, the system call headers, the toolchain's versions) and
  the stamps of the ports it needs, so all of them are known up front.
- **The cache is named by the stamps:**
  `ports-host-<Clang>-<the C library's stamp>-<a hash of all the stamps>`.
  When a cache of that name exists, the Ports job builds nothing and
  restores nothing, and the jobs after it restore that cache. Otherwise
  it restores the nearest cache, one of the same C library before any
  other of the same Clang, builds what the stamps say changed, and saves
  the result under its own name.
- **The job checks the name it saves under.** After a build, each port's
  stamp in `out/ports` must be the one `./ob ports stamps` printed; the
  job fails if one is not, as something a build makes went into a stamp.
- **A stamp depends on the tree alone.** ob empties the folders whose
  files go into every stamp (the toolchain's `bin`, `meson`, `autotools`
  and `cmake` folders, and the system call headers) before it writes
  them, so a file left there by an older ob, or by a restored cache,
  counts in no stamp.
- **The Ports job is a workflow of its own**, `ports.yml`, which `ci.yml`
  calls. A push to a `phase/` branch runs it alone, both the runner's
  build and the build container's (ADR 0330), so a pull request into
  that branch finds the branch's ports. One run at a time builds for a
  branch, and none is cut off.
- **A job that restores no ports cache builds every port in time.** Its
  `./ob ports` step allows 75 minutes, as the Ports job's does: a build
  of every port took about 70 minutes on 2026-12-01, and a job whose
  restore fails, or whose run could not save the Ports job's cache, is
  then slow rather than failed.
- **The repository's Actions cache holds 100 GB**, set in its Actions
  settings, against GitHub's default of 10 GB. Each GB above 10 costs
  $0.07 a month; caches unused for 7 days are dropped.
- **ob's downloads try again after any failure**: five more times, ten
  seconds apart, with curl's `--retry-all-errors`. The checksum each
  recipe pins still decides what is kept.

## Consequences

- A run whose ports are cached spends the Ports job on building ob and
  printing the stamps, with no build and no restore of the ports, and
  the jobs after it start sooner.
- A change to `tools/` that does not reach a port's build no longer
  builds any port. A change to the system call headers or the C library
  still changes every port's stamp: most ports link the C library
  statically.
- What goes into a stamp must stay what ob writes before the first port
  builds. A stamp that counted a build's output would fail the Ports job
  on its first build, rather than name every cache after it wrongly.
- A phase branch's push runs the Ports job and the build container's
  ports, an hour or more of runner time when the ports changed and a few
  minutes when they did not.
- The cache costs up to $6.30 a month, and fewer runs pay for a build of
  every port. The organization's budget for Actions cache storage must
  allow it: once the cache passes 10 GB, a budget it reaches makes the
  cache read-only, no job saves, and every job builds every port.
- A download from a host that stays down now fails after about a minute
  of tries rather than at once.
