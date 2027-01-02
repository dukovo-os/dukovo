<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1129. Signing out takes the programs saying what is unsaved, and shutting down asks by who is signed in

- Status: Accepted
- Date: 2026-12-12

## Context

Ending a session closes the person's windows, and a window may hold work
that is not saved. Asking the person about it is easy when they chose to
sign out, and wrong when someone else did: an administrator ending the
session, an account disabled, or a machine shut down by whoever stands at
a lock screen. Nothing in that case may wait for a person who is not
there, and nothing may show a locked person's windows to whoever is.

The power button on the sign-in, lock and secure screens adds a second
question: whose work is lost when the machine goes. One person at their
own secure screen loses nothing they were not told of. A visitor at a
lock screen could end someone else's day.

## Decision

- **Signing out can be held.** Sign out on the secure screen and
  `session sign-out` send windowd `sign-out`. windowd tells each program
  that has a session object `signing_out` (ADR 1128) and asks each
  toplevel of the others to close. The programs close their windows and
  say `unsaved` for each that holds the sign-out, then `done`. windowd
  waits at most 5 seconds. With every program done and no toplevel left
  open, it says `sign-out ready` to sessiond at once.
- **The sign-out sheet.** Otherwise windowd draws its own panel over the
  desktop: `These windows have unsaved work`, a row for each window with
  the program's name, its title and **Show**, then **Sign out anyway**
  and **Cancel**. A program that holds the sign-out with one window may
  leave its others open, as a browser does, and the sheet does not list
  them. Cancel has the keys first and Esc is Cancel. Show and Cancel end
  the sign-out, which tells the programs `sign_out_canceled` and
  sessiond that it was canceled, and Show gives that window the keyboard
  so the person can save. A program that has closed by then stays closed.
  Sign out anyway says `sign-out ready`. A press beside the sheet does
  nothing. The sheet goes when the session locks.
- **A sign-out nobody may hold** is forced: `session end N`, and every
  session when the machine shuts down or restarts. windowd sends
  `signing_out` with `forced`, shows no sheet, and says `sign-out ready`
  once every program said `done`, which here says that what is unsaved is
  kept, or after 5 seconds. A window that such a program leaves open is
  not waited for, as DukUI's apps leave theirs for the next sign-in.
  sessiond sends authd `end-screen-session` after `sign-out ready`, or at
  once for a session with no window server to ask or whose programs are
  paused, and ends one whose window server does not answer after 6
  seconds. An account that is ended or disabled ends at once, with nothing
  told: what it runs is not to run on.
- **Shutting down and restarting ask by who is signed in**, in sessiond
  (`power.rs`):
  - At the secure screen of an unlocked session with no other session,
    that session signs out as above, sheet included, and the machine goes
    when it has ended, or after 10 seconds if its window server does not
    answer. While the sheet asks the person the machine waits, and their
    Cancel keeps it on.
  - At a lock screen or the tiles with one locked session, no sheet shows,
    since it would show a locked person's windows to whoever stands there.
    The screen says `NAME is signed in.` and `Open programs will close, and
    work that is not saved may be lost.`, with Shut down and Cancel.
  - With other people signed in, the screen says `N other people are
    signed in.` (or `NAME is signed in.` for one), `They may lose work that
    is not saved.`, and asks for an administrator's password: the
    person's own at their secure screen if they are one, otherwise an
    administrator's name and password, which authd checks.
  - At the sign-in with nobody signed in, anyone may. With
    `power-at-sign-in = "administrators"` in session.toml(5) an
    administrator's password is asked first there, at lock screens and at
    the tiles, and for the one locked session the person's own.
- **Power goes through consoled.** sessiond asks consoled for `power off`
  or `power restart` on the loan's connection (`Ask::Power`), and consoled
  runs `poweroff` or `reboot` as its own menu does. consoled takes the line
  from the graphical borrower only, so another program cannot power the
  machine off through it. If consoled is away, the screen says so and
  nothing happens.
- **Every session ends before the machine does.** sessiond asks consoled
  for the power as soon as the password, if one was asked, is right, and
  asks nobody else: no sheet shows for the other people. However the
  shutdown was asked for, `shutdown` at a shell, the power button or a
  restart at night for an update among them, Spark tells the watchers of
  its power socket (ADR 1182) `shut-down` before it stops the first
  service. sessiond then signs out every session, forced, and answers
  `ready` when the last has ended. Spark waits for 10 seconds at the most,
  and longer for nobody, as a machine whose battery or host is about to
  cut its power must go. `poweroff --force` tells nobody.

## Consequences

- A person who signs out is told which windows hold work and decides. A
  person whose session is ended by someone else is not asked, and a
  program with a session object has a few seconds to save its drafts.
- A visitor at a lock screen cannot read what is open in a session, and
  cannot shut down a machine with other people's work on it without an
  administrator's password. With one locked session and the default
  setting, anyone at the screen can, having seen whose it is.
- The sleep entry waits for a later phase. The menu has Shut down and
  Restart only.
- A sign-out that a program holds forever ends after the 5 seconds, with
  the sheet naming the windows left.

## Alternatives considered

- **Always the sheet.** At a lock screen it would show the titles of a
  locked person's windows.
- **Always a password.** A machine with one person's locked session would
  need an administrator to shut it down, and a home computer has none to
  ask.
- **Powering off from sessiond.** sessiond runs as a service account.
  consoled already powers the machine for its own menu, and takes the
  request from the graphical borrower alone.
