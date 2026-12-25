<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The inspector

The inspector is a window of the app itself that shows what another of
its windows is made of and what the app does. dukui-inspector(7) is its
reference.

## Opening it

Press Ctrl+Shift+I in a debug build, or run any build with
`DUKUI_INSPECT=1`, which also opens it with the first window. A shipped app
opened as usual has no way to it. Ctrl+Shift+C picks an element: the next
press on the window chooses it, and Escape picks none.

## Panels

| Panel | What it shows |
| --- | --- |
| Elements | The elements of the window's last view, with where the code made each, its box, its state and its inputs |
| Accessibility | The tree a screen reader reads, the rules it breaks, and how often the windows announce |
| Commands | Each step the app took since it started: when, where, which command, with what and from whom, and what it changed |
| Frames | The last frames and the time their views, layout and drawing took, against the budget |
| State | The components, models, running tasks and thread pools, with their subscriptions |
| Memory | What DukUI keeps for the app and can make again, with buttons that trim as at each level |
| Network | What the app asked `dukui::outbound` to send, and what was refused |
| Switches | The app as if the system were set another way |

## Back in time

Along the foot of the Commands panel runs the line of time, with one bar
for each step. Blue is what the person did, green what came from tasks,
timers and the system, and orange what the app sent itself. The taller the
bar, the longer the step took.

Drag along the line, press an arrow key on it, or double-click a step. A
second window shows the app as it was after that step, under a bar that
says so. The app itself goes on and is not touched. The second window can be
scrolled and inspected; a press in it does nothing. **Back to Now** closes
it.

- **What this step changed** names the fields of the component and its
  models that have another value after the step, and the views that were
  drawn again. It needs `#[stored]` on a model to compare its fields one by
  one. A step from before the inspector opened shows no changes.
- **Make a Test of This** writes a test into the project that plays the
  recording up to this step, with a last line that you fill in. It works
  where `dukovo` runs the app: `dukovo preview` and `dukovo run --watch`.
- **Save** writes the whole recording into a file, which `dukovo replay`
  plays.

A debug build records from its start, in memory. A `Secret` is left out,
and nothing leaves the computer. `DUKUI_RECORD=0` turns it off. What makes a
command fit for a recording is in [Testing](dukui-testing.md).

## Switches

The switches turn color scheme, text size, reading direction, test
languages, reduced motion and transparency, size class, idiom, power
saving, network state, DukUI version and each feature of
`system::supports`. None of them changes the system, and all go back when
the inspector closes. A switch that cannot be turned says why.

## What a finished app shows

With `DUKUI_INSPECT=1` a release build shows the same panels. The
panels keep what they show only while the inspector is open, with each
command as its `Debug` text, cut short, so a `Secret` reads as
`Secret(..)`; other text in a command's arguments shows as it is. A
release build has no line of time, because its commands are not built to be
written down. The
State panel lists types and subscriptions, not the values of fields.
Memory held by the app's own models is not counted. The Network panel
drops an address's user, query and fragment, and does not see sockets the
app opens without asking `dukui::outbound`.

## Troubleshooting

- Ctrl+Shift+I does nothing: the build is a release build; set
  `DUKUI_INSPECT=1`.
- The line of time says that the app is not recorded: it is a release
  build, or `DUKUI_RECORD=0` is set.
- The second window stops before the step you chose: the line over the
  steps says why. A command that a recording cannot hold ends it there.
