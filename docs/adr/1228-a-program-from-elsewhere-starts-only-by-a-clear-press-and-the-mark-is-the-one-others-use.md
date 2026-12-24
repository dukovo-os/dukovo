<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1228. A program from elsewhere starts only by a clear press, and the mark is the one others use

- Status: Accepted
- Date: 2026-12-24

## Context

The usual way to have somebody run a program that they did not mean to run is
a file that looks like a document. A double press on it starts it, and the
warning that comes before is the same for every file, so people learn to
press it away. On a stick with FAT, every file says that it may be run.

ADR 0760 decided which app opens a kind of file. This one says what is done
with a file that no app opens, because it does something itself, and how a
file is known that came from elsewhere.

## Decision

- **What a file does is in the list of kinds.** Each kind that does something
  says so there (`acts`, types(5)): a program, a script, a program of another
  system, a library, a bundle, a launcher, a link. The crate `file-types`
  answers from it what a double press does, and no answer is that something
  starts. Atlas, `open`(1) and docd(8) all ask it.
- **A program is shown for what it is.** A press on it says what it is and
  where it came from, and to run it is a press of its own there, in a terminal
  where it is seen. So it is with a script that may be run or that came from
  elsewhere. Any other script opens as text.
- **A bundle opens the install sheet**, and installs as `bundle install` does.
- **What starts something on other systems starts nothing here.** A `.desktop`
  file is text. A `.lnk` file and a program of another system's say what they
  are. A `.url` file is the link in it.
- **The name decides, but not that something is harmless.** A script's name on
  a file that begins as a program does makes it no script, since to run it
  would start the program. The first 1,024 bytes are compared at fixed places,
  which is no parsing (ADR 1229): no length or place in the file is followed.
- **The mark is the one others use.** A file from elsewhere has
  `user.xdg.origin.url`, which curl and web browsers write, or
  `user.Zone.Identifier`, which Windows writes and an NTFS drive keeps. Dukovo
  adds no third. A copy keeps both, to a drive that can.
- **docd marks what an app with the network saves** as a new file, with the zone
  of the internet and the app's ID in the line in which Windows names the app
  that wrote a file. An app that brings an address of its own keeps that. What
  an app without the network saves has no mark.
- **Only what does something is asked about.** A document with a mark opens as
  any other; the app that opens it is confined and gets that file alone. A
  marked program or script asks once before it first runs. The yes is kept as
  Windows keeps it, by the zone of the places that are trusted; the address
  stays, so the file still says where it came from.
- **A mark that does not read counts as one.** So does a zone with no number.

## Alternatives

- **A mark of Dukovo's own**, which would hold more. No other system would read
  it, and files that come from one would have none.
- **Asking for every file from elsewhere.** The question about a picture teaches
  people to say yes to the one about a program.
- **A database of what was downloaded.** It does not go along with a file that is
  moved to a stick, and it is a list of what somebody did.
- **Refusing marked programs outright**, with a way around in Settings. Whoever
  needs the program finds the way around once and leaves it open.

## Consequences

- FAT and exFAT keep no attributes, so a file that was on such a stick has no
  mark. A program on one is still shown before it is run.
- Whoever can write a file can take its mark away. The mark is for files that a
  person brings, and no defense against a program that already runs as them:
  that one could start the file itself.
- A shell runs a marked script without a question. It asks when Atlas or
  `open`(1) is what runs it.
- A list of kinds that does not read has none that does something, and nothing
  is run or installed from Atlas then.
