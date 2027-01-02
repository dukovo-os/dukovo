<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1408. An app adds launchers that the person agrees to one by one

- Status: Accepted
- Date: 2027-01-01

## Context

A browser can install a web site as an app. People expect to find it where
their apps are: in the Super menu, on the taskbar under its own picture, and in
the list of what they can remove. A remote desktop program and a game library
have the same need. An app's launchers stand in its manifest (ADR 1203), which
is signed before any of these is known.

On other systems such an app writes a file with a name, a picture and a command
into a folder of the person's. An app in a sandbox cannot, and should not: a file
like that can carry the name and the picture of another app and a command of
its own, and nobody is asked.

## Decision

- **The manifest says how added launchers start, once for all.**
  `entries.added_launchers` names a program of the bundle and its arguments, one of
  which takes the launcher's ID. An added launcher holds an ID, a name, a
  summary and a picture, and never a command, a path or an address. An app
  without the entry adds none.
- **The app asks the window server, by `dukovo_launchers_v1`**
  (*dukovo-launchers*(7)). The window server knows the app by the connection
  that the runner of its sandbox made, and takes the picture as pixels in a
  sealed file, so that the system decodes no picture that an app wrote.
- **The person agrees to each on a card of the window server's.** It names the app
  that asks and shows the name, the picture and the summary as the menus will.
  The keyboard begins at *Don't add*. A change of the name, the picture or the
  summary is asked again. An app that was refused waits before it asks for that
  launcher again, as for a shortcut (ADR 1087), and after three in a row
  before it asks for any. A person who wants no app of one site may want that
  of the next a moment later, and a pause for all of them would refuse it
  without a word.
- **bundled keeps them for the person**, in */system/state/bundled/added*, and has
  them in its list of launchers. They are that person's alone, also where the
  app is everyone's. At most 64 are of one app.
- **Removal is told and never guessed.** The person removes one in the Super menu or
  in Settings, without the app. The app is told at once while it runs, and at
  each start until it says that it let go of what it kept for the launcher.
  bundled keeps the ID for that long, so an app that ends in the middle of it
  misses nothing. An app that finds one of its launchers missing without being
  told has not had it removed, as when the person's files moved to another
  computer, and may ask to add it again.
- **The menus say whose it is.** *App details* names the app that added it. One that is
  called as another app is shows with the name of the app that added it behind
  its own.
- **A window is an added launcher's by its application ID**, which ends in a dot
  and the launcher's ID, and only in its own bundle. What comes before the dot
  is the app's to choose, as for the launchers of its manifest. Once the
  launcher is removed, its windows are the app's own.
- **What an app has under way is counted.** An app sends requests faster than
  bundled and the person answer them. The window server takes a limited
  number of objects, of pictures and of launchers that wait from each app, and
  refuses the rest.

## Consequences

- A web app looks and behaves as any other app, and everything that lists apps
  has it without a change: the search, the pins, the icons on the desktop, the
  startup apps, and the AI clients that may open apps.
- It runs as the app that added it, in the same sandbox and with the same
  permissions. What a site may do is the browser's to ask.
- An app that is uninstalled takes them along. They come back with the app where the
  person kept its data, and are forgotten where not.
- A launcher that an update of the app declares in its manifest stands for an
  added one of the same ID.
- Tasks, kinds of files and links are the manifest's alone. An added launcher has
  none yet (docs/deferred.md).
