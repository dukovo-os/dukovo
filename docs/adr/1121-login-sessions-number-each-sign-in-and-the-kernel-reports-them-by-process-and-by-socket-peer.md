<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1121. Login sessions number each sign-in, and the kernel reports them by process and by socket peer

- Status: Accepted
- Date: 2026-12-12

## Context

A program that serves a person's session needs to know whether a client
is in it. The window server of ADR 1120 and the services that follow it
must tell a program in the graphical session from one that reached them
from a text console, an SSH session, a job or a share. The POSIX session
(ADR 0061) cannot say it: a person's programs may start sessions of their
own, and a graphical session has no controlling terminal. The connection
report of ADR 0840 names the peer's process, user and group, and a process
number is not a sign-in.

## Decision

- **A login session is a number and a kind.** Every process has one. The
  kinds are `none` (0: a service, or the kernel's own), `screen` (1), `console` (2),
  `ssh` (3), `web` (4), `job` (5), `share` (6) and `help` (7), the
  `LoginKind` of `radix-process`(2), interface version 17. A child that `fork` makes,
  and a process made for another, take their maker's login session; no
  process changes its own.
- **The number is the number of its first process.** It is never used
  again while the machine runs, because process numbers are not. A screen
  session's number is its keeper's.
- **Only authd names one.** `new_login` gives a process the caller made, and
  which has not run, a login session of its own and answers its number;
  `join_login` puts such a process in an existing session, which a live
  process must be in. Both fail with `busy` once the process has run, and
  `join_login` with `invalid_argument` for a number no live process holds.
  `new_login` refuses the kind `none`. Both need the capability of the
  `people` resource domain with the write right, which Spark gives authd
  alone in SLOT_DOMAIN (its service file's `people = true`, ADR 0630) and
  every other domain refuses with `not_permitted`. The right to name login
  sessions has the same single holder as a new kind of object would, and
  needs no new startup slot and no new Spark permission.
- **Written once.** The field is set before the process first runs, under
  the process table's lock that spawn already takes, and read without a
  lock after: it never changes.
- **`socket_peer`** (`radix-file`(2), interface version 15) reports the
  peer of a connected Unix socket: its process, user, group, login session
  and its kind. The values are those of the moment the connection was made,
  or the listening began, as `socket_state` gives the rest. A service reads
  them to tell whether a client is in the session it serves. They are
  copied in the connect path's existing critical section, so no new lock is
  taken. A Unix socket that is not connected fails with `not_connected`; a
  network socket answers zeros.
- **`/processes/N/status`** (`radix-proc`(5)) has a line `login: NUMBER
  KIND`, for example `login: 412 screen`.
- **authd starts every session in one.** A console sign-in is `console`,
  an SSH session `ssh`, the web console's terminal and its workers `web`, a
  job `job`, a share's worker `share`, a help session `help`, and a screen
  session's keeper `screen`. authd starts `login --screen` with
  `join_login`, in the keeper's session. An elevated command joins the login
  session of its asker, so an elevated window belongs to the screen session
  it shows in.
- **`session-of`.** authd answers `session-of LOGIN` for root and for
  sessiond with the session's account, kind, terminal, start time and, for
  `ssh`, the client's address. It answers for a screen session, and for
  the other kinds authd started and still has.
- **The account `session`.** sessiond runs as it, numbered as a service's
  (100 to 999), and the name is reserved. sessiond may `check` any account,
  and `passwd` for the person at the screen with their current password,
  which a person's own program may do only for itself.

## Consequences

- who(1), w(1) and users(1) list a screen session, which has no terminal,
  as `screen N`, from the process whose number is the login session's.
- The `login-sessions` boot test covers both calls and the status line.
- A program in the graphical session is told from one outside it by its
  login kind: not `screen`, or a `screen` session other than the one the
  program serves.

## Alternatives considered

- **A new kind of object for the capability to name logins.** It would
  have one holder too, authd, and add a startup slot, a Spark permission
  and an object kind to every place that lists them. The `people` domain's
  write right is held by authd alone already, and the domain is what a
  session starts in.
- **The POSIX session or the process group.** A person's program can make
  its own, and a graphical session has no terminal to key it by.
- **A number authd counts.** It would need a counter and a rule against
  reuse. The first process's number is unique already.
