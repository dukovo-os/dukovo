<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0847. `desktop` keeps the session, and starts the window server again

- Status: Accepted
- Date: 2026-11-28

## Context

Until now `desktop` was the window server: one process that made the
socket, started the person's command, borrowed the screens and drew.
When it ended, for whatever reason, the desktop ended, the command was
asked to end, and the person was at the console.

A window server is the largest program a desktop has, and the one
that changes most. It has to be replaced by an update without the
person losing their session, and a fault in it should cost the person
a moment and not their work. Both need something that outlasts it:
the address programs find the desktop at, the person's command, and
the knowledge that the desktop is still wanted.

What outlasts the window server has to be small enough not to fail
itself, and must hold nothing that a new window server could not
build again.

## Decision

- **`desktop` is a keeper.** The command a person types makes the
  runtime folder and the two listening sockets (ADRs 0712, 0841),
  starts the window server, and starts the person's command once the
  window server says the desktop is up. It draws nothing, reads
  nothing from the sockets, and links none of the window server's
  state: it waits for its two children and for signals.
- **The window server is the same program, started as `windowd
  --serve`**, with the sockets and a pipe handed down as descriptors
  whose numbers the option names. `/system/commands/desktop` and
  `/system/commands/windowd` are one program under two names, so the
  kernel names the keeper `desktop` and the window server `windowd`.
- **The window server says it is up on the pipe.** It writes one line
  once it has the screens and listens, and closes the pipe. The
  command is started only then, so its first connection finds a
  desktop that can show a window, and a window server that cannot
  start ends the desktop before any program of the person's ran.
- **How the window server ended says what comes next:**
  - status 0: the person ended the desktop, with Ctrl+Alt+Backspace
    or with SIGTERM, SIGHUP or SIGINT. `desktop` asks the command to
    end and ends with 0.
  - status 75: it was asked to make way for another, with SIGUSR2, as
    after an update. Another is started, told that it is not the
    first (`--again`). The screens may still be on their way back from the
    one before, so this one asks consoled for them for up to two seconds.
  - a signal ended it, or it ended with a panic's status: the same,
    and `desktop` says which on its standard error.
  - any other status: the window server said why the desktop cannot
    go on, and `desktop` ends with that status.
- **A window server that does not stay up is not started for ever.**
  At most 3 are started within 60 seconds. When the third of them
  ends, the fourth is not started: `desktop` says so and ends with 1.
- **A window server that is started again does not give the screens
  back.** Its last picture stays on them, consoled draws nothing for
  five seconds (ADR 0702), and the next one borrows the screens
  within them and draws its first frame over that picture.
- **When the command ends**, `desktop` asks the window server to end
  with SIGTERM, ends it with SIGKILL if it has not after 5 seconds,
  and ends with the command's status.
- **Signals are sent to `desktop`**, which passes SIGUSR1 (read the
  settings again) and SIGUSR2 on to the window server and ends the
  desktop at SIGTERM, SIGHUP and SIGINT.

## Alternatives

- **One process that starts itself again with exec(2).** It keeps its
  descriptors without a second process. A fault does not leave a
  process in a state to exec from, and that is the case that matters
  most.
- **Spark as the keeper**, with the window server as a service of the
  person's. Spark runs the system's services, as root or as service
  accounts, at boot or on a connection; it has no sessions of people
  (ADR 0713). A per-person service manager is a larger thing than
  this, and nothing else needs one yet.
- **The command as the window server's child, as it was**, with the
  keeper starting only the window server. The command would end with
  each window server, which is what the keeper is there to prevent.
- **Hand the programs' open connections to the new window server.**
  Wayland's state is objects on both ends of each connection; a new
  server has none of them. The programs connect again, and their
  windows are put back by name (ADRs 0729, 0848).
- **No limit on restarts.** A window server that fails at its start
  would be started in a loop, with the last picture frozen on the
  screens and the consoles unreachable.

## Consequences

- An update of windowd is `pkill -USR2 -x desktop`: the person sees a
  frame stand still and the windows of programs that speak the
  session protocol come back (ADR 0848). Programs that do not connect
  again lose their windows; the UI kit of release 1.4 connects again
  for every program built with it.
- The first start of a desktop costs one more process and one more
  exec. The keeper sleeps in poll(2) and is woken by a signal or a
  child.
- A person's command must not count on the window server's process
  number, nor on the desktop being one process.
- A keeper ended with SIGKILL leaves its window server and its command
  running, with nothing to start another window server. Nothing sends
  it that signal but a person.
- A window server that is started again while another console shows
  is refused the screens by consoled, as any program not of the shown
  console is, and the desktop ends with its status
  (`docs/deferred.md`).
- Every boot test of the desktop now passes through the keeper, and
  `desktop-session` ends the window server both ways and checks that
  another takes its place.
