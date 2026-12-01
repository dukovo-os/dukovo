<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0783. A release is signed from a plan reviewed in Dukovo Ops, and the same flow deploys it, makes its images and publishes it

- Status: Accepted; puts the steps of [0778](0778-a-release-is-signed-on-a-yubikey-from-what-the-server-serves-once-its-gates-and-three-builds-agree.md) and [0779](0779-the-project-s-install-images-carry-the-release-as-the-server-serves-it-and-their-checksums-are-signed-on-a-yubikey.md) in one flow, and adds the release's GitHub page to it
- Date: 2026-11-30

## Context

ADRs 0778 and 0779 sign a release and its install images on a YubiKey,
each after the version is typed. Releasing 1.0.0-alpha.1 took more than
that: the three gates were started and watched on GitHub's pages by
hand, the third build was made and compared by hand, and the release
list's SHA-256, the commit, the tag, the notes and the `gh release
create` line were copied from one command's output into the next. Each
copy is a place for a mistake, and the release took an evening.

Two of its builds also differed for reasons that change no output file.
Cargo passes rustc `--diagnostic-width` and color flags when its output
is a terminal, and they were part of each crate's identity, so a build
in a terminal was another build than CI's. And the signing PC's LLD was
another LLVM's than its Clang, which rebuilt the ports differently.

## Decision

- **One status.** `./ob release status --json` says, in one line of
  JSON (format 1), where the release of the version main builds is: the
  checkout, the three gates on its commit, this PC's build beside CI's,
  what is signed and made in `out/`, what beta serves, and the tag and
  the GitHub page. Its `next` names the one step that moves the release
  on, and `why` says it in a sentence. It reads; the one thing it
  writes is CI's lists, once the reproducible run passed. Dukovo Ops'
  release card reads it every minute and shows one button.
- **The gates started from the tool.** `./ob release start VERSION`
  pulls main, checks that it builds the version with its notes and that
  this PC can build it, and starts each gate that has not run on the
  commit; `./ob release rerun VERSION` runs a failed gate's failed jobs
  again.
- **The notes in the repository.** A release's notes are
  `releases/notes/VERSION.md`, written and reviewed in the pull request
  that bumps the version, and checked by `./ob docs --check`. They hold
  one line where the download section goes, which is made from the
  release's files, so that the commands a tester copies to check them
  are never typed by hand.
- **Reviewed, then signed as reviewed.** `./ob release sign VERSION
  --preview` does everything `sign` does but sign: it writes
  `out/release-sign/plan.json`, with what will be signed, the files the
  GitHub page will get, the notes as the page will show them, and a
  digest of what the YubiKey will sign: the targets, their version and
  the roots, without the expiry or the time. Dukovo Ops shows it in a
  review window. `--expect DIGEST` then signs without the version typed,
  from the build the preview made, and signs nothing when the server
  serves anything new in between, as the digest then differs. `./ob
  release images VERSION --expect LIST` makes and signs the images only
  of the release whose list has that SHA-256. A PIN and a touch, twice,
  are all a person types.
- **Published by the tool.** `./ob release publish VERSION` checks the
  images as a tester does, with `openssl` and `sha256sum`, sends a
  signature the Rekor log has not answered yet, pushes the annotated tag
  `vVERSION` on the commit the release was signed from, and makes the
  GitHub release with the notes and the four files, a pre-release for a
  version with a pre-release part. Run again, it does only what is
  missing, and GitHub's SHA-256 of each file is checked against the
  signed checksums. A tag is never moved. `--notes-from main` takes a
  fix of the notes that merged after the tag.
- **Builds compared by what changes their output.** rustc's identity of
  a crate leaves out how messages are shown (`--diagnostic-width`,
  `--color`, `--error-format`, `--json`). LLD and LLVM's tools must be
  Clang's LLVM version, and `./ob doctor` and every build say so. A
  forced rebuild of a port rebuilds the ports that need it. Each build
  writes `toolchain.txt` beside its lists, and a build that differs from
  CI's names the first line of the two that differs. The reproducible
  workflow's second build runs in a terminal, as Dukovo Ops builds in
  one.

## Consequences

- A release is three buttons in Dukovo Ops once its notes have merged:
  Start the release, Review and sign, and Sign and publish, which signs,
  deploys, checks, makes and signs the images, and publishes. Each step
  is also a command, and `./ob release status` says which comes next in
  a terminal.
- A step that stops leaves the release where status finds it, and the
  button status names takes it on: Deploy and finish, Make the images
  and finish, or Publish on GitHub.
- The review needs the YubiKey plugged in, with no PIN, so that the plan
  names the key that will sign the checksums.
- The identity's format changed, so every port is built again once.
- The status reads GitHub about six times a minute while Dukovo Ops'
  release page is open, well inside GitHub's limits.
