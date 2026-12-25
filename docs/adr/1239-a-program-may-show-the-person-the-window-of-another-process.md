<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1239. A program may show the person the window of another process

- Status: Accepted
- Date: 2026-12-24

## Context

A drive that something has open cannot be taken out, and authd names the
programs that hold it by their processes. "Terminal is using SANDISK"
helps a person only if they can get to that terminal, which may be
minimized, on another desktop or one of six. No Wayland protocol says which
window a process has, on purpose, and only desktopd is told of all windows
(ADR 1202).

The process that holds the file is often not the one with the window. In a
terminal it is the shell, or a command the shell runs.

## Decision

- **`dukovo_find_window_v1` has two requests.** `find` asks whether a
  process has a window, and `show` brings that window forward with the
  keyboard, as a choice from the list of windows does. Nothing else about
  the window is told: no title, no place, no count.
- **windowd goes up the parents of the process**, by `/processes/N/status`,
  to the nearest that has a window here, and looks at 64 processes at most.
  Of several windows it takes the one used last. The asking program's own
  windows are none: the person is there already.
- **It is offered to the person's own programs alone.** They read
  `/processes` as windowd does, so the answer tells them little. A bundle's
  app in its sandbox would learn from it what else runs, and a program of root's
  has no business with the person's windows.
- **A window comes forward for the person only.** `show` carries the serial
  of a key or button event of the last second in the asking program, by the
  rule desktopd's requests follow (ADR 1200), or answers an act of the
  screen reader's there. One act shows one window.
- **In DukUI these are `cx.find_window_of(process, answer)` and
  `cx.show_window_of(process)`.** A bundle's app may call them, and is
  told that there is no window.

## Alternatives

- **An activation token for the other program** (xdg-activation). The program
  would have to take it and raise itself, and a terminal is told nothing of
  the drive.
- **Asking desktopd.** It has the list of windows, but not the processes of
  their programs, and it would need a protocol of its own for others.
- **Having the program name the parents itself.** windowd would then raise the
  window of any number it is given, and each program would have to know how to
  walk them.

## Consequences

- A program that left its parent, as a daemon does, has no window to show:
  the question then names it without the button.
- A process without a window that a program with one started, as a build an
  editor runs, is shown by that program's window.
