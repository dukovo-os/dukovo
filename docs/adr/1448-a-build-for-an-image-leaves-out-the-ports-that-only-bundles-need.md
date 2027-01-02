<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1448. A build for an image leaves out the ports that only bundles need

- Status: Accepted
- Date: 2027-01-01

## Context

`./ob build`, and with it `image`, `run` and `test`, built every port that
had changed: those that Dukovo's image is made with, and about as many that
go into bundles of the catalog, which no image holds (ADR 0370). A first
build of a tree made Go, PostgreSQL, PHP, Podman and CMake before it
started Dukovo. The bundles' tests did not use those builds as they were:
they take the packed `.dkv` files, which another command makes.

On Dukovo itself (ADR 1445) it is more than time. The build of each of
those ports would have to work there before Dukovo could build an image.

## Decision

- **A command that builds on the ports builds only those the image
  needs.** Left out are the ports with a `[bundle]`, and the libraries and
  tools without one that only bundles and wheels are built with, which are
  listed in `tools/xtask/src/ports.rs`. It says how many it left out.
- **`./ob ports` builds them all**, and packs the bundles, as before.
- **A boot test that installs a bundle has its port built and packed
  first**, as before.
- **The image's list of licenses names what was built for it**, so the
  libraries that only bundles hold are no longer in it.
- **A unit test reads every recipe**: a port left out has no file in the
  image, and no port that is built needs one.

## Alternatives

- **An option of `./ob build`.** Everyone who starts with Dukovo would
  have to know it, and nothing is lost without the other ports.
- **Finding the list from what needs what.** The image's own programs
  link some of the ports, which no recipe says: with QEMU in the catalog,
  pixman would look as if only a bundle needed it.

## Consequences

- A library that only bundles use and that is not listed is built for an
  image too, which costs its time. One that is listed and that a program
  of the image comes to need fails the link in a fresh tree, and has to
  leave the list.
- A change to a bundle's port that does not build shows at `./ob ports`,
  which CI runs, and no longer at `./ob build`.
