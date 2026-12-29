<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1094. An app keeps its own files whole with one derive and one lock

- Status: Accepted
- Date: 2026-12-26

## Context

DukUI kept an app's settings: a model with `#[derive(Stored)]`, read before the
first window and written after each change. An app keeps more than that. A game
has its results, which are worth more than any setting, and the game under way,
which it writes when it says so. And an app may be two programs: a window, and a
command in a terminal that goes on with the same game.

The first game built on DukUI wrote all of this itself, in 750 lines: files
written new, synced and renamed over the old one, a limit checked before
reading, a version, a copy of the day before, a damaged file set aside under a
name that says so, a full disk told, and a lock with which its window and its
terminal took turns. Each of these is easy to get almost right, and an error in
any of them loses what a person made.

Its two programs shared the settings too. A stored model held its values in
memory and wrote them over whatever the other program had written.

## Decision

- **One derive for all that an app keeps.** `Stored` is for settings, results and
  a game under way alike. What a file is held to is said at the type:
  `at_most` for its bytes, `yesterday` for a copy from before the day's first
  change, `check` for what the app could not have written, `version` with
  `migrate` for older shapes.
- **Two ways to use it.** `App::stored` has DukUI read and write a model by
  itself. `dukui::stored::read` and `write` do it when the app says so, in a
  folder, with no window and no app running. `cx.write_stored` is `write` off the
  UI thread, with its end as a command.
- **What was found is a value.** `Found` has the value, the name of a damaged
  file that was set aside, and whether yesterday's copy is in use. The call that
  finds the damage tells of it, and no later one. A file that may not be read, or
  is of a newer version, is an error for `read` and for `write`, and stays.
- **A lock that says who has it.** `Turn::take(folder, "window")` locks a file
  that holds the word, which the system frees when the program ends. A second
  program is told the word, and asks for the turn by a file beside it. The holder
  watches the folder, writes what it has and lets go; `cx.let_go` waits for the
  writes.
- **A stored model looks before it writes.** It tells by the file's identity, size
  and time whether another program wrote it, which costs one call. Then it takes
  the fields that changed there, and keeps those that changed here. It looks when
  the person comes back to the app too, and when the app calls
  `cx.read_stored_again()`.

## Alternatives

- **A second module for an app's files, beside `Stored`**, in a form of its own
  such as JSON. A developer would choose between two ways that differ in small
  things, and the rules for damaged files would be written twice.
- **Files behind a handle**, opened with a builder for the limit, the version and
  the copy. The type and its file belong together: with a handle two places in an
  app can open one file with two limits.
- **To hold the lock from inside `read` and `write`.** It would keep two writes
  apart, and not two programs that each go on with the game they read an hour ago.
- **To have stored models take a turn.** The person changes a setting in the window
  while the game is in the terminal. Neither may be refused.
- **To merge what both programs changed in one field.** DukUI does not know what a
  field means. The person sees the app's own value, so that one stays.

## Consequences

- The game's own part is what its results are, and how the scores of its earlier
  version are taken over.
- A game under way is TOML, half as long again as JSON would be. That of the
  game's largest garden has 17 KB.
- Two programs that write one file without a `Turn` lose changes still. DukUI does
  not find that out: the handbook says it, and the example shows it.
- An app that keeps many values of one type has a folder for each.
- What one program changed shows in the other's settings when the person comes back
  to it, and not at once.
