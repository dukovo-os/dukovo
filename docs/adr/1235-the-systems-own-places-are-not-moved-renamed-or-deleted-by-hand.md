<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1235. The system's own places are not moved, renamed or deleted by hand

- Status: Accepted
- Date: 2026-12-23

## Context

A file manager makes a move one slip of the mouse. Some folders cannot take
it. Without `/system` the computer does not start. An app is a folder in
`/applications`, and one that is thrown away there leaves its commands, its
services and its account behind, since bundled(8) was not told. A home has a
name that the account files know. A mount point is no folder that can go
anywhere.

The rights of the files stop a person who is no administrator. An
administrator with a password is stopped by nothing, and on other systems a
warning is all that stands between them and a machine that no longer starts.

## Decision

- **Nobody moves, renames or deletes these by hand, an administrator
  neither**, whatever is typed:

  | Place | What is done with it |
  | --- | --- |
  | `/system`, `/kernel`, `/processes`, `/devices`, `/snapshots`, and what apps keep in `/users/.app-data`, with all in them | It is looked at and copied from |
  | Each folder at the top, and what stands in `/users`, `/volumes` and `/applications` | The same; a program of the system puts it there and takes it away |
  | `/system/settings` | An administrator changes the files in it, one job at a time (ADR 1222); the folder stays |
  | An installed app, and all in its folder | It is uninstalled |
  | A person's home | It stays |
  | The folders that a home is made with | They can be renamed, and are not deleted or moved away |

- **One list, in the crate `file-work`**, says so for everyone who asks. A menu
  leaves the line out, docd refuses the work, and authd refuses a plan that
  has it before it asks for a password.
- **authd's refusal is the one that counts.** docd runs as the person and
  could be made to say anything. The child of authd's that reads a plan as
  root holds each path in it against the list, with every person's home and
  not only that of the one who asks. The job does the same with what it meets
  on its way.
- **What is in such a place is not reached from around it either.** A folder
  that is copied or moved to where one of them is does not merge into an app's
  folder, and replaces no place in the list whatever is answered; a change of
  rights for all that is in a home leaves the installed apps out. The job names
  what it left.
- **It goes by the path as it is written**, whole and without `.` or `..`. A
  link that leads into such a place does not get around it, since a job
  follows no link: a link is moved or deleted itself.
- **It is a rule for work with files, not for root.** `elevate` in a terminal
  does what it is told, as do the programs that look after these places.

## Alternatives

- **A question that is hard to say yes to.** People learn to say yes. Nobody
  who drags a folder means to have a computer that does not start.
- **An immutable flag on the folders.** It would stop the updater and bundled
  as well, and each would have to take it away for a moment.
- **A list in the file manager alone.** The next program that asks docd for
  the same work would not have it.

## Consequences

- An app whose folder is broken is uninstalled or installed again, not cleaned
  up by hand.
- A new place of the system's at the top is in the list from the start. One
  deeper down, that a program looks after, has to be added to it.
- What an administrator needs to do there all the same is done in a terminal.
