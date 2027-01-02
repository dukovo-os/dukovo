<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1472. An app starts a program with less than it has itself

- Status: Accepted
- Date: 2027-01-01

## Context

What a program of an app's starts has all that the app has: the files that the
person gave it, its keyring, its desktop, its network. Apps run programs that
others wrote: a script in a folder that the person opened, a filter that a
project names, a tool that reads a file from a stranger. Such a program needs a
folder or two, and no more.

An app cannot make less by itself. It has no domain to put a child in, so it
could neither limit it nor be sure that it ended, and what it holds goes along to
what it starts.

## Decision

- **Each app finds a socket where it asks for a child**, at
  `/system/live/less/start` of its view. One connection is one child. The
  request is a line of JSON with limits for every part of it, and the answers
  say that the child runs, or why not, and how it ended (`sysapi::less`).
- **A process beside the app's runner starts it**, `bundle run-less`, as
  `bundle run-web` is beside it for the web engine
  ([1405](1405-an-app-that-shows-web-pages-has-a-web-engine-of-its-own.md)).
  The runner starts it at the first connection, so an app that never asks has a
  socket and a thread, and no process. It has one thread.
- **The view is made from nothing**, as that of the process that reads one file
  ([1229](1229-one-process-reads-the-inside-of-one-file-and-can-reach-nothing-else.md))
  and that of a box
  ([1311](1311-a-box-gives-an-ai-client-in-a-terminal-the-folders-the-person-picked.md)).
  It has the system's own places to read, `/processes` of the child alone, and
  a `/tmp` with a size in the child's own memory, in which the app can have
  small files made: a tmpfs of its own, whose pages its domain pays for
  (`directory`'s `temporary_filesystem`). It has no keyring, no desktop, no
  folder of the app's and no network unless it is asked for. It writes nothing
  in the system's log, where the words are the writer's own: what it has to say
  goes to its app.
- **An app hands over what it has open, never a name.** A folder comes as a
  descriptor that the app opened in its own view. So a child cannot have more
  than its app, and nothing can change between a check and its use. The program
  is opened through the child's view and only after the folders are there, so
  its name leads to nothing that the app does not have. Nobody who listens at a
  socket in such a folder is reached, the app itself included, as in a folder
  that an app is given
  ([1482](1482-an-app-reaches-no-socket-in-a-folder-it-is-given.md)). DukUI opens
  a folder through no link, as an earlier child that changed it may have left
  one.
- **A child's streams are pipes, files or the null device.** A terminal or a
  socket would be a way back to what the app was started from.
- **Each child has a resource domain of its own**, enclosed
  ([1481](1481-an-app-runs-in-a-resource-domain-of-its-own-that-keeps-its-signals-in.md)),
  with limits for memory, threads and time. The children of one app are
  together in a domain with a limit of 4 GiB and 1,024 threads, beside the
  app's and not below it, since the tree of domains has no more levels. An app
  has 16 children at once. One that gives way has a tenth of the share that
  each other child has of the processors and the disks.
- **The child and all it started end with the app's first process**, also where
  what the app left running goes on
  ([1483](1483-a-run-of-an-app-lasts-until-nothing-of-it-runs.md)), with the
  connection, with its own first process and when its time is over: SIGTERM, and
  what is left two seconds later is stopped with its domain. If `bundle run-less`
  is killed, a copy of it stops the children's domain; if that is killed too, the
  app's runner kills what is in the domain.
- **Nobody is asked**, because nothing is given that the app does not have.

## Alternatives

- **Checking the names of folders in the runner.** A name can lead elsewhere
  after the check.
- **A view that the app makes itself.** It has no domain to end the child with,
  and a fault in the app would be a fault in the wall.
- **A helper that answers for passwords.** A file in the child's own memory does
  it, without a service and a protocol.

## Consequences

- An app that gives a child a folder to change gives it everything in there, also
  files that run later. An app that gives it the network gives it all of its own.
  The handbook says so.
- A child that has a secret is to run the system's own programs and to read no
  settings from a folder of others. The system cannot see which file is a secret,
  so this is the app's to keep.
- In a help session, whose domains are one level deeper, no child starts, and the
  app is told so.
- Commands of other bundles in such a child are a later decision.
- DukUI has `dukui::child`, and `dukui::testing` plays children. The boot test
  `bundle-less` starts a program that tries to get at what it was not given.
