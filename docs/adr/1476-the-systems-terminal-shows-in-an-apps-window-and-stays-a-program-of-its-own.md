<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1476. The system's Terminal shows in an app's window and stays a program of its own

- Status: Accepted
- Date: 2027-01-01

## Context

An app that works with a folder often needs a shell there: for the command that
no button does, and to see what a build says. A terminal that the app draws
itself is either a shell inside the app's sandbox, which has neither the
person's programs nor their files, or a hole in it. Whoever draws the shell
reads what it shows and can type into it, and whoever types into the person's
shell has every right that the person has.

The system has a Terminal with the person's shell, their keys and their
history. What an app lacks is only the place: a person who works in two windows
moves them about to see both.

## Decision

- **The app names a place, and the window server lays Terminal's own window
  into it.** It draws the title bar and the line around the place, cuts what
  Terminal draws to it, and gives the pointer and the keys there to Terminal.
  Terminal is started by the system as it is from the menu: as the person, and
  outside the app's sandbox. It is one program for each pane, so a fault in one
  ends no other.
- **The app has no part in what is there.** No picture that it gets has it, it
  is told of no key and no press there, and it cannot type. Nothing of the
  app's shows over the pane while the person works in it: no menu, no dialog,
  no second window. Title, edge and buttons are the window server's, so a drawn
  copy of a pane has no button that the system answers.
- **Only the person moves the keyboard.** They press in the pane, or a key of
  the desktop's (Ctrl+`` ` `` and Ctrl+F6). Nothing that the app asks for moves it
  there, but for the one case where they pressed that key to have the pane
  opened and then nothing else. Where the app makes the place too small,
  closes its window or ends while they type, no window has the keyboard, and
  the app does not get the rest of the line.
- **A press counts only where what it goes to has been seen** for half a
  second, and the place stays as it is while a button is down in it. An app
  that moves the pane under a finger gains nothing by it.
- **Nothing ends with the app.** When it closes its window or ends, and when
  the person takes the permission back, Terminal says whether something runs in
  it. If so, or if it says nothing, its window gets a frame of its own. If not
  it goes. *Close* puts the pane away, and what runs in it goes on.
- **The person is asked once**, with the permission *terminal*, and can take it
  back in Settings. Each Terminal and each line needs something that they did
  in the app just before, which another program's input is not.
- **The app hears little**: what there is of the Terminal, what became of a line
  that it asked for ([ADR 1479](1479-a-line-that-an-app-puts-at-the-shells-prompt-is-shown-and-never-run.md)),
  and that a command ended, at most once a second. It hears neither which
  command nor how it ended.
- **The folder is handed over open.** The app sends the path and the folder that
  it has open there. Terminal opens the path itself, through no link, and starts
  only where the two are one folder. So an app cannot name one that it does not
  have, and the prompt says where the person is.

## Consequences

- The title bar is the window server's whole, so Terminal's tabs lie in a row of
  their own beneath it.
- Who wants to type in the pane presses there once, or uses the key.
- After the window server was started anew, and when the app starts again, the
  Terminal is a window of its own and the app's pane is empty. Nobody can know
  any more which belonged together.
- The Terminal is a process of its own, with the memory that a window of it
  takes.

## Alternatives

- **Terminal's surface as a part of the app's** (`wl_subsurface` across
  programs). Wayland keeps a tree of surfaces to one program. With a second in
  it, the app would place, cover and resize what the person types in, and its
  window could not be drawn without the other's.
- **A window fastened to the edge of the app's.** It needs nothing of either
  program, but has no room beside a window that fills the screen, and lies over
  the app's content in the others.
- **Pictures of the Terminal, handed to the app.** It could read them, and draw
  others.
- **One Terminal for all panes.** It saves memory, and one fault ends all of
  them.
