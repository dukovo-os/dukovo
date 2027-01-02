<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Samples

Each sample is a whole project that builds alone, with its words, its tests
and its previews. Read its code here, or start from it:

```sh
dukovo new --from notes my-notes
```

Each is written as we would write an app to hand out: every word in a message, a reason
for each thing that cannot be done, Undo, and tests that press the buttons.

- ![Counter: a count and three buttons](picture:userspace/programs/sdk/samples/counter/src/main.rs#a_large_count) [Counter](page:samples/counter)\
  A number and the buttons that change it. The smallest app with a window.
- ![Notes: a list of notes beside an editor](picture:userspace/programs/sdk/samples/notes/src/previews.rs#a_note_is_open) [Notes](page:samples/notes)\
  A list beside an editor, files of its own, and Undo. [The tutorial](learn/notes.md)
  builds it in nine steps.
- ![Tasks: a table with dates](picture:userspace/programs/sdk/samples/tasks/src/previews.rs#some_tasks) [Tasks](page:samples/tasks)\
  A table that sorts and filters, and what a script or an AI client may do with it.
- ![Markdown: a letter with its headings](picture:userspace/programs/sdk/samples/markdown/src/main.rs#trip) [Markdown](page:samples/markdown)\
  Documents, each in a window of its own that saves by itself, keeps earlier versions
  and prints.
- ![Pictures: a picture in a window](picture:userspace/programs/sdk/samples/pictures/src/previews.rs#a_small_picture) [Pictures](page:samples/pictures)\
  A file that the person picks, read beside the window.
- ![Preferences: a day's glasses of water](picture:userspace/programs/sdk/samples/preferences/src/previews.rs#half_of_the_goal) [Preferences](page:samples/preferences)\
  A second window, and settings that every window follows.
- ![Greenhouse: a chart beside a list of pages](picture:userspace/programs/sdk/samples/greenhouse/src/previews.rs#the_days) [Greenhouse](page:samples/greenhouse)\
  A tool: a chart, a table, settings and help beside a list of them, and a command of
  each class for AI clients. `dukovo new --kind tool` begins as this one.
- ![Clock: a face with its hands and a timer](picture:userspace/programs/sdk/samples/clock/src/previews.rs#a_minute_and_a_half_left) [Clock](page:samples/clock)\
  Timers, and a face that is drawn by hand.
- ![Comet: a ship under falling comets](picture:userspace/programs/sdk/samples/comet/src/previews.rs#a_game_is_played) [Comet](page:samples/comet)\
  A whole small game: a loop of its own, and rules that a test plays a thousand times.
  [The guide on games](guides/games.md) reads it through.

Two have no window:

- [Wordcount](page:samples/wordcount): a command for the terminal, with
  [its tutorial](learn/command.md).
- [Hello HTTP](page:samples/hello-http): a service that others connect to, the permission
  that it asks for, and [its tutorial](learn/service.md).

`dukovo new --list` says the same in the terminal. For one part of the kit alone, look in
the [reference](page:reference/index): each page has an example that is built and tested.
