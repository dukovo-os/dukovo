<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1316. System monitor says one sentence from what it measured, and pauses with a signal

- Status: Accepted
- Date: 2026-12-28

## Context

A person opens a system monitor because the computer is slow. A table of
processes leaves them to find out why. The kernel's files say what each part and
each process does; metricsd(8) measures once a minute and writes every ten.

## Decision

- **The first line is the answer**: a sentence that names the part that holds the
  rest up, and the program where one used over a third of it. It is made from
  the last half minute by a function with no side effects (`monitor/src/why.rs`),
  whose tests are recorded minutes. When a sentence is wrong, its minute becomes
  a test.
- **It never says what was not measured.** A number that is missing is said to be
  missing, and is no cause. When the kernel counts how long work waits, that
  takes the place of how busy a part is.
- **The window measures by itself**, once a second, on a worker, and nothing while
  it is hidden. "For the last 4 minutes" goes back as far as the window has
  measured.
- **Pausing is SIGSTOP to each process of a program**, and going on is SIGCONT.
  The kernel gives no number of a process twice, so none can hit another. It
  needs no service and no right that the person's shell lacks, and it holds when
  the window closes.
- **Only a program of the person's own is paused**: by its resource domain, and
  never the desktop, a part of the session, a service, or what the window itself
  runs in. The kernel would refuse most of these; the window does not offer them.
- **A tool opens from another by its name**: `cx.open_tool("monitor")`, which
  docd(8) carries out as it does a page of Settings. Only tools that show
  something and start with nothing said to them are on the list
  (`file_work::apps::TOOLS`).
- **An AI client reads the sentence without the program's name.** Names are asked
  for, as they say what a person does; command lines are never told. A pause is
  a change: the person is asked, and can undo it.

## Consequences

- A paused app's window does not answer. The window server says that it is
  paused, holds the pointer's moves back from it, and names System monitor as
  the place where it goes on. It does not have it go on itself: it knows one
  process of the app and not all of them.
- A shell that started a paused program takes it for a stopped job, as after
  Ctrl+Z.
- A person's AI client is a program of their own like others, so another client
  can ask to pause it. The card names it.
- The last hour is another page's work: metricsd has to give its last minutes
  first (ADR 1278).
