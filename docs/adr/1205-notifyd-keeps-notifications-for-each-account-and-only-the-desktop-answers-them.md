<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1205. notifyd keeps notifications for each account, and only the desktop answers them

- Status: Accepted
- Date: 2026-12-23

## Context

notifyd passed a title, a body and an urgency on to whoever followed, and
kept the last 64 in memory (ADR 0212). A person who was away from the screen
for eight seconds had missed one. Nothing could be answered, replaced, taken
back or shown at a time, each program that showed notifications had its own
rule for when not to, and an app was a process's name, which any program
takes (ADR 0845).

A notification center needs a history, and a history of what people write to
each other is private. An answer has to reach the program that asked, and
must be the person's: a program that could press a button could confirm in
their name. And notifyd serves every account from one process as root, so
what one program does must not cost another its notifications.

## Decision

- **An account has its own store:** the last 50 notifications of a sender and
  200 in all, with 16 MiB of pictures, for 14 days, in
  `/system/state/notifyd/UID`, which root alone enters. The files are JSON,
  written whole beside the old ones and renamed, at most every five seconds
  and as notifyd ends. One that does not read is set aside, and the account
  goes on without it. With `history` at `session` or `off` nothing of a
  notification is on the disk.
- **The system's are kept once** and join each account's list as it is read.
  What an account cleared or saw of them is a mark in its own store. One that
  root addresses to accounts is kept in each of theirs.
- **One count numbers all,** and goes on after a restart above the highest
  number that is kept anywhere, so a number names one notification.
- **A sender is an app of an account, or an account's programs of one name.**
  At the socket of the apps in a sandbox (ADR 1210) notifyd keeps lineages
  (ADR 1097) and asks bundled which app the connection is of (ADR 1098). The
  connection waits, unread, two seconds at most. The apps of an account that
  bundled does not name are one sender, *unknown app*, whatever their
  processes are called: a process whose parents have ended has no lineage to
  its app, and would else have the limits and the settings of a new sender by
  each new name. The flood limit, the places of a sender and the keys it chose
  are the sender's, so that an app gains nothing by starting another process,
  and touches no other's.
- **Only a desktop answers.** authd opens the connection as root, says on it
  whose desktop and which session it is for, and hands it on. The connection
  is the right: whoever else asks to press, reply or clear is refused. It is
  that right alone. The kernel says that root opened it and a program of the
  person's holds it, so notifyd takes nothing to send, withdraw or forget from
  it, which would be the system's word. The
  answer goes to the connections that the sender keeps open, and for an app
  or the system waits 30 seconds for one, in which the desktop starts the app.
- **notifyd decides what shows as a banner,** by the account's settings, do
  not disturb and how many the sender sent within the minute, and says so on
  each notification. The desktop and the consoles only draw. The settings are
  notifyd's, and no app in a sandbox changes them.
- **`critical` is a right.** The system has it, and an app whose manifest asks
  for `notifications.critical` and that the person did not turn off. From any
  other it counts as `normal`.
- **Pictures are bytes to notifyd.** It checks the size and the first bytes,
  and leaves the decoding to the desktop, which runs as the person.
- **One thread and one poll loop,** where every step takes what is there and
  goes on. All but the connections is data that is given the time, and is
  tested without a socket. Every collection that others fill has a bound, and
  the service's memory limit is their sum.
- **notifyd starts among the first services,** before alertd, consoled and
  whatever else has something to tell at a start. bundled makes its socket
  later, and a service's view holds a socket by itself only if it is there
  when the service starts, so notifyd's view has bundled's folder, read-only.
  People's apps' own folders in it are theirs, mode 0700, and a service of
  root's has no right to pass over that.

## Alternatives

- **The desktop keeps the history.** It runs as the person, so every program
  of theirs could read and change the files, and the history would end with
  the desktop.
- **A database.** Two hundred notifications are read once and written whole in
  a few milliseconds, and JSON files need no crate and no repair.
- **A copy of each of the system's for every account.** Simpler to clear, but
  an account that signs in for the first time has none, and one that is not
  signed in would have its store read and written for each.
- **Any program of the person's may answer.** One that sends nothing itself
  could then confirm what another program asked the person.
- **An app named by its process.** Any program can take the name.
- **notifyd starts once bundled's socket is there.** Its view needs the socket
  alone then, but what is sent in the first second of a start is lost: that a
  disk of the root is missing, or that the start failed its health check.
- **A picture as a descriptor.** An app could change the file after notifyd
  looked at it, or hand over one whose reading never ends.

## Consequences

- What a person was sent is on the disk, in the clear on a disk that is not
  encrypted. The privacy pages say so, and one setting ends it.
- A `critical` notification of a person's own script is a normal one.
- Programs in one account that share a name share a sender's limits and keys,
  as all scripts that call notify-send do.
- An app that bundled does not know, as after bundled started again, is
  *unknown app* until it is next started, with its process's name after that.
