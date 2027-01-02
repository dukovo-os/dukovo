<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1450. CI builds every port on four machines

- Status: Accepted
- Date: 2027-01-01

## Context

A change to the C library or to the system call interface has CI build every
port, and every other job of the run waits for that. ADR 0933 gave the build
120 minutes and asked for the job to be split, not given more time, once it
neared 100. With the build tools of ADR 1440 it took about 140 on 2027-01-01,
and a run was cut off two ports before the end.

The ports that an image needs (ADR 1448) took 24 of those minutes, and those
for bundles of the catalog 97. The longest of these are Ollama, CMake, the
two Pythons and the games, with five to twelve minutes each. What they need of
each other joins them into families, of which Go's is the longest, with about
30 minutes.

## Decision

- **The Ports job builds every port only when its caches hold none of the same
  C library.** Each port is built on it, so a cache of another one saves
  nothing. With one of the same, the job builds what changed, as before, in at
  most 120 minutes.
- **Else it builds the ports an image needs**, with `./ob ports --image`, and
  hands them on.
- **Three jobs beside each other build the others on top of them**, each with
  `./ob ports --part NUMBER/3`, which also packs the bundles of its part. Each
  hands on the files that it wrote.
- **A last job unpacks them into one tree**, checks that each port is built to
  its stamp, and saves the cache that the run's other jobs restore.
- **`ob` makes the parts.** A port is in one part with those it needs, so no
  part waits for another, and the families go one by one, the longest first, to
  the part with the least to do. The times it counts with are in
  `tools/xtask/src/ports.rs`. Nothing but the length of the parts depends on
  them, and a unit test holds the parts to about the same.
- **The nightly run builds them so too**, from nothing.
- **The other jobs' `./ob ports` steps allow 180 minutes**, for the run whose
  cache does not restore (ADR 0920).

## Alternatives

- **More ports at once on one machine.** Most of their builds already use all
  four processors.
- **The jobs that need only an image begin after the image's ports.** They
  would end an hour sooner, but the boot tests, which a run waits for last,
  install bundles. It would take a second cache of over a gigabyte.
- **One Cargo folder for the games**, which each build DukUI anew. It would
  save about 20 minutes of one part, and the games are projects of their own
  on purpose (ADR 1320).

## Consequences

- A build of every port takes about 75 minutes in place of 140.
- A port that uses a library it does not name in `depends` can fail in a part
  or come out without it, where one machine happened to have built the library
  before. It has to name it.
- A part that nears an hour wants a fourth part, which is one more number in
  the list in `ports.yml`.
