<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1219. A change of the screens is on trial until the person keeps it

- Status: Accepted
- Date: 2026-12-24

## Context

The person says in windowd.json(5) which mode a screen runs in, how far it is
turned and whether it is in use (ADR 0725). The window server follows the file
when it changes, whoever wrote it (ADR 1207). A monitor can list a mode and show
nothing in it, by its own fault or that of a cable or an adapter in between, and
a screen that is turned upside down or taken out of use can be the only one the
person sees. They then have to undo with the pointer and the keyboard what they
cannot see.

The computer cannot tell. The mode is one that the card and the monitor's own
list allow, and nothing says what the monitor makes of it. Only the person knows,
and they have to be asked in a way that does not need the screen they have lost.

## Decision

- **A change of a screen's `mode`, `turn` or `use` is tried for 15 seconds.** A
  card on every screen in use asks "Keep these screens?" and counts the seconds
  down. Without *Keep them* the screens go back by themselves, so that a person
  who sees nothing has nothing to do. A change of a scale, of the layout alone or
  of the main screen is not tried: the picture stays, and what was changed can be
  changed again.
- **Fifteen seconds** is enough for a slow monitor to find the new signal and for
  the person to read a sentence, find the pointer and press a button. It is short
  enough that one who sits before a dark screen has it back before they reach for
  the power button. A further change while the card shows starts the time again,
  and what comes back is what was before the first.
- **The window server decides, whoever changed the file.** It alone knows what
  the screens were, draws on each of them and goes on when the program that made
  the change has ended or stands on the screen that is dark. Settings, an editor
  and a script are held to one rule, and none of them has to have one of its own.
- **What the files hold when the desktop starts is not tried.** It is what the
  person kept, and a question at every sign-in would soon be answered unread.
- **The keys answer without the screen.** Escape puts the screens back at once.
  The keyboard stays with the window it was in until the person sends it to the
  card, where it begins on *Put them back*, so that nothing typed by chance keeps
  a change. Ctrl+Alt+Shift+R puts the screens back as they were before the last
  change of the session, tried or not. With none to undo, as at a start with a
  screen that the files leave dark, it has every screen that is there as it is
  built, and takes what the person's file sets of them out of it. A monitor
  takes a few seconds to show that it went back, so the keys pressed again
  until then do nothing more: what the person kept is not lost to a second
  press. It is one of the four rows that cannot be given other keys (ADR 1213).
- **What goes back is `screens` and `layouts`,** on the screens and in the
  person's file, and no other key of it.
- **A layout goes with the size of its screens.** It has a corner for each screen
  and no sizes, so a mode or a turn alone would leave a gap or put one screen over
  another, and the layout would not be used. So Settings writes the two in one
  change, as the window server does for a scale that a key sets:
  `settings_file::screens::kept` has the other screens move up to the edges of the
  one that changed, on the sides they were on. A trial puts the two back together.
- **A note on the disk says what to go back to.** The file has the change from
  before the trial begins, so a computer that is turned off in the dark would
  start with the dark screen, and with no question. The note is on the disk before
  a screen changes, holds the two keys as the person's file had them, and goes
  when the change is kept or the file has them again. A window server that finds
  one at its start gives the file back its screens first and lays them then. One
  that ends at any moment in between is followed by one that does the same again.
  Where the note cannot be written, the change is tried all the same and the window
  server says so: a trial that only a power cut can spoil is better than none.
- **A file that cannot be written does not bring the change back.** The disk is
  full, or another program holds the file's lock. The screens go back all the
  same, at the end of a trial as at a start that finds the note. The note stays,
  so that the next start tries the file again, and until then the screens in the
  file are refused for as long as they are the same. A further change is tried,
  and goes back to what the note says and not to what the file had. A change that
  came from the system's file is refused in the same way, since that file is not
  the window server's to write.
- **The note is `~/.local/state/windowd/screens.json`,** in a folder of the window
  server's own that is the person's alone. Its word is laid with no question, so
  an app that wrote it would set the screens, and one that removed it would leave
  the person in the dark. An app with all of the person's files therefore only
  reads the folder (ADR 1214). The folder is held and not the file, because each
  version is written beside the last and renamed, and because there is no note for
  most of the time. `~/.config` cannot be held as a whole.

## Alternatives

- **Settings counts.** It is what is on the screen that went dark, a change by any
  other hand would not be tried, and a program that ends takes the count along.
- **The file is written only once the change is kept.** The file is how the window
  server hears of a change. Settings would need a second way to ask for one, and an
  editor has none.
- **The earlier screens in the window server's memory alone.** It is the first
  thing that is lost when the person holds the power button, which is what one does
  before a screen that is dark.
- **The note among the settings, in `~/.config`.** An app with the home writes
  there, and would have to be kept from the file and from each name that a new
  version has before it is renamed.
- **A trial at the start as well, where a note is found.** The person did not make
  a choice then that could be kept, and would see the dark screen for 15 seconds
  more.

## Consequences

- A person who changes a mode and walks away finds the old one.
- A script that sets a mode has to be followed by a press of *Keep them*. An
  administrator who sets the screens of many computers writes the system's file
  while nobody is signed in, or has each desktop start again.
- A change that came from the system's file is laid again when the desktop next
  starts, as the files have it then. The note names what the person's file had, and
  that file never had the change.
- An app with all of the person's files cannot leave the window server's other
  note either, `did-not-come-up` (ADR 0891), which keeps the desktop from starting
  at a sign-in.
- A screen that is plugged in for the first time shows in what its monitor
  prefers, or in what the files have for it, and is not tried.
