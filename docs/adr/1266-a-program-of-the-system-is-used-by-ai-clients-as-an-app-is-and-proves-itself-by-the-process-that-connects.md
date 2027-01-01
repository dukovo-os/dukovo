<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1266. A program of the system is used by AI clients as an app is, and proves itself by the process that connects

- Status: Accepted
- Date: 2026-12-25

## Context

AI clients use apps through actionsd(8), with grants, cards and a log
(ADRs 1044 to 1049). All of it is built on bundles: what an app offers is in
its signed manifest, bundled(8) lists the apps that an account can run, and
the connection to one is made in its sandbox's own `/tmp`, where no other
program can have put a socket.

Atlas is a program of the system. It has no manifest, no signature of its own
and no sandbox. It listens in its person's runtime folder, where any program
of theirs can make a socket of any name. A call holds what the person let a
client do and what the client sent, and the answer is believed by the client
and by the cards. Neither may go through a program that only sits in the
right place.

It is also not enough that the program is Atlas. Whoever starts a program
chooses its environment, its files and what is typed into it. A script that
starts Atlas and then has a client work in it would do with the person's yes
what the person was never asked.

## Decision

- **The launcher says which app a program is.** A launcher of the system has
  `app = "org.dukovo.atlas"` (launchers(5)). It already names the program, its
  name and its icon, so there is no second list to keep in step with it. A
  bundle's launcher cannot say this.
- **What the program offers is written as an app writes it,** in a `commands`
  folder that its own tests make, and an `actions.toml` beside it for what no
  command says. `ob` makes a manifest of them for the image, by the code and
  the rules that `bundle build` uses, and stops at a finding or at a program
  that offers nothing. Beside it are the program's translations and the list of
  these files, as in a bundle, so that the person reads the titles of the
  actions and not their IDs. The image's seal takes the place of the signature.
- **bundled lists these programs before the bundles, as `sealed`,** and
  leaves out a bundle of the same ID. actionsd takes `sealed` only with a
  folder of the image.
- **bundled only knocks at the socket.** It connects, as root, and hangs up.
  The program connects to bundled in turn and says `takes-calls`. That
  connection is the one that calls go over.
- **The process at its other end is what counts** (ADR 1097). It runs the file
  that the launcher names, as the person, and has run nothing before; and
  authd(8) started it, or a program did in which the person acts, Atlas or
  Settings, that itself was started so. These two are a list of their own: a
  program that offers something is not for that reason one that may start
  others.
- **Atlas is started so whatever it is started for.** What the desktop's menus
  have it do, the preview of a file included, goes by the window server as a
  press on its icon does: the link lies in the person's runtime folder, and a
  page of Atlas's launcher leads to it (`file_kit::asked`). Settings runs apart
  from the person's other programs (ADR 1272) and has authd start Atlas where
  these run, so that Atlas stays the person's once Settings is closed. The
  guest's Settings does not run apart. It starts Atlas itself, which says
  nothing of who started it once that Settings has ended.
- **A program that something else started is not used and not replaced.** The
  client is told that the person has to close it and open it from the desktop.
  It may hold their work.
- **The program hears which app the client is.** actionsd says with each call
  the ID and the key of the app whose sandbox the client runs in, or that is
  above a client of another login session. It knows them from the kernel's
  report and takes no client's word. The program holds what it does for that
  client to what the app may do itself. An app of others is not told.
- **A start for a client is the desktop's.** windowd has sessiond start the
  launcher as it starts an app for a client: with its window behind the
  person's, or with none (`DUKUI_STARTED_FOR=client`).

The same look at the process now also tells a choice of default app that the
person made in Atlas or Settings from one that a program made (ADR 0760): it
took only a program that authd had started itself, and refused an Atlas that
was opened from Settings.

## Alternatives

- **Atlas as a bundle.** It would have a signature and a socket of its own.
  Its work is the person's whole home, other people's shares and drives, so
  its sandbox would have to let all of that in, and the desktop could not
  start without a bundle.
- **bundled checks the process that listens.** A program can hand its socket
  on, and one that ends leaves its name to the next. What was checked and what
  is then talked to could be two programs.
- **A secret that authd hands the program at its start.** It would be one more
  secret to keep from the person's other programs, and it would have to reach
  a program that Settings starts too.
- **A record beside the manifest that says how each program is reached.** The
  launcher has the program and its name already. A program that is reached in
  another way can say so when there is one.

## Consequences

- An Atlas that was opened from a terminal takes no calls, however honest the
  person's reason was.
- Any program of the person's can keep AI clients from Atlas, by taking the
  name of its socket. It learns nothing by it, and could as well end Atlas.
- A program of the system that holds work of a client's and lost its
  connection does not ask for a new one, as an app does through windowd. It
  gets one at the next call.
- A new program of the system for AI clients needs a line in its launcher, its
  commands and an `actions.toml`, and no code in bundled or actionsd. One that
  no launcher starts, such as desktopd(8), needs a way of its own.
