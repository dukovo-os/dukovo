<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1141. `ob ports` builds the wheels before the Python applications' ports

- Status: Accepted
- Date: 2026-12-12

## Context

ADR 0936 builds a Python application's port on the wheels of `ob
wheels`, which are built on the other ports. On a new tree, `ob ports`
then failed on Open WebUI, naming each of its 46 compiled packages whose
wheel was not built, and the developer had to run `ob ports
--no-python-apps`, then `ob wheels`, then `ob ports` again. `ob catalog
sign` already ran those three steps itself.

## Decision

- **`ob ports` builds the other ports, then the wheels, then the Python
  applications' ports**, as `ob catalog sign` does, through one function
  both call. Each port and each wheel is built again only when what it
  is built from changed, so a tree whose wheels are up to date costs
  only their check.
- **`--rebuild` names a port of either step**: a Python application's
  port is built again in the last step, any other in the first.
- **`ob ports --no-python-apps` is unchanged**: it builds neither the
  wheels nor these ports, and CI's Ports job still runs it.

## Alternatives

- **Keep the three commands and a clearer error.** Every new tree, and
  every change to a port the wheels are built on, would still stop
  halfway with a list of packages; the order is fixed, so ob can run it.

## Consequences

- The first `ob ports` on a new tree takes longer, by the wheels' build.
