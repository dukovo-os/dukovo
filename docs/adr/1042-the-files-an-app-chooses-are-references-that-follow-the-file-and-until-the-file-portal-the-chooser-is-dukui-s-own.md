<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1042. The files an app chooses are references that follow the file, and until the file portal the chooser is DukUI's own and sees only what the app sees

- Status: Accepted
- Date: 2026-12-22

## Context

An app opens and saves files the person picks. A sandboxed app may reach
only what the person gave it (ADR 0760), and a path is a poor form of
that right: it names whatever stands at a place, so a rename loses the
file and a link can point anywhere. The system's file-picker portal, which
shows a chooser outside the app and hands over only what was picked, comes
with Files. Apps need to open and save before then.

## Decision

- **A chosen file is a `FileRef`.** It is the right to one file, or to a
  folder and what is in it. It follows the file: it keeps the path, the
  file's device, number and creation time, and for a file the person
  handed over a handle open for reading. The process keeps 64 such handles
  and closes the one used longest ago for another. A file handed over
  alone carries no right to its folder. A link that leads out of a folder
  is refused.
- **A file is found under a new name only when that is certain.** A
  filesystem gives a removed file's number to a new one, though not while
  a handle holds the file. For a file that no handle holds the creation
  time must match too, and where the system gives none the file counts as
  gone.
- **A document stays one document when the app saves it.** A save puts a
  new file in the old one's place. Each `FileRef` of the document, made
  before or after, is equal to the others.
- **DukUI's chooser stands in for the portal.** `cx.choose_file`,
  `cx.save_file` and `cx.choose_folder` show a dialog DukUI draws from its
  own widgets, attached to the asking window. It lists what the app's
  process can list: everything for a system app, and the folder grants of
  a sandboxed one (ADR 0224). It grants nothing.
- **The calls are the portal's.** An app sees a request, a command with the
  answer, and `FileRef`s, so the portal can take the dialog's place with no
  change to apps.
- **The chooser is the person's.** In a chain a client or a web page began,
  or one that met such a mark, none opens and the answer is `None`
  (ADR 1087).
- **A save makes nothing.** The answer names a path, and the app's own
  write makes the file. The chooser asks before a file that is there is
  replaced. To learn whether the folder takes a file, it makes one of
  another name and removes it.
- **The last folder lasts for the app's run** and is not stored.

## Consequences

- A sandboxed app sees in the chooser only the folders it already holds,
  so it cannot reach a new file through it until the portal comes.
- A save's answer can be stale: the folder may change between the answer
  and the write, and the write then fails with a `FileError`.
- A probe file can be left behind if it cannot be removed. It is empty and
  hidden.
