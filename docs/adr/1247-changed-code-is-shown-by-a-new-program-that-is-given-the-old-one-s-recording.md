<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1247. Changed code is shown by a new program that is given the old one's recording

- Status: Accepted
- Date: 2026-12-24

## Context

Whoever changes an app wants to see the change where they were: in the
dialog that was open, with the text that was typed. A program that is
built and started again begins at its first window.

Every change of a DukUI app's state goes through `run`: the person's
commands, what tasks and timers bring, and the time, chance and system
values that `cx` gives (ADR 1022). So an app that is given the same input
again reaches the same state.

## Decision

- **In a debug build what enters an app is written down,** in memory and up
  to 64 MB: a `Recording`. It begins with what the app had stored. A line of
  it is one batch: what came, with the answers `cx` gave.
- **The next build is another program that plays it.** `dukovo preview` and
  `dukovo run --watch` follow the project's files (`app-watch`), build what
  changed and start the new program beside the old one. It plays the
  recording without drawing: no task starts, no file is written, nothing is
  sent, and each question to the outside has the answer from then. Then the
  old one ends, the new one takes its files as they are and shows its
  first picture in place of the last, with the same windows, scroll
  positions, focus and caret.
- **A past that does not fit is played as far as it does.** A command that is
  gone or takes something else ends the playing before it, and the line
  under the app says so: "Kept up to step 214 of 230: `AddNote` takes one
  thing more". A recording holds a check number for each 100 commands. An
  app that reads the clock or chance past `cx` goes another way, and the
  line says from which step on.
- **What a command carries is written with serde,** by what
  `#[derive(Commands)]` makes. A field that cannot be written ends the
  recording at that command, and says its type. A `Secret` is written as an
  empty one.
- **A document is in the recording as the bytes it was read from,** up to
  4 MB of each, and is read from them again. So the windows, the undo and
  what was saved come back whatever is on the disk by then. A larger one,
  or one that is a folder of files, ends the recording and says so. An app
  that was played only in part saves no document over a draft that holds
  what came after.
- **What a recording names is not trusted.** A draft is known by a number
  that DukUI made, and by nothing else that could be a path. On a computer
  that does not run Dukovo, DukUI's file calls refuse every file outside of
  the folders made for the run.
- **What is no code is read again by the program that runs:** words,
  icons, pictures and `bundle.toml`.
- **The same recording serves the tests and the inspector.** `dukovo
  replay` plays a saved one, a random run that fails saves its own, and the
  inspector shows the app as it was after any step: a second process of the
  app plays the recording up to there and stands still.
- **A preview is a function marked `#[dukui::preview]`,** which gives a
  component or the whole app. It is compiled as a test, so it is in no
  program that is shipped, and Cargo's test programs are what `dukovo
  preview`, `dukovo check` and the golden pictures run.

## Alternatives

- **Patching the running program,** by loading changed functions into it.
  It saves starting a program. A changed struct, a new
  variant or a new field of a model has no answer but a restart that loses
  everything, it takes unsafe code, and each system patches its own way.
- **Keeping the state and not how it came to be.** It needs every
  component, model and task to be stored and read back, and a state of the
  old code says nothing of a field the new code has.
- **A state kept each 2,000 commands,** from which a long recording would
  play. It serves an app whose models are all `Stored` alone. A recording
  of 10,000 commands plays in a quarter of a second as it is.
- **DukUI as a shared library in watched builds.** It saves linking DukUI
  into each new program. A changed line is built and linked in 0.5 to 0.7 s
  as it is, and the library would be built with other flags than the app is
  packed with.

## Consequences

- `#[derive(Commands)]` writes more code for each command in a debug build.
- Two programs of the app run for a moment, with memory for both.
- A task that was under way when the code changed starts again once the
  recording was played.
- An app that keeps state in a `static`, or changes it outside `run`, loses
  it with each build. `dukovo check` names such calls where it sees them.
- What the person typed is in the recording, and so are the documents they
  opened. It stays in memory, or is a file that the developer asked for. The
  one that an app leaves for its next build goes as that is asked to end, or
  as the app starts without being asked to play it.
