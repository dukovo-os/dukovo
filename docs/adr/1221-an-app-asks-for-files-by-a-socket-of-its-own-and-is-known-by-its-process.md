<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1221. An app asks for files by a socket of its own, and is known by its process

- Status: Accepted
- Date: 2026-12-24

## Context

docd(8) has all the rights of a person (ADR 1220), and the programs that ask
it are of two sorts. Atlas, the desktop and a shell could do the same by
themselves. An app from a bundle runs in a sandbox and must get nothing but
what the person put into its hands, although it runs under the same account.

A message can claim anything, and the account of whoever connected is the same
for both sorts. So docd needs another way to know who asks, and one that gives
too little rather than too much when something else fails.

## Decision

- **There are two sockets.** The person's, `files`, is in no app's view, and
  whoever comes by it may ask everything. The apps', `apps`, is the only one
  that authd puts into the view of a run. What comes by it is an app, whatever
  bundled or the kernel say, and can ask what `file_work::apps::Ask` has and
  nothing else. A fault in finding out who asks can cost an app its files, and
  never gives it another's.
- **Which app it is, the kernel and bundled say.** The kernel keeps the
  processes above the one that connected as they were at that moment;
  bundled(8) knows the first process of each run that authd started
  (`run-of`), its bundle and its publisher's key. An app of the same name by
  another publisher is another app.
- **When bundled does not know the run, docd refuses**, and says that the app
  is to be started again. bundled forgets its runs when it is started again
  (ADR 1098).
- **An app never learns of what it was not handed**: a path that is not in its
  hands is refused in the same words whether or not there is a file.
- **What opens a window waits for the person.** An app in the back may ask for
  the chooser, but its window takes no key before the person goes to that app
  (ADR 1226). It may ask to have a file opened with another app, but the desktop,
  which docd tells who asks, starts that one only while the person works in a
  window of the app that asked.

## Alternatives

- **One socket, and docd tells apart who asks.** Then an app whose run is not
  known, for whatever reason, must be told from a program of the person's by
  that very lookup.
- **A token for each run**, given in its environment. Every child of the app
  has it, a log or a crash report may show it, and it says less than the
  kernel knows anyway.
- **An account for each app.** Files that the person gives an app would need
  rights for it on the drive, on every kind of file system, and taking them
  back would be a walk through the drive.

## Consequences

- A program of the person's that is not confined can do all that they can, as
  on every other system. An app from a bundle is not such a program.
- An unconfined program that comes by the apps' socket only gives rights away.
- Updating bundled while apps run makes those apps start again before they can
  ask for more files. What they have in their hands stays.
