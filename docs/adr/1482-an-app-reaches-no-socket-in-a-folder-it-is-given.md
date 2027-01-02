<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1482. An app reaches no socket in a folder it is given

- Status: Accepted; amends [0215](0215-views-directories-made-of-attached-capabilities.md) and [0225](0225-bundles-run-in-a-sandbox-of-their-own.md)
- Date: 2027-01-01

## Context

A UNIX socket has a name in a folder, as a file has, but it is no file: it is
a way to the program that listens on it. Whoever finds the name and may write
it can connect, and a folder attached for reading alone does not change that,
on Dukovo as on Linux.

An app that is given a folder is given its files. The permission says so to
the person: "Use these folders of yours". Who listens on a socket that happens
to be there, as an agent or a server under development, is not part of that.

## Decision

- **A directory capability can be made without sockets.** `without_sockets`, a
  method of radix-directory(2), puts a capability to the same directory in a
  slot, with the same rights, through which no socket is reached by its name:
  connecting to one in it or beneath it, and sending a datagram to one, fail
  with denied (EACCES).
- **It stays with the place.** The kernel keeps it where it keeps that a place
  is read-only: what is opened through the capability, derived from it,
  attached by it to a view, or copied with that view is without sockets too. So
  is a folder handed to another program. What a view attaches on top of such a
  place is a place of its own.
- **No socket leaves it by another name.** A `link` of a socket's name and a
  `rename` of one, or of a directory, which may hold some, from there to a
  place that reaches sockets fail with cross_mount (EXDEV). Programs know this
  from Linux, where two bind mounts of one filesystem are always so, and copy
  the directory. Files are linked and moved as before.
- **Every folder that an app is given is without them:** those of
  *files.folder*, *files.home*, *files.shared* and *files.volumes*, and other
  apps' data, in a bundle's sandbox and in a Linux app's, and the folders that
  the person picked for a box (ADR 1311). The app's own data
  folder and its `/tmp` are as they were, as the processes of one app talk to
  each other there, and so are the sockets that the system itself lays into its
  view, such as the desktop's.
- **A name can still be bound there.** An app with a folder to change may make
  a socket in it, for the person's own programs to reach.

A program that `linux run` runs and a bundle's command that runs with the
person's access are the person's own, and reach what the person reaches.

## Alternatives

- **Refuse every connect through a read-only place.** A folder given to change
  has sockets too, and the system's own places with sockets are read-only.
- **A flag of `attach`.** The way a folder was opened would not have it: a
  program could pass the open folder on, and each kind of attachment would need
  the flag.
- **Ask about each socket.** Nobody could say what the answer means. A bundle
  that offers a socket names it in its manifest, and one that uses it asks for
  it there (ADR 0385).

## Consequences

- An app that connected to a program of the person's through a socket in a
  folder of theirs no longer does. What it needs is a socket that the other
  bundle offers, or the network.
- An app that moves a whole folder from one that it is given to its own data
  copies it.
- radix-directory(2) is version 25.
- The VFS tests cover each way to a socket. The `bundle-grants` and
  `linux-view` boot tests check that an app that has a folder finds no agent at
  a socket there which answers the person, and `box-programs` that a box does
  not.
