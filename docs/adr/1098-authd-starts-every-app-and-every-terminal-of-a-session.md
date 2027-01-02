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
  see what they saw. When it ends first, the app is hung up. authd reads
  none of this and is no part of a run, so apps go on when authd starts
  again.
- **Signals.** SIGINT and SIGQUIT are a terminal's keys, which it sends the
  whole group: the app has one already that both the runner and who asked
  were sent. SIGTERM, SIGHUP, SIGUSR1 and SIGUSR2 are sent to a process, and
  a person who looks for the app by the name `bundle` finds two. Either
  passes them on to the app. A group that is sent one of these has the app
  hear it more than once. A sign-out is the exception: authd hangs up the
  whole login session, the app with it, and the runner, which knows its maker
  authd as the sender, adds no hangup of its own, neither for the signal nor
  because who asked is gone. An app that closes takes the first as the word to
  save, and may die of the next in the middle of that. A shell that hangs up
  its jobs as it ends is another sender, and what it sends is passed on.
- **A connection is the proof.** For each run authd opens a connection to
  bundled, says on it as root whose app it is and whether the person asked
  for it or a desktop launched it (`started`), and hands it to the runner,
  which says on it the one process it starts in the sandbox. authd writes
  one line and does not wait, so bundled being busy holds up nobody's
  sign-in. bundled answers from these connections alone which process is
  which app's (`run-of`), on a connection authd opened for the account.
  Any program of the person's opens a `watch` connection, so bundled counts
  those apart, and no number of them pushes out a run of authd's.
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
  person uses one. A windowless one, started for a client's call that takes
  no window, is told so by its runner (`DUKUI_STARTED_FOR=client` in its
  environment) and opens none until the person opens it, or a client calls
  for what only a window has.
  `screen-terminal` starts the terminal of Ctrl+Alt+T, as before, and
  `screen-ready` now also starts the one a session begins with, where the
  person's settings name nothing else. authd answers each with the process,
  and sessiond passes it to the window server, so it knows the session's
  terminals for the system's. A terminal that a program starts is a
  program's.
- **Whose desktop.** An app shows its windows on the desktop of the login
  session it was asked for in. Another desktop named in `WAYLAND_DISPLAY`
  is refused in words, since a person's own window server would see what an
  app draws. From a login session with no desktop, as over SSH, any desktop
  the person is signed in to may be named.
- **From a console** the person may also name a desktop they started there
  with `desktop`(1), but only while they have no screen session. Its socket
  is the person's, so a program of theirs that waits at a console can make
  one like it, have an app show there, see what it draws and type in it.
  Nothing tells the two apart. A person signed in at the screen works there,
  so nothing a console asks for is shown anywhere else, and the runner says
  why in words.
- **Who is an app to the window server.** Whoever connects to
  `wayland-0.apps` says which app it brings (ADR 0841), so in a screen
  session that socket is root's, mode 0600, and the window server refuses
  any connection that is not root's. This amends ADR 1120, which made it the
  person's. authd notes each runner it starts for a desktop before it runs,
  in `/system/live/authd/runs/PROCESS`, a folder only root enters: the
  account, the screen session if it is one's, how the app was started, and
  the app's ID. The runner asks authd for
  its connection, at its start and for each window server started again
  (`app-desktop`, ADR 0866). authd knows the asker by the kernel's word for
  its process, connects to that session's socket, writes `noted ID` on the
  connection and hands it over. The window server takes the runner only for
  that ID. A program with no note is refused.
- **An app that starts again.** An app that was updated while it ran ends
  with a status of its own to be started again (ADR 1093). Its runner does
  that, so that whoever asked for the app waits on, and a desktop needs to
  know nothing of it. The new version is another run to bundled, whose word
  the runner cannot open as root: it asks authd (`app-again`), which knows
  it by its note and tells bundled of the same app, started as before.
- **The notes outlast authd.** A process number is never used twice while the
  machine runs, so a note is of one runner. authd takes it away when the
  runner ends, and those whose runners ended meanwhile as it starts.
- **The terminals outlast sessiond.** authd names the terminals it started
  with each session that `screen-sessions` keeps, and sessiond tells the
  window server.
- **The service's folder is the person's own.** authd makes it, root's
  folder above it closed to them, and opens it with the rights a home is
  opened with: no root's bypass goes with it to a program that runs as the
  person.

## Consequences

- A run costs a request to authd, a process and a socket pair more than
  before. The target is 5 ms at most on the reference machine.
- A person's program can still start an app, and give it input at its
  terminal. It cannot make a process that passes for an app, nor listen
  where the app does, nor bring the desktop of a screen session a window as
  an app's.
- On a desktop that `desktop`(1) started at a console, the sockets are the
  person's, and a program of theirs can bring a window as any app's. No
  service for AI clients runs there.
- A person signed in at the screen who starts a second desktop at a console
  sees no app on it until they sign out at the screen. While they have no
  screen session, a program that waits at a console can still have an app
  show on a desktop of its own.
- An app finds a window server that was started again only while authd
  answers. The runner asks for 30 seconds, as it looks for the window server
  itself (ADR 0866).
- After authd starts again it knows of no terminal it started before, and
  neither does a sessiond started after that: a client in such a terminal is
  a program's until the person opens another.
- `ls` and bundled(8) follow the `/tmp`s of apps to their new place, which
  the person sees with an administrator's right alone. What an app had in
  `/tmp/.app-NAME` was erased at each start of the machine, so nothing is
  moved.
- The boot test `bundle-run` has a sandboxed command that authd starts take a
  pipe, stop with Ctrl+Z, go on with `fg`, exit with its own status, end with
  Ctrl+C, hear a signal sent to its runner alone, and hang up when the
  `bundle run` that asked for it is killed. `consent-cards` has a screen
  session's desktop start an app for its shortcut, `run-of` name it as
  launched and no longer once it ended, the service's folders refused to the
  person's `ls`, a program of theirs refused both ways to pass for an app on
  the desktop, and an app refused that was asked for on another one.
  `desktop-apps` has a bundle show a window on a desktop started at a
  console, and again after the window server was started again.
