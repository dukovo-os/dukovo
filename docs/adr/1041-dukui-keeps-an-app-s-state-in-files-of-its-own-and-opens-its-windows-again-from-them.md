<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1041. DukUI keeps an app's state in files of its own and opens its windows again from them

- Status: Accepted
- Date: 2026-12-22

## Context

A person expects an app to remember its settings and, after they sign
in again, to show the windows they left, where they left them. The same
must hold after a crash, a restart for an update and a sign-out that
nothing can hold. State that comes back can also bring a bug back with
it: a component that fails on what it saved would fail at every start.
The window server alone knows where a window is, and it outlives the
app but can itself be started again while the app runs.

## Decision

- **State is kept in TOML files in the app's data folder.** A stored
  model (`App::stored`) is a file of its own. DukUI's two files, in
  `.dukui/`, are `windows.toml`, the windows to open again, and
  `places.toml`, what every window keeps by itself: its last place by
  its name, how far its named scrolls are scrolled, the cursor in its
  named text controls, the sizes of its named splits, the columns of its
  named tables, its command bars and its focus. A `.private()` window is
  in neither.
- **A file is written whole and never over what it cannot give.** Each
  carries a digest of its bytes in an extended attribute, so that a file
  another program wrote is held to the rules for marks. A damaged file
  is renamed aside. A file of a newer version, or one that cannot be
  read or renamed, is left alone for as long as the app runs. A value is
  read back before it is written, and one that serde would not read as it
  was fails as a write does, so the file keeps the last good value.
- **Writes happen off the UI thread.** A stored model is written half a
  second after the last change of a run, and at most five seconds after
  the first; a write that fails is tried again at the next change and
  every 30 seconds, and the app says so. The windows are saved 30
  seconds after a command, as the person signs out, and as the app
  restarts for an update. A quit writes an empty list of windows and
  keeps their places.
- **A window comes back through its component.** A component that
  implements `Restore`, listed with `App::restores`, says what it keeps
  and builds itself from it. What was saved has the version and the
  migration of a stored model. A window whose state cannot be read opens
  as a new one, and the list it came from is copied aside.
- **A restore that ends the app is not tried again.** A record is made
  before a restore begins and removed ten seconds after every window it
  opened has drawn. An app that starts and finds it opens its first
  window instead, sets the list aside, and offers Restore Windows.
- **A window has a lasting name.** It is the component's kind with the
  name `Restore::name` gives, told to the window server
  (`dukovo_session_v1`, [ADR 0729](0729-a-program-names-its-windows-and-windowd-keeps-where-they-were.md)),
  which puts the window where one of that name was. Windows that would
  share a name are numbered.
- **A new window server changes nothing of the app's state.** The app
  keeps its components and tasks and opens each window again under its
  lasting name. With no window server for a minute it saves its windows,
  as at a sign-out, and ends.
- **A sign-out saves before it closes.** The app saves its windows and
  then sends each its Close command. From then on the saved list stands,
  so a window that closed for the sign-out comes back. Once its writes
  are done the app names the windows that still hold unsaved work and
  says that it is done. A sign-out nothing can hold closes no window. One
  the person cancels has the windows still open saved as usual again. A
  restart for an update saves and closes in the same way, and starts the
  program again after it has ended if no window stayed open.

## Consequences

- An app gets its windows back by implementing `Restore`, and keeps
  nothing that DukUI keeps of every window.
- What a component keeps must be state and not work: `restore` returns
  at once, and reading a file starts as a task.
- A crash loses at most the last 30 seconds of what a window shows.
- A window that was closed for a sign-out the person then canceled stays
  closed, and is not in the list once the app saves again.

## Alternatives

- **The session saves the programs' memory.** Keeps a bug's state for
  good, and ties a saved session to one build of each app.
- **Each app keeps its own files.** Gives as many forms, moments of
  writing and recoveries as there are apps.
- **Save only at sign-out and quit.** Loses everything a crash or a
  power cut ends.
