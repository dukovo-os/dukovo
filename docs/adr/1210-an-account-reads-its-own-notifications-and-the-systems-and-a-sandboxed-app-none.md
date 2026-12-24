<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1210. An account reads its own notifications and the system's, and an app in a sandbox none

- Status: Accepted; an app under development has the way to notifyd only with `notifications` since [1245](1245-an-app-under-development-says-what-it-was-refused-and-where-in-its-code.md)
- Date: 2026-12-23

## Context

notifyd sent every notification to every program that asked: any
account's program, one in a bundle's sandbox among them, could list the
last 64 and follow the rest (ADR 0212). A notification may hold the first
line of a letter or a code to sign in with. ADR 0212 left this open until
there were accounts, ADR 0845 had the desktop show only its person's and
the system's, and ADR 1110 addressed what tells that an account is
managed. The rest was still sent to all, and the consoles showed one
person's to whoever sat at the screen.

## Decision

- **notifyd decides who reads.** It knows the account a reader acts for,
  from the kernel, as it knows a sender's. Root's programs have every
  notification. Another account's have those its own programs sent, those
  root sent, which are the system's, and those root addressed to it. A
  reader the kernel names no account for has none, and what such a program
  sends goes to root alone.
- **An app in a sandbox only sends.** notifyd listens at a second socket,
  in `/system/live/notify/apps`, which takes `send` and refuses `list`.
  The runner attaches that folder where the app's view had notifyd's, at
  `/system/live/notify`, so an app sends as before and cannot reach the
  other socket. What an app that root runs sends goes to root alone, as
  the app does not speak for the system.
- **Root's programs address what is one person's.** authd's warning that
  an account ends goes to that account. A root shell's word that a long
  command ended, which has the command in it, goes to the account that
  opened the shell through elevate, or to root.
- **A console shows what is for whoever is signed in on it.** consoled
  runs as root and is sent everything, with the accounts a notification is
  addressed to. It shows a console's person what notifyd would send them,
  and a console that asks for a name the system's alone. It keeps the
  newest for each set of readers, so one account's notification takes
  nothing of another's off the line. One that waits for a key goes after a
  day unless it is the system's, as the person it is for may never come to
  a console.

## Alternatives

- **An app in a sandbox lists what it sent.** notifyd knows a sender by
  its process, which is another one each time the app runs, and not by its
  bundle. bundled knows the bundle, and the notification center will need
  the question asked (docs/deferred.md). No app lists today.
- **The sandbox's process told apart by its domain or its root.** The
  kernel's report of a connection has neither, and a rule on a name is
  easier to get wrong than a socket that is not there.
- **consoled follows as the person signed in.** It would need a connection
  for each console, made by a process of that account, for a filter of a
  few lines in a program that already draws every console's text.

## Consequences

- `notifications` lists yours and the system's, and `elevate
  notifications` everyone's.
- A program that runs as the person outside a sandbox still reads the
  person's notifications, as it reads their files.
- The system's notices reach every account, and some name one person's app
  or program; sending each to its person is in docs/deferred.md.
- An app that listed notifications in its sandbox is refused, in words.
