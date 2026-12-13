<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1139. The holder of the logins capability signals a login session, whoever runs its processes

- Status: Accepted
- Date: 2026-12-12

## Context

authd ends a screen session by signaling every process of its login
session (ADR 1121): SIGHUP when the person signs out, SIGKILL when the
session is ended forced or its keeper failed. It sent them by `kill`,
which the kernel allows a caller only for processes of its own user in
its own POSIX session or resource domain, or below it (ADRs 0214 and
0526). The processes of a session authd started are below it. After
authd starts again, it takes the sessions the kernel still has back
(ADR 1120), but their processes are below Spark now, not below authd,
and every `kill` was refused. So `session end` ended nothing, and a
sign-out left the person's programs running. authd also counted the
session ended and took it back a second later, since its keeper still
ran.

## Decision

- **`signal_login`** (`radix-process`(2), interface version 18) sends a
  signal to every process in the login session it names, whoever runs
  it, and answers how many it reached that were not ending and had not
  that signal pending. It looks in the kernel's object store, not the
  POSIX process tree, so a native process that a session's process made
  is reached too. It needs the same capability
  as `new_login` and `join_login`: the `people` domain with the write
  right, which Spark gives authd alone. Any other domain is refused with
  `not_permitted`. Signal 0, a signal past the last and session 0 are
  refused with `invalid_argument`.
- **As `kill` would deliver it.** The signal is sent from the caller,
  as SI_USER with the caller's process number. SIGKILL and SIGSTOP still
  spare a number space's process 1 from inside its space (ADR 0631),
  which authd never is. Zombies are skipped.
- **authd signals every session this way**, whether it started the
  session or took it back. A process may make another as it ends, so
  authd sends SIGKILL until the answer is 0, as it ends an account's
  processes (ADR 0220). When the kernel refuses, authd keeps the session
  and answers `failed`.
- **Ending a session authd took back.** authd hears only its own children
  end, so after it asks such a session to end it looks every 100 ms, for
  up to 30 seconds, whether the keeper has gone; later, sessiond's next
  request finds it. When the keeper of such a session ends, authd ends
  what is left: SIGKILL after a forced end, otherwise SIGHUP, since it
  cannot read the exit status of a keeper it did not start.

## Consequences

- An authd that started again ends screen sessions as the first one did:
  `session end`, a sign-out and a failed keeper all end every process of
  the session.
- The right to name login sessions now carries the right to signal them.
  Its one holder is the service that starts every person's sessions, and
  that service could already end them while it ran.
- The `login-sessions` boot test checks that `signal_login` from a
  program that is not authd is refused. `session-switching` ends a session
  that authd took back after it restarted.

## Alternatives considered

- **`stop` on the session's resource domain** (`radix-resource-domain`(2)).
  authd drops the screen domain's capability after the keeper starts, and
  the person's programs run in their own domain, which holds their other
  sessions too. Stopping it would end every session of theirs.
- **Asking the session's keeper to end it.** The keeper's user is the
  person's, but the person's programs run in another domain and may start
  POSIX sessions of their own, so the keeper may not signal them either.
- **Asking Spark, which every process is below.** That would add a request
  that Spark answers for one caller, carrying a right the kernel already
  keys to authd's capability.
