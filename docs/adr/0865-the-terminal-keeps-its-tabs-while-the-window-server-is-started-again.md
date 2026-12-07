<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0865. The terminal keeps its tabs while the window server is started again

- Status: Accepted
- Date: 2026-11-29

## Context

`desktop` keeps a person's session and starts the window server
again when it ends, as after an update of windowd (ADR 0847), and the
new window server puts back the windows of programs that connect
again under the names they gave them (ADR 0848). A program whose
connection ends has two choices: end, as most Wayland programs do, or
connect again.

A terminal's windows are the least of what it holds. Its tabs are
shells with jobs in them: a build, an editor with unsaved text, a
remote session. A terminal that ends with its window server takes
them all with it, and an update of windowd would cost a person
whatever ran in a terminal at the time.

## Decision

- **A connection that ends is not the terminal's end.** The terminal
  drops everything that was the connection's: its windows' surfaces
  and buffers, the keyboard's state, what a paste was waiting for. It
  keeps its tabs: each shell runs on, and what it writes is read and
  taken into its screen as before.
- **Nothing is said of it where the desktop was started.** The
  crate that speaks the protocol writes each error of a connection to
  the program's standard error, which is the console `desktop` was
  typed at: `Io error: Broken pipe (os error 32)` was there when the
  desktop ended. `window-protocols` asks for wayland-backend's `log`
  feature, which sends those words to the `log` crate, and no program
  here listens to it. That holds for every program that shows
  windows. The error still reaches the program, and the terminal says
  what it means to: nothing while it finds a window server again, and
  its own line when it ends for want of one.
- **It connects again to the socket its environment names**, which
  `desktop` keeps through the restart, every 250 ms for 30 seconds:
  the time windowd awaits a session's windows.
- **Each window is shown again under its name** (`window-1`, and so
  on, by `dukovo_session_v1`), before its first configure, so the
  window server puts it back: on its desktop, at its place and size,
  maximized or snapped as it was. The terminal draws it whole at the
  size it is asked for.
- **If no window server answers in that time, the terminal ends**:
  it hangs up on its tabs, as closing its windows does, and its status
  is 1.
- **The terminal never waits on the connection.** It learns what the
  window server offers from the answers as they come, in the same
  loop that reads its tabs: a window server that is slow to answer, at
  its start or at any time, holds no shell up.
- **What the old window server held is gone**: the clipboard, the
  terminal's own copy too, which it does not offer the new window
  server unasked, and the pointer's hold on a tab or a selection that
  was being dragged. What is selected in a tab stays selected.

## Alternatives

- **End, and leave it to a session manager to start the terminal
  again.** The shells would be new ones. Nothing a terminal is for
  survives that.
- **Keep the shells in a server of their own**, as tmux does, with
  the window as a client of it. It solves this and more (a tab that
  outlives the desktop), at the price of a second process, a protocol
  between the two and a place for its socket. It can come later
  without undoing this: a terminal that reconnects to a window server
  is needed either way.
- **Wait for the window server's answers at the start**, as a
  roundtrip does. Simple for the first connection, and wrong for the
  second, where the shells are already running.

## Consequences

- An update of windowd is a flicker to a person at a terminal: the
  windows are back where they were, with what was written meanwhile.
- A program in a tab sees nothing of it unless the window's size
  changed: no SIGHUP, and SIGWINCH only for a new size.
- While no window server is there the terminal still reads its tabs,
  so a program that writes much is not stopped by a full terminal.
- The boot test `desktop-terminal` has the window server started
  again from a tab's own shell, and types into that shell afterwards.
  When the desktop has ended, the console it was started from holds
  no line of an error.
- wayland-backend's lines for `WAYLAND_DEBUG` are its own and still
  written. Its other lines are lost unless a program sets a logger.
