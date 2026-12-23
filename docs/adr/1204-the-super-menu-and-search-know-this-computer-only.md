<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1204. The Super menu and search know this computer only

- Status: Accepted
- Date: 2026-12-23

## Context

A person opens the Super menu and types to get to something they have: an
app, one of its tasks, an open window, a way to leave the session. Other
desktops send what is typed there to a service on the network, for results
from the web, suggestions of apps to install or advertisements. Such a
field is told names of files and people, parts of passwords typed in the
wrong place, and when the person is at the machine, one letter at a time.
The results also come late and move under the person's finger.

## Decision

- **Search looks only at what is on this computer:** the launchers and
  their tasks (ADR 1203), the titles of the open windows, what the session
  does, the dark theme, and sums. It asks no service on the network, and
  desktopd has no network to ask with (ADR 1200).
- **The menu shows only what the person has.** "Pinned" holds what they
  pinned, "Recent" what they started, and "All apps" what is installed.
  Nothing is suggested, sponsored or offered for install.
- **What it learns stays in the person's home folder.** desktopd keeps, in
  `~/.local/state/desktopd/usage.json`, how often and how lately each
  launcher was started and which was chosen after a typed text, for the
  order of results, "Recent" and the mark "New". The file is the person's
  alone, and is bounded: 2048 apps, 200 texts of 64 characters. A count
  halves every 14 days, and that of an app that is gone goes after 30.
- **The order is fixed by what desktopd holds.** Results come by how they
  match, then by what was chosen after that text, by use, apps before
  windows before actions, by name and by ID. All of it is worked out in
  desktopd, so no answer arrives late from elsewhere and moves a result.
- **The menu says so.** Its footer reads "Searching only this computer.
  Nothing leaves it."

## Consequences

- Search works the same with no network, and nothing typed in it can be
  collected.
- It finds nothing on the web and no app that is not installed. A person
  goes to a browser or to bundle(1) for those.
- What is worth finding next is added as something desktopd reads on this
  computer.
- Removing `usage.json` forgets what was learned, and costs only the order
  of results and "Recent".
