<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1430. An app's permission can be answered in the web console, with a proof for each answer

- Status: Accepted; amends [0224](0224-grants-and-the-trusted-permission-prompt.md)
- Date: 2026-12-29

## Context

A permission asked on first use or with a warning is asked only where no
program can answer: a text console's bottom line or the desktop's secure
screen (ADR 0224). Over SSH, on a serial line and in the web console the app
is refused, so a server without a screen cannot start using Podman or most of
the catalog's command-line tools, which run with the person's access.

A browser gives the system neither its own line nor its own keys. Something
must stand in for them that a program running as the person does not have.

## Decision

- **The web console asks.** The person presses Allow on the Containers page
  or an app's page, reads the system's words, and proves it is them with
  their password, app code or passkey. The proof is asked for every yes, also
  while the console is unlocked. Only a lasting yes is offered, for the
  permissions an app's first run would ask.
- **Whose.** People answer for their own account. The machine's, which is
  root's, is for an administrator. Nobody answers for another person.
- **Words.** authd starts a fixed program as root, and bundled prints the
  words from the sealed manifest, with the SHA-256 of the app's signed list.
  Nothing is held while the person reads: there is no question number.
- **Answer.** The page sends the yes, the hash and the proof. authd checks the
  person and the proof, counting a wrong one with those of sign-in and unlock,
  and starts the program that gives. A passkey's challenge is made for that
  session and that yes alone.
- **bundled asks authd** (`permission-proven`) whether the process that asks
  was started for a proved yes to just this account, app, permission and list.
  authd says so once. bundled refuses a list that differs from the installed
  one. So a script of root's that runs the hidden command gets nothing.
- **Only a session** has the routes. API tokens, AI clients and scripts cannot
  say yes. The question is fetched after a press in the browser, never pushed.
- **Taking away** is the action `apps.revoke`, or `apps.revoke-machine` for
  the machine's, with no proof, as `bundle revoke` asks none.
- Every yes is in the audit log, and its person is told at their next sign-in.

## Rejected

- **Questions that authd holds, each with a number.** It adds state that must
  be cancelled with sessions, time limits and restarts. The list's hash and a
  proof in one request bind the yes as well.
- **Answering over SSH.** Every character there passes through programs that
  run as the person.
- **Pushing a question to the browser** while a command waits in SSH. Any
  program could then put questions before the person when it picks, and people
  learn to press yes.
- **Counting the unlock as the proof.** A program, or a passer-by at an
  unlocked browser, could answer.

## Consequences

- A refusal names the web console and the command for the machine's own screen.
  The person runs their command again: nothing waits.
- On an account with no second step, a stolen password is enough. A program
  that runs as the person can imitate a password prompt, then sign in to the
  console and say yes, which the machine's own screen would not allow. The
  thief already runs with the person's access, and gains only a yes for an app
  that is already installed. A second step at the console closes it.
- An unlocked administrator can add a second step or set a password, and so
  make a proof. That gains nothing: the unlock already runs commands as root,
  which can write the list of answers itself. Nobody else can unlock.
- admind is trusted to show the words it is given. It cannot say yes itself.
- A server with neither a screen nor the web console still cannot answer.
