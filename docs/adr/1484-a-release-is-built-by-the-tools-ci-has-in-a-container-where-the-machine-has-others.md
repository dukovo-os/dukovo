<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1484. A release is built by the tools CI has, in a container where the machine has others, and from a branch of its own where it is a small one

- Status: Accepted; amends [0535](0535-a-release-is-built-twice-by-ci-in-different-places-and-must-come-out-the-same.md), [0779](0779-the-project-s-install-images-carry-the-release-as-the-server-serves-it-and-their-checksums-are-signed-on-a-yubikey.md) and [0783](0783-a-release-is-signed-from-a-plan-reviewed-in-dukovo-ops-and-the-same-flow-deploys-it-makes-its-images-and-publishes-it.md)
- Date: 2027-01-01

## Context

A release is signed once three builds of its commit agree: CI's two and the
maintainer's (ADR 0457). Another version of Clang or LLD makes other programs
of the same sources, so the maintainer's computer needs CI's own, which are
the packages of Ubuntu 24.04. A computer that moves on to a newer system no
longer has them, and the other tools of a port's build move on with them.

ADR 0783's flow starts a release from main. A release with a few fixes alone
is made from the one before it, on a branch of its own, while main holds work
that is not ready to ship. `ob release sign` takes a commit of a `release/`
branch already (ADR 0778).

## Decision

- **The release is built in the pinned container on any other system.**
  `ob release build`, and the builds that `sign`, `images` and `verify-build`
  make, run as `./ob --container release ...` where `/etc/os-release` does not
  say that the system is Ubuntu 24.04 or made from it. CI's runners and the
  container are, so they build as before. The container writes into the
  checkout's `out/`, so each later step finds what it did. It keeps its
  build in `target/container`, apart from the computer's own, and sees it as
  `target`: a few programs keep the path that they were built at, which is
  then the same as in any other build. The checkout is at `/dukovo` there,
  the name that a build writes for its path (ADR 0535). That name is put in
  the path's place anywhere in a compiler's arguments, so a short path such
  as `/src`, which is a part of others, would change what is built.
- **The YubiKey stays with the computer.** `images --unsigned` makes the
  stick and the ISO and stops before their checksums. The container runs that,
  and the computer then shows the checksums and signs them. `sign` uses the
  container for its build alone.
- **The flow takes the branch that the checkout is on** if it is a `release/`
  branch, and main if not: `status` compares with it, and `start` pulls it and
  starts the checks on it.

## Alternatives

- **Install CI's packages beside the system's.** They ask for libraries that
  the newer system replaced, and only the compiler would be CI's.
- **Always build in the container.** CI's two builds are made in different
  places so that one place's habits show; they would become one place.

## Consequences

- The first build in the container compiles every port again, into
  `target/container`. Later ones are as quick as the computer's own.
- Podman or Docker must be there. `status` says so before a release starts.
- A port can take in what its build finds on the machine: patch and OpenSSH
  keep the paths of `ed` and `xauth`, which CI's runners have. The container
  has them too.
- The container and CI's workflows name Ubuntu 24.04; they and `ob` move to
  another one together, and a unit test holds `ob` to the container's.
