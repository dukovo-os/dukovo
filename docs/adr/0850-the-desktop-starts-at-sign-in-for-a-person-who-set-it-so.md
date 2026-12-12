<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0850. The desktop starts at sign-in for a person who set it so

- Status: Accepted; changed by [1137](1137-desktop-hands-off-to-the-graphical-sign-in.md)
- Date: 2026-11-28

## Context

A person starts the desktop by typing `desktop` at a console they
signed in at. The plan for release 1.1 also said that a service of
Spark's, `windowd.service`, could be enabled to start it after login.

Since ADR 0713 the desktop is the person's own program, in their
session, with their rights. Spark runs the system's services: as root
or a service's account, at boot or when a connection comes, and it
knows nothing of a person signing in. A desktop it started would be
root's, in front of the sign-in, which is the opposite of what the
line meant. The graphical sign-in that starts a person's desktop for
them is release 1.3's.

What is wanted in 1.1 is small: a person who uses the desktop every
day does not type its command every day.

## Decision

- **Whether a desktop starts at sign-in is each person's setting.**
  It is `at_sign_in` in the person's own `~/.config/windowd.json`: the
  words of the command the desktop starts with. Without the key, or
  with no words, none starts. It is off until the person turns it on.
- **`desktop --at-sign-in COMMAND...` keeps it**, `desktop
  --at-sign-in off` keeps none, and `desktop --at-sign-in` alone says
  what is kept. The file's other keys stay as they were.
- **The system's settings file sets it for nobody.** The key is read
  from the person's file alone; in `/system/settings/windowd.json` it
  is looked over for mistakes and starts nothing.
- **The person's shell starts it.** Nukesh, as the first sign-in
  shell on a console (a login shell, `SHLVL` 1, `XDG_VTNR` set), runs
  `desktop --signed-in` once its sign-in files are read and before its
  first prompt, and waits for it. When the desktop ends, the prompt is
  there.
- **A session that signed in at a console is told the console's
  number.** consoled sets `XDG_VTNR` for the sign-in program it starts
  on a console (ADR 0286). authd gives a session an environment of its
  own making, so the number was lost at every sign-in: `login` now
  passes it on with the name and the password (the `session` request's
  last field), and authd sets it for the session. A sign-in at a
  serial port or over SSH names no console. The shell's return to the
  folder a console was last in (ADR 0286) reads the same variable, and
  so works after a sign-in too.
- **`desktop --signed-in` is quiet where there is nothing to start**:
  away from a console's session, in a desktop, and with no command
  kept it starts nothing, says nothing and ends with 0. Otherwise it
  is `desktop` with the kept command.
- **The shell looks before it runs anything.** It runs the command
  only for a person who has a `~/.config/windowd.json`. A person who
  never touched the desktop pays one look for a file at sign-in, and
  no process.
- **No service of Spark's starts a desktop.**

## Alternatives

- **`windowd.service` in Spark**, as the plan said. It cannot start a
  person's program in a person's session, and one that starts root's
  desktop at boot puts a root program between the machine and its
  sign-in.
- **A line in the person's `~/.nukesh_profile`.** It works today, and
  it is a file people edit by hand, where a mistake keeps them from
  signing in at all. The command keeps one key and checks it.
- **A setting of the system's, for everyone.** An administrator would
  then decide that every person's sign-in at a console ends in a
  desktop, including their own when the desktop is what is broken.
- **Have consoled start it**, as a graphical sign-in will. consoled
  starts the sign-in and the shell; what a person's session runs is
  the session's own to say, and the shell is where a session reads
  its settings.
- **Run `desktop --signed-in` in every shell and let it decide.** One
  more process at every sign-in on every machine, most of which are
  servers with no desktop.

## Consequences

- A person turns the desktop on for themselves with one command and
  off with another, and nobody else can turn it on for them.
- When the desktop ends, the person is at their shell on the console,
  signed in. Signing out with the desktop's end comes with the
  graphical sign-in.
- A desktop that fails at its start leaves the person at their
  prompt, with what `desktop` said above it. A sign-in over the
  network or on a serial line starts none, so a setting that went
  wrong can be turned off from there.
- A command named `off`, with no arguments, is kept by its path.
- Nukesh knows the path of one settings file of the desktop's and the
  name of one command.
