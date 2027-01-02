<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0933. A build of every port is given 120 minutes

- Status: Superseded by [1450](1450-ci-builds-every-port-on-four-machines.md)
- Date: 2026-12-06

## Context

ADR 0920 gave each `./ob ports` step in CI 75 minutes, as a build of
every port took about 70 minutes on 2026-12-01. A change that every
port builds on, to the C library or to the system call interface whose
headers the ports include, has CI build every port, and so does the
nightly run, which restores no ports cache.

The ports have grown since: libffi, a dynamic Python and Python 3.12
beside 3.15 (ADRs 0911, 0912 and 0917), and maturin for the wheels (ADR
0914), and Python's own build takes longer. On
2026-12-06 the nightly build of every port took 61 minutes, and the
first build of every port after a change to the power interface (ADR
0932) was cut off at 75 minutes with 80 of its 83 ports built. The
build container's step already allows 120 minutes.

## Decision

- **Every `./ob ports` step allows 120 minutes**: the Ports job's, the
  Wheels and boot jobs' for when no ports cache restores, and the Linux
  suite's, as the build container's does.
- **The jobs around them allow for it**: the Wheels job 150 minutes,
  the Linux suite's job 300.

## Consequences

- A change to the C library or the system call interface builds in one
  run, with room for the ports to grow by half again.
- A port that hangs fails after 120 minutes rather than 75.
- Once a build of every port nears 100 minutes, the Ports job needs
  splitting, not a longer timeout.
