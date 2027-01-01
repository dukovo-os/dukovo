<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1200. The desktop is a program of the session that only the window server starts

- Status: Accepted
- Date: 2026-12-23

## Context

The taskbar, the Super menu and the desktop's other panels need what no
other program may have: surfaces over the windows, the list of every
program's windows with their titles, the desktop's own keys, and the power
to raise and close windows and to start apps. A program that had these by
its name, its path or its account could be imitated by any program of the
person's.

What the desktop shows is also what people go by. A button with the
terminal's icon and name has to be the terminal's. Window servers
elsewhere take that from the application ID a window gives itself, which
any program can set to anything.

## Decision

- **desktopd is a program beside windowd, not a part of it.** A fault in a
  menu ends the menu's program, and the person keeps their windows.
- **windowd starts it and knows it by the connection it made for it.** It
  hands desktopd one end of a pair of sockets, and offers the desktop's
  protocol (ADR 1202) on that connection alone. There is no permission for
  it and no setting that names another program.
- **It runs where windowd runs.** It is in the session's screen domain
  (ADR 0526), so that the person's other programs can neither signal it nor
  read its memory. It has no network and loads no code of others.
- **It is given nothing it need not see.** It gets no window's pixels, no
  password and no typed key but its own.
- **What works a window needs the person.** A request that raises or closes
  a window, clears the desk, goes to another desktop, takes the keyboard, or
  starts an app to show in front or as the administrator carries the serial
  of the input event that led to it. windowd takes a serial from the program
  it was sent to, within a second, and once: one input event of the person's
  does one thing. What closed a window may close more, and does nothing
  else, so that all of an app's windows close at one press; and what started
  an app may start more, so that every chosen icon of the desktop opens. As
  the administrator it starts one. A press and its
  release are two, as some buttons act on the one and some on the other. An
  act that the person's screen reader does for them counts as one, with the
  serial 0, and is good once as well.
- **Whose a window is comes from who started it.** The answer to a start
  names the process, and windowd keeps which launcher each process was
  started for, as it keeps its terminals. sessiond keeps it too, and
  tells a window server that is started again. What desktopd starts
  itself, as a page of Help or a file that an app had opened, nobody
  answers for: it says before which launcher it starts and is told a
  token for it, and the one process of the person's own that names the
  token within two minutes is that launcher's. A bundle's app is known by the socket its
  runner brought (ADR 1098). Only among the launchers of its own bundle
  does an app choose, by its application ID. Every other window is shown
  as a program with a plain icon, whatever it calls itself, and so is
  one that runs as the administrator.

## Consequences

- No program can pass as the terminal or as another app in the taskbar, and
  none can cover the screen or take keys by speaking the desktop's
  protocol.
- A program that the person starts from a terminal shows as a program, not
  as the app whose command it may be. Its title still says what it is.
- A command typed in the Run box that is just what a launcher of the
  system's starts, such as `settings display`, is started by that launcher,
  so its window is the app's.
- A desktop of someone else's making cannot take desktopd's place. A bare
  window server, for a kiosk, is one setting away (ADR 1201).
