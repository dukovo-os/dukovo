<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1218. A program shows its progress, a count and that it wants attention on its taskbar button by `dukovo_taskbar_v1`

- Status: Accepted
- Date: 2026-12-23

## Context

A person who starts a copy or a build turns to other work, and wants to see
at the taskbar how far it is, that it failed, or that something waits. Only
the program knows. The desktop's own protocol is closed to programs
(ADR 1202), and Wayland has nothing for this.

## Decision

- **A global that every program is offered, `dukovo_taskbar_v1`,** with
  three requests: the progress of a toplevel (none, normal, paused, failed
  or busy, with how much of 1000 is done); a count for all of the program's
  windows; and a request for attention for a toplevel.
- **windowd keeps what is said** with the window, or for the count with the
  program's connection while it has a window, and tells desktopd with the
  rest of the window, at most once for each window in a frame and only of
  what changed.
- **What is said is bounded.** More than 1000 done is 1000, the button shows
  "99+" for a larger count, and a kind of progress that is not named is a
  protocol error.
- **Attention ends when the window gets the keyboard,** and is passed over
  for the window that has it. Progress goes with its window, and the count
  with the program's last one.
- **The terminal passes its programs' words on:** `OSC 9;4` sets the
  window's progress, and a bell asks for attention while the window has not
  the keyboard.

A program cannot take the keyboard or raise a window by it, say anything of
another program's button, put text or a picture on the taskbar, make the
taskbar move or sound, or show anything while it has no window.

## Alternatives

- **A message to the desktop over a bus, naming the app.** Any program can
  name any app, so its button could be made to say anything.
- **`xdg_activation_v1` for attention.** It asks for a window to be
  activated, with a token that stands for an input event, which a program
  that finished its work has not.
- **Text in the window's title.** It is read only where the title shows, and
  says nothing as a bar or a count.
- **The global for some apps, by a permission.** What it can do is small and
  shows as the program's own; a question about it would say more than it
  protects.

## Consequences

- A program that says its progress thousands of times a second costs a
  comparison each time.
- A desktop without a taskbar, or a window server without the global, shows
  nothing, and a program need not care.
- DukUI's apps and the terminal use it; other programs can bind it from its
  description.
