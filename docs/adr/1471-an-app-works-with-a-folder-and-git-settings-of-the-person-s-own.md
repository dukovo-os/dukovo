<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1471. An app works with a folder and Git settings of the person's own

- Status: Accepted
- Date: 2027-01-01

## Decision

An app works inside a folder that the person chooses, at the folder's real path.
The chooser of files can give a folder in place: the app's runner, which keeps
the view it made, attaches the folder that docd opened, at its own path, while
the app runs. So links, locks, watches and absolute paths work as for every
program, which `/documents` cannot do. An app needs the permission
`files.in-place` for it, and one that is started at a terminal gets none.

The chooser says that what the app changes there can run later. The home, and
folders that hold keys or files that programs start from, are refused, as are
folders on drives that can be unplugged and on other computers. Nothing in such
a folder is reached as a socket (ADR 1482). The app names the folder at its next
start, and each check is made again with nobody asked.

A folder that is taken back ends the app, since an open folder stays open. The
same function ends it that ends an app for a permission (ADR 1483), and nobody
is told that the folder is taken back before that. If some of the app runs on,
Settings says so. A folder is on the person's list for as long as an app that
runs has it, also one that the app gave back itself, and nothing in it is on
the list a second time because the app asked for it. Each runner tells a docd
that starts which folders are in its app's view, so that none is there unseen.

An app can read the person's name, email and signing key from Git's settings
after a question of its own, as values from docd. It is told under which
conditions they differ too, and these name folders and servers. No app changes
those settings.

## Consequences

- What an app writes in such a folder can run with all that the person may, when
  they build, start or use Git there. The chooser can say so and not prevent it.
- This supersedes for folders what ADR 1225 says against attaching a file to an
  app that runs, and ADR 0224's rule that nothing is detached from a view.
- It builds on the names that no app changes (ADR 1214), the chooser (ADR 1226)
  and the questions of an app that runs (ADR 1270).
