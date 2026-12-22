<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0841. A bundle's program reaches the desktop through a socket its runner hands windowd

- Status: Accepted
- Date: 2026-11-28

## Context

A bundle's program runs in a sandbox whose view holds the bundle's own
folders and little else (ADR 0225). The desktop's socket lies in a
folder of the person's `/tmp`, which is not in the view, so until now
no bundle could show a window.

Putting the desktop's socket into the view would let a bundle show
windows, and would tell the desktop nothing: the program would arrive
as one more program of the person's account, with every right the
person's own programs have. The desktop has to know that a connection
is a bundle's, which bundle's, and what the person allowed it (ADR
0840), and none of that may be the program's own word.

## Decision

- **Two permissions.** `display`, "Show windows", given at install,
  and `clipboard.read`, "Read the clipboard while not in front", asked
  about on first use (ADR 0842).
- **The desktop listens for runners at a second socket** beside its
  own: `wayland-N.apps` beside `wayland-N`, in the same folder, which
  no sandbox reaches.
- **The runner brings a socket for its app.** `bundle run`, for a
  program whose bundle holds `display` and whose own environment names
  a desktop, makes a folder of the person's alone beside the app's
  `/tmp`, binds a listening socket in it, connects to the runners'
  socket and writes one line with that socket as a descriptor:
  `app ID`, or `app ID clipboard.read`. windowd answers `ok` or
  `refused` and why (`display::apps`).
- **Whatever connects to that socket is that app.** windowd waits on
  it beside its own socket, and takes each program in with the
  bundle's ID and the grant the runner named.
- **The sandbox sees the folder at `/system/live/desktop`**, to reach
  and not to change. The program is started with
  `WAYLAND_DISPLAY=/system/live/desktop/wayland-0`, a whole path, and
  with `XDG_RUNTIME_DIR=/tmp/runtime`, a folder in its own `/tmp`, for
  what a toolkit keeps there.
- **The runner's connection is the app's lifetime.** The runner keeps
  it while the program runs. When it ends, windowd stops listening at
  the app's socket, and the runner takes the folder away. Programs
  that are connected stay until they end, which the runner sees to as
  it does for every run.
- **Who may bring an app.** Whatever connects to the runners' socket names
  the app it brings, so in a screen session (ADR 1120) the socket is root's
  and windowd takes apps from root's connections alone: authd connects for
  each runner it started, writes `noted ID` first, and windowd takes the
  runner for that app and no other (ADR 1098). On a desktop a person started
  at a console, windowd takes a runner's connection from the person's own
  account or root's. A program of theirs outside a sandbox can pass for any
  app there. At most 64 runners are connected, and one more is refused.
- **Without `display` there is nothing.** No socket, no variable, no
  folder in the view. With `display` and no desktop named, the program
  runs the same way. When the desktop refuses or does not answer, the
  program runs without windows and the runner says why on its standard
  error.

## Alternatives

- **`wp_security_context_v1`**, the Wayland protocol made for this.
  The sandbox engine connects to the compositor as a Wayland client
  and hands it a listening socket with strings that describe the
  sandbox. The runner is part of `bundle`, which speaks no Wayland and
  would have to; and the protocol has no place for a grant. windowd
  can serve it from the same list of sockets when a sandbox engine
  that speaks it is ported (`docs/deferred.md`).
- **The socket in the app's own `/tmp`.** The app can change its
  `/tmp`: it could take the socket away and put a link in its place
  for the runner to follow at its next start. A folder beside the
  `/tmp`, attached read-only, has neither problem. The keyring's
  socket is served the same way (ADR 0396).
- **One connection handed to the program as a descriptor**
  (`WAYLAND_SOCKET`). It serves the first process alone: a program
  that starts a helper of its own, as a browser does, could not show
  the helper's windows.
- **bundled as the go-between.** bundled is the system's and runs for
  everyone; the desktop is one person's. The runner already runs as
  the person, beside the program, for exactly as long as it does.

## Consequences

- A bundle shows windows in whichever desktop its command is started
  in, with no step of the person's.
- The desktop knows each window's bundle from a fact, and the rules
  that follow (the title bar's choice, the places of named windows,
  the clipboard) hold whatever a program in a sandbox claims, and in a
  screen session whatever any program of the person's does.
- Taking `display` or `clipboard.read` away stops the program, as
  taking any permission it holds does (ADR 0225): the socket outlives
  the grant, so the run does not.
- An app's programs share one socket for a run. Two runs of one bundle
  have a socket each.
- The grant for the clipboard is fixed for a run: given while the
  program runs, it holds from the next start.
