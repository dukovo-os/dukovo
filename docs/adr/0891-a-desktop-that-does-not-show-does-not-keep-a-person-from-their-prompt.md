<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0891. A desktop that does not show does not keep a person from their prompt

- Status: Accepted
- Date: 2026-11-30

## Context

A person may have their desktop start when they sign in at a console
(ADR 0850): their shell runs `desktop --signed-in` before its first
prompt. `desktop` starts a window server, and another when that one
ends by a fault, three times within a minute at most (ADR 0847).

That start stands between the person and their prompt. Two things can
go wrong there that a console never has. A window server can end each
time it is started, on a graphics card it cannot drive: the person
waits through three starts at every sign-in. And a window server can
run and show nothing, on a screen that takes no mode it sets: the
person has no prompt at all, and the console's keys are the window
server's to hear.

ADR 0501 left a start without graphics on the start menu's
Troubleshooting for the release with a window manager.

## Decision

- **Troubleshooting has "Start without the desktop (text consoles
  only)".** It starts the default slot once with the word `no-desktop`
  first on the kernel's command line, as the other entries give their
  words, and writes nothing that stays. The word is for `desktop`, not
  the kernel: on such a start `desktop --signed-in` starts nothing,
  says in one line that this start is without the desktop and that
  `desktop` starts it by hand, and ends with 0. A person who set no
  desktop at sign-in is told nothing, as on any start. `desktop` typed
  by hand starts the desktop on such a start too: the word keeps a
  desktop from starting unasked, and takes no command away.
- **The window server says when its first frame is on a screen.** It
  already says `up` on a pipe to the `desktop` that keeps it, once it
  serves the desktop. It now keeps that pipe, and says `shown` on it
  when the display layer first says that a frame of its own shows.
  `desktop` reads both words. A frame that shows is the only proof it
  has that the desktop came up: a window server that serves and draws
  can still be one whose pictures reach no screen.
- **A desktop of a sign-in that never showed leaves a note, and the
  next sign-in starts none.** When a desktop that `--signed-in`
  started ends because its window server was started three times and
  ended each time, and none of them had said `shown`, `desktop` writes
  `~/.local/state/windowd/did-not-come-up`, in a folder that is the
  person's alone, and says so in a line. While the note is there,
  `desktop --signed-in` starts nothing and says why in a line. The
  note is text that says the same, for a person who finds the file.
- **A frame that shows takes the note away,** in whichever desktop it
  shows: `desktop` typed by hand is how a person tries again, and a
  desktop that works again starts at their next sign-in without
  another step. Removing the file does the same.
- **A desktop started by hand leaves no note.** The person who typed
  the command reads how it ended, and nothing starts it again unasked.
- **Why is in the system's log.** What `desktop` says of a window
  server that ended, of a desktop that ends for it and of the note is
  written to the kernel log as well as to its standard error, and a
  fault of the window server's own is written there as it is said.
  `log desktop windowd` shows the lines to the person whose desktop it
  was, after the console that showed them was cleared by their
  sign-out. The line at the prompt names that command.

## Alternatives

- **A file of the desktop's own for what the window server says,**
  written through a pipe that `desktop` reads. A window server whose
  `desktop` was ended would then end at its next message, where today
  it runs on; and written straight to a file, a full disk would end it
  the same way. The system's log takes a line from any program and
  fails no one who writes to it.
- **A time by which a frame must show,** after which `desktop` ends
  the window server. A desktop that another console covers shows no
  frame either, for as long as the person stays there.
- **A note after any desktop of a sign-in that failed,** whatever the
  reason. A screen that was unplugged for one sign-in would turn the
  desktop off until the person typed a command they may not know.
- **The count of failed starts kept across sign-ins.** Three starts
  within one sign-in already say that the next will go the same way,
  and a count that outlives them needs its own rule for when it is
  forgotten.

## Consequences

- A person whose desktop cannot start has their prompt at the first
  sign-in after three starts, and at once at every sign-in after it.
- A person whose screen stays dark with the desktop has one start
  from the menu that leaves it out, at every console, for every
  person, with no setting changed.
- The window server's messages on its standard error are still only
  there: a setting that could not be followed is said on the console
  and is not in the log.
- A window server that ends with a reason of its own, as when the
  screens are not lent, ends the desktop at once as before, and leaves
  no note: the reason is said at every sign-in, and the prompt follows
  it.
- A window server that runs and shows nothing is not ended by
  `desktop`, which cannot tell a dark screen from a desktop that
  another console covers. The start without the desktop is the way
  past it.
- The unit tests of `desktop` run it with window servers that are
  shell scripts: three that end before a frame, at a sign-in and by
  hand, and one that says both words. The boot test `desktop-session`
  signs in with the note there and on a start with `no-desktop`, and
  starts the desktop by hand, whose first frame takes the note away.
