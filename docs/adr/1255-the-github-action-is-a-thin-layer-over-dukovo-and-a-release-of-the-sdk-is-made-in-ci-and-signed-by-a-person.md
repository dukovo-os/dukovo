<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1255. The GitHub Action is a thin layer over dukovo, and a release of the SDK is made in CI and signed by a person

- Status: Accepted
- Date: 2026-12-24

## Context

An app's repository should test each change on Dukovo as the developer's
computer does, and say in one place what it found. That takes `dukovo`,
the SDK, Rust and, for tests on a machine, QEMU, on runners that begin
empty. Developers on other CI systems need the same without GitHub.

An Action runs in other people's jobs, at times beside a key that signs
their app. A changed Action would reach all of them at once.

The SDK itself has programs for six systems, packages, a test machine's
image, and since the preview window came, programs beside `dukovo`. Making
these on one person's computer leaves out macOS and Windows, and nobody
could say later what they were made from.

## Decision

- **`dukovo-os/setup-dukovo` brings `dukovo` and keeps what is slow to
  make;** `dukovo` does the rest, as on any computer. Its scripts hold no
  step that a developer could not type. `dukovo new --github` writes the
  workflow: a job that checks, tests and packs, one that publishes at a
  version's tag, and one that signs the feed again each week (ADR 1248).
- **It is written in this tree,** in `userspace/programs/sdk/setup-dukovo`,
  and used by this tree's CI on Linux, macOS and Windows at each change of
  the SDK. `ob sdk --action FOLDER` lays out a release of it.
- **A release of it names the hash of each `dukovo` it brings.** A job thus
  runs the program that release was tested with, whatever a server or a
  cache holds. The SDK's packages are checked against their signed index,
  as everywhere.
- **`dukovo` writes the report.** Where `DUKOVO_REPORT` names a folder,
  `check`, `test` and `pack` leave there what they found, and `dukovo
  report` makes a page of Markdown from it: what is to fix with its line,
  the tests that failed with their words, golden pictures side by side,
  what the app asks for that the main branch's did not, and its size. The
  Action shows it as the job's summary. It writes no comments, so it needs
  no right to.
- **What a job keeps for the next** is the SDK, by week, and the build of
  the crates, by month and lock file. A job with a key takes nothing from
  a cache.
- **`dukovo`'s windows are programs of the same release,** in the index as
  `dukovo` is. `dukovo` fetches the one of its own version when a window is
  first opened, unless it lies beside it. A server or a job that opens none
  never has them.
- **`sdk-release.yml` makes a whole release in one run:** the packages, the
  test machine, the programs for six systems, the Action and the container.
  Then it writes, checks, tests and packs a new app with them on Linux,
  macOS and Windows, by the Action. It publishes nothing and holds no key.
  A person signs the index of what it made, in the same sitting and with
  the same tool as a release of Dukovo, and uploads it.
- **The index is signed again every three weeks,** by the same person with
  `ob sdk --index --renew`. It is good for a month, so that nobody can
  serve an old one as new, and after that no computer and no job fetches
  the SDK.
- **The Linux programs run on systems with glibc 2.34 and later,** the
  oldest that long-term systems still in support have. The job fails when
  a program asks for a newer one.
- **`ghcr.io/dukovo-os/sdk` is the same for other CI systems:** Debian
  stable with `dukovo`, one SDK, its Rust and the test machine. Any user a
  system runs a job as may use it.

## Alternatives

- **An Action written in TypeScript.** It would do the same with a few
  hundred packages of npm's in every job that signs an app.
- **An Action that takes the newest `dukovo`.** A job's result would change
  with no commit to explain it, and a stolen upload would reach every
  repository.
- **A comment on each pull request.** It needs a token that may write, and
  a pull request from a fork gets none, so the changes that need a report
  most would have none.
- **CI signs the SDK's index.** A release would take no person, and one bad
  change to a workflow could hand every developer another toolchain.

## Consequences

- A new project's first push is checked, tested and packed, and its
  package can be fetched from the run.
- The Action has a release for each release of `dukovo`, since it names the
  program.
- An app on another CI system is tested in the container with the same
  commands. Only the report has to be shown by that system's own means:
  `dukovo report` prints it.
- The programs for macOS and Windows carry no signature of those systems
  yet, which each shows a warning for.
- The container is for x86-64 alone.
