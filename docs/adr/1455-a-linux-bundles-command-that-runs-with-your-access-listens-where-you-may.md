<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1455. A Linux bundle's command that runs with your access listens where you may

- Status: Accepted
- Date: 2027-01-02

## Context

A person's session may listen on the ports from 1024 (ADR 0257), and so
may each program of theirs. A command of a bundle that runs with your
access is such a program, with all you hold (bundle(1)): `git`, `python3`
and the compilers listen as the shell does.

A Linux bundle's command gets its capabilities one by one, as it runs in a
Linux view (ADR 0625). ADR 0625 gives it "the network", and what it got was
to connect out and to reach the local network. So `node`, `npm` and `npx`,
which a person allows to run with their access, could not listen on any
port, and no development server in a project worked. The unit tests of the
web console found it when Dukovo ran them (ADR 1445): a server and a client
in one test, both Node.js.

## Decision

- **A Linux bundle's command that runs with your access may listen on
  every port that you may**: from 1024 for a person, and on every port for
  root, as with `elevate`.
- It gets that as a capability narrowed to listening, from the one that the
  session holds. A session that holds none gives none, and the command runs
  without.
- **What is confined stays as it was.** A Linux bundle's program in its
  sandbox listens only on the ports that its manifest asks for and you
  allow, and a program of `linux run` on none.

## Alternatives

- **The bundle of Node.js asks for `network.listen`.** Permissions are for
  the sandbox, and a command that runs with your access is outside it. It
  would be a second question about less than the first one gave.
- **`linux run` may listen, too.** It runs a program that came from
  anywhere, which is confined for that reason.

## Consequences

- A development server in Node.js works as on Linux, and so do the packages
  that start one.
- The firewall decides who reaches it from another computer, as for any
  program of the person's.
