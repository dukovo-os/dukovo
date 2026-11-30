<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0843. An elevated program's windows are kept apart, as far as a desktop that runs as the person can

- Status: Accepted; what windows hold is passed to the desktop's own reader alone since [0881](0881-the-desktop-s-screen-reader-is-a-program-of-its-own-on-a-connection-no-other-program-has.md)
- Date: 2026-11-28

## Context

An administrator runs a command as root with `elevate` (ADR 0251).
Until now such a command could show no window: `elevate` gives it an
environment of its own, which names no desktop, and root sees the
person's `/tmp` at another path.

A window that acts as root is a different thing from the windows
around it. On a desktop where every program may read every other's
keys, send it clicks or copy what it shows, any program of the
person's is root as soon as such a window opens. Windows drew this
line with its integrity levels (a lower program cannot send messages
to a higher one's windows); X11 never did, and Wayland's core protocol
gives no program a way to another's windows at all, which is the
stronger start.

Two things have to hold for the person: they can tell an elevated
window from one that only looks like it, and nothing they run without
elevation works that window for them.

## Decision

- **`elevate` hands the desktop on.** Run where the environment names
  a desktop, it sends authd the path of the desktop's socket. authd
  puts the path where the elevated command sees it (a path in the
  asker's `/tmp` lies under authd's folder for that account), takes it
  only if it is a socket of the asker's in a folder of theirs that
  nobody else can open, and sets `WAYLAND_DISPLAY` to that whole path.
  A path that fails is left out and the command runs with no desktop.
  A help session's commands get none.
- **Root's program in a person's desktop is elevated** (ADR 0840),
  through whichever socket it came.
- **An elevated window has a frame of its own**, which is windowd's
  pixels on every side: the theme's elevated tones (amber), a shield
  where the icon is, and the word "Administrator" before the title.
  The values are rows of the theme table (ADR 0719).
- **No program draws on that frame.** An elevated window's title bar
  is never shared (ADR 0720): its program is answered that the bar is
  full whatever the settings say, and the window's menu does not offer
  the choice. No other window is given the frame, and a program's own
  pixels are inside it, so a window that paints an amber bar of its
  own has it inside an ordinary frame.
- **What an elevated program copies is offered to elevated programs
  alone** (ADR 0844).
- **windowd offers no interface by which one program acts on
  another's windows**: none sends keys or pointer events to another
  program, takes the keyboard from it, or reads its pixels. Every
  global that comes later and does such a thing is offered only to
  the programs that may have it, and refuses an ordinary program's
  request that names an elevated window. That covers capture
  (`screen.capture`), injected input (`input.control`) and what the
  accessibility interface tells of a window.
- **In root's own desktop nothing is marked.** Every program there is
  root's, and there is no one to keep apart from.

### How far it holds

windowd runs as the person (ADR 0713). A bundle's program in its
sandbox cannot reach windowd's process, its memory or its sockets'
folder, so against a bundle the separation holds as written.

A program that runs with the person's own access can do to windowd
what the person can: stop it, trace it, start another in its place.
Against such a program the separation is as strong as the protocol
and no stronger. It keeps an honest program from reading root's
clipboard by accident and a careless one from being fooled by a
look-alike; it does not stop a program written to attack the person's
own desktop from inside the person's account.

The password is outside that reach whatever happens: it is typed at
consoled's prompt, which no program of the person's draws or reads,
and never into a window (ADR 0251). The separation is whole when the
window server is the system's and not the person's, which comes with
the graphical sign-in of release 1.3.

## Alternatives

- **Elevated programs show no windows**, as before. Administrators
  then run whole desktops as root to use one graphical tool, which
  removes every line there is.
- **A second window server for elevated windows**, as root, composed
  over the person's. It is the whole design of release 1.3 brought
  forward for one frame.
- **Mark the window with a ring and keep the usual frame.** Shown and
  not taken: the whole frame in one tone is seen at a glance and from
  across the room, and leaves less of the frame for a look-alike to
  be near.
- **Let the program say it is elevated.** A mark a program can ask for
  is a mark any program can wear.

## Consequences

- An administrator runs a graphical tool as root from the desktop, and
  sees which window it is.
- A toolkit that asks for the title bar draws its window for a full
  bar when it runs elevated.
- The clipboard does not carry root's text to ordinary programs: an
  administrator who copies in an elevated window pastes it in another
  elevated one, or types it.
- The limit above is stated to the person in desktop(1).
- Rows of `docs/deferred.md`: capture and injected input leave
  elevated windows out when their interfaces come; the list of windows
  marks an elevated one.
