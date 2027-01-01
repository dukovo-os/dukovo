<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1226. The chooser of files is Atlas, in a process of the system's

- Status: Accepted
- Date: 2026-12-24

## Context

A confined app cannot look at the person's folders, so a program outside its
sandbox shows them and hands the app what the person chose. DukUI has a chooser
of its own (ADR 1042), which reads folders with the program's own rights: a
confined app's shows an empty disk, and every program has its own idea of
views, favorites and search beside that of the file manager.

The person must see for which app they choose, and the window should be as
much a part of that app as a dialog of its own.

## Decision

- **The chooser is an Atlas window** with one tab, the parts at the foot that
  say what is asked for, and without what a chooser has no use for. What goes on
  in the folder is the same code, so it has the same sidebar, address, views and
  menus, and a folder can be made or a file renamed on the way.
- **docd asks the desktop to open it**, by the link `atlas://choose/N`, as any
  link to Atlas is opened: windowd, sessiond and authd start it, outside of the
  app and with nothing of the app's but the number. An Atlas that runs takes the
  link over, as every app made with DukUI does. The chooser asks docd what
  number N is for, and says what was chosen. The app hears of that alone, not of
  where the person looked.
- **It is started quietly**, as an app at the sign-in is: the person pressed
  something in the app, and nothing that windowd could take for a press on the
  desktop. Whether it has the keyboard is up to the window that it belongs to.
- **It is a dialog of the app's window**, or of the modal dialog in it that the
  person asked from, as Save as PDF is: a dialog larger than the chooser would
  hide it otherwise. The app has windowd name that window (`xdg_foreign`) and
  passes the name on with what it asks. Only the person's own programs can put a
  window on another's, so no app can stand in front of another. A chooser of an
  app that the person is not working in waits on that app's window and takes no
  key. One whose window is not there, as when the app closed it meanwhile, takes
  no key by itself either: windowd asks it to close, and docd tells the app that
  nothing was chosen.
- **There is one for each window at a time**, whoever asks for it, and at most
  eight for one app. It closes with that window or with the app.
- **What was meant for the app does nothing in the chooser.** The window comes up
  over one in which the person types, and Enter there may be Save here. For half
  a second after it shows, no key and no press runs a command, and one that comes
  in that time has it begin again. Escape always closes the window. DukUI holds
  every window to this that opens over another program's.
- **DukUI's own chooser is the way out**: where no desktop runs, in the
  installer, when docd is not there, and for a program that runs as an
  administrator, which docd does not serve. It saves nothing beside a file that
  docd handed over by itself: that would be gone after the app's run.
- **To save, a name comes first.** The app gets a new file at the place that
  was chosen; the question whether an existing file is replaced is asked in the
  chooser, and the old file stays whole until the app has saved. Enter answers
  it with another name.
- **docd looks at the choice while the window is still there.** It says why it
  cannot hand something over, and the person chooses again. The answer to the
  question goes with the file as it was when it was asked: docd replaces no other
  one, and the person is asked anew.
- **Files dropped on the chooser from another program lead to their folder**,
  where they are chosen. None is copied or moved.

## Alternatives

- **A chooser of the desktop's.** It would be a second file manager, in the one
  process whose fault takes the taskbar along.
- **A process for each chooser.** No fault of Atlas's would take it along. But
  Atlas starts in 350 ms and shows one more window in 150, and what it keeps, as
  the view of each folder, is written by one process.
- **A picture of the chooser in the app's own window.** The app could then read
  it.

## Consequences

- A process starts for each choice, if only to hand the link over. The window
  has to be there within 200 ms of the press where Atlas runs, which the boot
  test `atlas-apps` holds it to.
- Programs that bring a chooser of their own see `/documents` alone and are to
  ask docd as DukUI does. A portal for them comes with the first such port.
