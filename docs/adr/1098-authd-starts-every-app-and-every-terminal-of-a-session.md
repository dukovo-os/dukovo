<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1098. authd starts every app and every terminal of a session

- Status: Accepted
- Date: 2026-12-22

## Context

The service that lets AI clients use a person's apps (section 43 of the
DukUI design) decides by who asks: an app that declared its client, a
person who typed a line in a terminal, or any other program, which the
person is asked about each time. So it has to know which processes are
apps and which are terminals.

Neither a program's file nor its place in the process tree says so. A
person's program can run any sealed file, with an environment that has it
load what the program likes, and keeps every right to a process it made
after `exec` (ADR 1097). An app's runner, `bundle run`, was itself such a
process: the shell or the program that started the app made it. An app's
own `/tmp` was `/tmp/.app-NAME`, open to the person's other programs, with
the sockets the app listens on in it.

`elevate` had the same question for administrators' commands, and authd's
start of them answers it.

## Decision

- **One way in.** `bundle run`, and an app's command by its name, ask authd
  for every run of a person's app in its sandbox (`run-app`, `authd`(8)).
  authd starts the runner, `bundle run-started`, as the person, from
  `/system/commands`, with a clean environment, in a view it builds itself.
  The view has the person's files, and none of their folders among those
  libraries are loaded from. Commands with the person's own access (ADR
  0225), add-ons, and the apps of root and of the system's accounts are not
  used through the service, and run as before.
- **Beside who asked.** The kernel starts the runner in the process group
  and at the terminal of the program that asked (`start_beside`,
  `radix-process`(2)), as a child of authd's. The app has that program's
  terminal, pipes and files as they are, and a shell's job control sees one
  job. No second pseudo-terminal is needed, as `elevate` has, since an app
  is no more trusted than what runs at that terminal already, and nothing
  the app writes passes through another program.
- **The link.** Who asked keeps one end of a socket pair and the runner the
  other. It says what to run, passes on the signals sent to it, and hears
  how the app ended or that it stopped, so `timeout`, `wait` and scripts
  see what they saw. When it ends first, the app is hung up. authd holds
  nothing of a run and reads none of this, so apps go on when authd starts
  again.
- **A connection is the proof.** For each run authd opens a connection to
  bundled, says on it as root whose app it is and whether the person asked
  for it or a desktop launched it (`started`), and hands it to the runner,
  which says on it the one process it starts in the sandbox. authd writes
  one line and does not wait, so bundled being busy holds up nobody's
  sign-in. bundled answers from these connections alone which process is
  which app's (`run-of`), on a connection authd opened for the account.
  After bundled itself starts again it knows of no run, and refuses to
  name one until the app is next started.
- **An app's own `/tmp`** is `/system/live/bundled/tmp/NUMBER/NAME`. The
  folder above the person's is root's with mode 0700, so no program of
  theirs walks to it. authd attaches it to the runner's view, and it is
  still `/tmp` to the app. An app that takes what others hand it listens at
  `$XDG_RUNTIME_DIR/dukui/ID.sock` there, where ID is its bundle's, and
  bundled gives a connection to it (`reach`). Only the app can have bound
  it, so the place proves the app.
- **The desktop's own starts.** `screen-app` starts an app for a session's
  window server, noted as launched, in front or quietly: a quiet app's
  windows open behind the one in front, without the keyboard, until the
  person uses one. `screen-terminal` starts the terminal of Ctrl+Alt+T, as
  before, and `screen-ready` now also starts the one a session begins with,
  where the person's settings name nothing else. authd answers each with
  the process, and sessiond passes it to the window server, so it knows
  the session's terminals for the system's. A terminal that a program
  starts is a program's.
- **Whose desktop.** An app shows its windows on the desktop of the login
  session it was asked for in. Another desktop named in `WAYLAND_DISPLAY`
  is refused in words, since a person's own window server would see what an
  app draws. From a login session with no desktop, as over SSH, any desktop
  the person is signed in to may be named.

## Consequences

- A run costs a request to authd, a process and a socket pair more than
  before. The target is 5 ms at most on the reference machine.
- A person's program can still start an app, and give it input at its
  terminal. It cannot make a process that passes for an app, nor listen
  where the app does.
- `ls` and bundled(8) follow the `/tmp`s of apps to their new place, which
  the person sees with an administrator's right alone. What an app had in
  `/tmp/.app-NAME` was erased at each start of the machine, so nothing is
  moved.
- The boot tests `bundle-run` and `desktop` hold the start, its signals and
  job control, and the refusals.
