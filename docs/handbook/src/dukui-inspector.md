<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The inspector

The inspector is a window of your app that shows what another of its windows
is made of and what the app does. Use it to find why an element sits where it
does, which command changed something, or what a screen reader is told.

## Opening it

Press Ctrl+Shift+I in a debug build, or run any build with
`DUKUI_INSPECT=1`, which also opens it with the first window. A released app
opened as usual has no way to it. Ctrl+Shift+C picks an element: the next
press on the window chooses it, and Escape picks none.

## Panels

| Panel | What it shows |
| --- | --- |
| Elements | The elements of the window's last view, with where the code made each, its box, its state and its inputs |
| Accessibility | The tree a screen reader reads, the rules it breaks, and how often the windows announce |
| Commands | Each step the app took: when, where, which command, with what and from whom |
| Frames | The last frames, and the time their views, layout and drawing took against the budget |
| State | The components, models, running tasks and thread pools, with their subscriptions |
| Memory | What DukUI keeps for the app and can make again, with buttons that trim as at each level |
| Network | What the app asked `dukui::outbound` to send, and what was refused |
| Switches | The app as if the system were set another way |

The Accessibility panel applies the rules of
[`check_accessibility()`](dukui-accessibility.md).

## Back in time

In a debug build, the Commands panel has a line of time, with a bar for each
step. Blue is what the person did, green what came from tasks, timers and the
system, and orange what the app sent itself. A taller bar took longer.

Drag along the line, press an arrow key on it, or double-click a step. A
second window shows the app as it was after that step. The app itself goes on
untouched. **Back to Now** closes it.

**What this step changed** names the fields that have another value after the
step. A model needs `#[stored]` to compare its fields one by one.

## Keeping what happened

**Make a Test of This** writes a test into your project that plays the
recording up to this step, with a last line that you fill in. It works where
`dukovo` runs the app: `dukovo preview` and `dukovo run --watch`. **Save**
writes the recording into a file, which `dukovo replay` plays.

A debug build records from its start, in memory, and leaves out each
`Secret`. Nothing leaves the computer. `DUKUI_RECORD=0` turns recording off.

## Switches

The switches turn the color scheme, text size, reading direction, test
languages, reduced motion and transparency, size class, idiom, power saving,
network state, DukUI version and each feature of `system::supports`. None of
them changes the system, and all go back when the inspector closes. A switch
that cannot be turned says why.

## What a released app shows

With `DUKUI_INSPECT=1` a release build shows the panels, but no line of time.
The panels keep each command as its `Debug` text, cut short, so a `Secret`
reads as `Secret(..)` and other text in a command's arguments shows as it is.
The State panel lists types and subscriptions, not the values of fields. The
Network panel does not see sockets that the app opens without asking
`dukui::outbound`.

## Troubleshooting

- Ctrl+Shift+I does nothing: the build is a release build. Set
  `DUKUI_INSPECT=1`.
- The line of time says that the app is not recorded: it is a release build,
  or `DUKUI_RECORD=0` is set.
- The second window stops before the step you chose: a command that a
  recording cannot hold ends it there. The line over the steps says why.
