<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1358. Code is read for its colors in a process that holds nothing but a socket to its app

- Status: Accepted
- Date: 2026-12-26

## Context

The Text editor, and every DukUI app that shows code, wants to know what its
words are, what can be folded and which bracket belongs to which, while somebody
types. That takes a grammar for each language and a tree that is brought up to
date with each key. tree-sitter does it, with grammars that many editors use.
Writing our own for eleven languages would take years and be worse.

tree-sitter and its grammars are C, about 900,000 lines, nearly all of them
generated. What they read is a file that somebody sent. An editor holds
the person's open files, unsaved work, and often the right to all of the home. A
fault in one scanner would be a way to all of that.

ADR 1229 has a process read one file and end. Here the process has to stay, since
the tree is what makes a key cheap.

## Decision

- **No app links a grammar.** tree-sitter and its grammars are crates of one
  program, `code-parser`. An app has the crate `dukui-code`, which speaks to it
  in a small protocol of our own (`dukui-code-protocol`) and is Rust without
  `unsafe`.

- **Each app has a parser of its own.** One that a text took over sees the other
  texts of the same app, which the app sent it, and nobody else's.

- **The parser is made with nothing.** It has no root for a path to begin at, no
  network and no log from its first instruction, since whoever makes it never
  gives it any: a socket, two descriptors of the null device and random numbers
  are all. Then it lets go of what every process has by itself, as file-worker
  does (`sysapi::walls`), before it reads the first byte. It can open no file,
  reach no other computer, start no program and no thread and signal nobody.

- **coded starts it and is out of it.** An app in its sandbox could only start
  what its sandbox holds. So a service of the system's makes the socket pair and
  the process, and hands the app its end. No text and no answer ever passes
  through coded, so there is nothing in it to take over or to listen at. An app
  tells it one byte. coded starts with the first app and ends a minute after the
  last. Between them it does not wake up. It holds its own resource domain and
  no one's files.

- **What each may take is bounded from outside.** The parser runs in a resource
  domain with 1.5 GiB, which holds memory that C asks for as well as Rust's, and is
  stopped as an app when the computer's runs out. One reading of a text has 30
  seconds, in slices of a millisecond between which the app is heard. A program
  gets 4 parsers a minute, a person's together 60 a minute and 32 at a time. So an
  app keeps its parser for 20 seconds after the last text, for the next one. A
  program has at most 4 connections to coded, so that one that takes all it can
  leaves places to the person's others.

- **Neither side believes the other.** Every number has a bound, in one place for
  both sides. The app checks each answer against its own text: that what is
  colored lies in it, in order, and on characters' bounds. One that answers
  more often than it was asked is ended, since hearing it costs the app time. The
  worst that a parser can do is to color wrongly.

- **A parser that ends takes nothing along.** The app keeps its text and the
  colors it has, asks for another and sends the text again. After a text ended three
  of them it stays without colors.

- **A text goes over once.** It goes in a memory file that is sealed, so that the
  parser cannot have it grow at the app's cost, and from then on only edits do. The colors come for the part that shows. In a large text they come in two
  steps, since tree-sitter goes over the whole top of a tree after each edit, 10 ms
  and more in 10 MB: first what the old tree and a new reading of the edited
  function or object alone say, and then, if it is anything else, what the whole
  says.

- **What cannot be read whole is read where it shows.** That is a text for whose
  tree there is no memory, and YAML with more than 32,000 lines, which its scanner
  counts in 16 bits. It has colors that are right as a rule, and no folds.

- **The queries are ours.** Each language has one small file of what is a key or a
  keyword, into one list of 27 kinds. The theme gives the kinds their colors.
  Logs have no grammar, and a reader of our own.

- **One license is new for `/system`:** `Unicode-DFS-2016`, of three headers of ICU
  by which tree-sitter reads UTF-8. It is permissive, and asks that its notice
  goes along. tree-sitter and the grammars are under the MIT license and
  Apache-2.0.

## Consequences

- A fault in a scanner costs colors, for a second.
- A color takes a trip to another process, about 0.1 ms, that it would not take in
  the app.
- An app that shows ten lines of code has another process, of a few megabytes.
- A tree has 40 to 180 bytes for each byte of the text, and 250 in YAML.
- A language is added in one program, with a grammar, a file of queries, the
  parts that fold, and a table of its lists and names (ADR 1473).
- Without coded, as in a test or on another system, code is plain, and
  `dukui-code` says so.
- Trees after an edit are, about once in ten thousand edits, other than those of a
  new reading while the text has mistakes in it. tree-sitter mends them
  differently with an old tree at hand. Once the mistakes are gone they are the
  same.
