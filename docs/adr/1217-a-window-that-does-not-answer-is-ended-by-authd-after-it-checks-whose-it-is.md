<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1217. A window that does not answer is ended by authd, after it checks whose it is

- Status: Accepted
- Date: 2026-12-23

## Context

A program that hangs keeps its window on the screen: it draws nothing, and
closing it does nothing. The person needs to be told why and to be able to
end it without a terminal.

windowd sees that the program is silent but, in a screen session, holds no
right to end it (ADR 0214): the program is in another resource domain, and
a bundle's runs in a sandbox under a runner. A process number alone proves
nothing by the time it is used, and a window server that may end any
process of the machine's would be worth breaking into.

## Decision

- **windowd pings a program** when a window of it is pressed, closed or
  activated. After 5 seconds without an answer the window's title says "(not
  answering)", and its picture and its button on the taskbar dim; an answer
  undoes it. Nothing is asked of a program that nobody touches.
- **Closing such a window shows windowd's own box,** which says that the
  program is not answering and that work that is not saved is lost, with
  **Wait** and **End it**. The box is windowd's, so it shows with no desktop
  and no program can draw it.
- **End it goes to authd through sessiond** (`end-program`, with the session
  and the process). authd ends a bundle's runner and what is below it, or
  else the program, after checking that it is the person's and of that login
  session.
- **A desktop with no sessiond** has windowd end the process itself, if it
  runs as windowd's own account and is no part of the desktop.
- **An elevated window has Wait alone.** It belongs to root, and the box
  says to end the program from a terminal as administrator.
- **The desktop is not ended this way.** windowd restarts a desktopd that
  hangs by itself (ADR 1201).
- **No report is sent anywhere.**

## Alternatives

- **windowd signaling the process in every desktop.** It would need a right
  over every program of the person's, and would have to know what of a
  sandbox to end.
- **desktopd showing the box.** It would not show while the desktop is away
  or hangs, and a program of the desktop's would choose what is ended.
- **Ending a silent program by itself.** A program that is busy with a long
  save looks the same as one that is stuck.
- **A box on its own after 5 seconds.** It would interrupt a person who did
  not ask anything of the window.
- **A crash report offered with End it.** What a program held when it hung
  is the person's, and there is no service that receives it.

## Consequences

- A hung program is ended with the pointer or the keys, and the shell or
  program that started it lives on.
- Where there is no sessiond windowd ends the one process, and nothing
  below it.
- A program that answers pings while it does nothing else is not marked.
