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
| Commands | Each command that ran, newest first, how it came, how long it took, and the views it rebuilt and why |
| Frames | The last frames and the time their views, layout and drawing took, against the budget |
| State | The components, models, running tasks and thread pools, with their subscriptions |
| Memory | What DukUI keeps for the app and can make again, with buttons that trim as at each level |
| Network | What the app asked `dukui::outbound` to send, and what was refused |
| Switches | The app as if the system were set another way |

## Switches

The switches turn color scheme, text size, reading direction, test
languages, reduced motion and transparency, size class, idiom, power
saving, network state, DukUI version and each feature of
`system::supports`. None of them changes the system, and all go back when
the inspector closes. A switch that cannot be turned says why.

## What a finished app shows

With `DUKUI_INSPECT=1` a release build shows the same panels. The
inspector keeps a record only while it is open. The record keeps each
command as its `Debug` text, cut short, so a `Secret` reads as
`Secret(..)`; other text in a command's arguments shows as it is. The
State panel lists types and subscriptions, not the values of fields.
Memory held by the app's own models is not counted. The Network panel
drops an address's user, query and fragment, and does not see sockets the
app opens without asking `dukui::outbound`.

## Troubleshooting

- Ctrl+Shift+I does nothing: the build is a release build; set
  `DUKUI_INSPECT=1`.
- The Commands panel is empty: it records from when the inspector opened.
