<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1230. The index of files is the person's, local, out of every app's sight, and its limits are shown

- Status: Accepted
- Date: 2026-12-24

## Context

A person looks for a file by a part of its name or by a word they remember
from it, and expects the answer while they type. Walking through 200,000
files takes many seconds, and reading them takes an hour. Something has to
have looked before.

Desktops that do this have a service with an index, and are known for its
faults. It runs the fans at the wrong moment. It finds nothing in some folder
and does not say that it never looks there. Every program of the person can
ask it what they have, which defeats a sandbox that keeps the files
themselves out of an app's reach. One index of all accounts has to decide with
each answer whose it is. And what reads the insides of files takes apart
whatever a stranger sent, all day long and without anybody opening it.

## Decision

- **Each person has an index of their own, made by a process of their own.**
  `findd` runs as the person, so it reads what they may read and nothing
  else, and no rights have to be decided at a question. docd (ADR 1220) starts
  it and ends it. The index is in `/system/state/files/UID`, a folder of mode
  0700 that authd makes. That is outside the home, so it is in no snapshot, no
  backup and no copy of the home, and it goes with the account. Nothing of it
  leaves the computer. A guest has none.

- **No app can ask it.** Its socket is beside docd's own for programs outside
  a sandbox, in a folder that is in no app's view. An app gets files as before:
  the person chooses them.

- **It keeps what is needed to find a file and no text.** For each word it has
  the numbers of the files it is in, and neither where in them nor what is
  around it. So the index of a letter is no copy of the letter. What is shown
  around a found word, and whether words in quotes follow each other, is read
  from the file itself at the question.

- **Names are held in memory while somebody asks, and go through whole.** An
  index of all parts of names, cut in threes, is several times as large as the
  names, has to be written with each change, and finds nothing for one or two
  letters. 200,000 names are there in a ninth of a second when the search box
  opens and take 25 MB. Each letter typed then goes through all of them in 2 to
  25 milliseconds, and in 60 where nothing has the words and names that come
  near are looked for. The memory is given back a minute after the last
  question.

- **No link is gone through.** A link to a folder is found by its own name,
  and nothing behind it is taken into the index or watched by the link's path:
  what it leads to is found where it is, by the rules of that place. A search
  in the link itself walks through it.

- **What is inside a file is read apart from the index.** findd itself reads
  plain text and nothing else, since that has no format to go wrong in. All
  others are read by a worker that has the one file, no other, and no way out,
  and that is thrown away after it.

- **What is left out is a short list that a person can be told.** Hidden
  files, the parts of an app, what a developer's tools make again, the insides
  of files in a repository below its top, files over 16 MB. Drives that can be
  taken out and other computers are never in it: they are looked through at the
  question, and the answer says so. It says so, too, of a folder of which the
  index has only the names. An answer also says how many folders could not be
  read, and for words in quotes how many files were not read for them, so that
  "nothing found" is never all that is said where something was not looked at.
  How far the index is, what it waits for,
  and which folders are in it and which not can be asked at any time, and an
  answer from half an index says that it is one.

- **It works at the lowest priority, and reads files with a tenth of one
  processor at the most:** after each it rests nine times as long as that took.
  The files changed last are read first. None are read below 40 percent of a battery, or
  while the computer saves power. It keeps names up by watches, up to 32,000
  folders, and looks at the others every 15 minutes.

- **A damaged index is thrown away,** never mended, since all of it can be made
  again from the files. Whoever asks meanwhile is answered from what is there.

## Consequences

- After the first sign-in on a computer with many files it takes hours until
  every word is found. Names are there within a minute, and the search box and
  `search --status` say which of the two it is.
- Two people who share a folder both index it.
- An app that wants to search the person's files cannot. It can search those
  that it was given.
