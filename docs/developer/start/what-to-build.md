<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# What to build

`dukovo new` writes a project that builds, runs and passes its test. Say what
kind of program you want, or begin with a copy of a finished one.

```sh
dukovo new my-app
dukovo new my-tool --kind tool
dukovo new my-game --kind game
dukovo new my-command --kind command
dukovo new my-notes --from notes
```

`dukovo new --list` shows every kind and sample.

## Six kinds of project

| Kind | What it is | Where people meet it | What an AI client can use |
| --- | --- | --- | --- |
| `app` | A program with windows, made with DukUI. This is what you get when you say nothing. | The Super menu, the taskbar and files that it opens | Its commands and queries, with the person asked before a change |
| `tool` | An app with its pages beside a list of them: a chart, a table, settings and help, on made-up rows. To the system it is an app. | As an app | As an app |
| `game` | A small game in a window, made to be read and changed. To the system it is an app. | As an app | As an app |
| `command` | A program for the terminal | Its name, typed in a shell or a script | Nothing yet |
| `service` | A program in the background that others connect to, with an account of its own | An address, such as a web page's, or another app | Nothing yet |
| `files` | Fonts, wallpapers, icons and the like, with no program | The places that use such files | Nothing yet |

An app with windows is ready for [AI clients](../../handbook/src/dukui-ai-clients.md)
without a line of code for them. What you write for people is what a client is offered,
and `dukovo` puts it into the app's manifest.

A tool begins as [Greenhouse](page:samples/greenhouse), with one command for each way
an AI client may be asked about. Put what your tool reads in the place of its rows, and
keep the pages that you need.

A game has a loop of its own: [Games](../guides/games.md) says how one is written.

One bundle has one kind. An app that also needs a program in the background is
usually best as an app that does the work in a
[task](../../handbook/src/dukui-subscriptions.md): it goes on while a window is
hidden, and it asks for one permission less.

## Begin with a sample

Each sample is a whole project with its words, its tests and its previews.

- ![Notes: a list of notes beside an editor](picture:docs/developer/learn/notes/step-8/src/main.rs#library) [Notes](page:samples/notes)\
  A list beside an editor, files of its own, and undo. Good for any app that
  keeps things.
- ![Tasks: a table of tasks](picture:userspace/programs/sdk/samples/tasks/src/previews.rs#some_tasks) [Tasks](page:samples/tasks)\
  A table that sorts and filters. Good for data in rows.
- ![Markdown: a document with its text](picture:userspace/programs/sdk/samples/markdown/src/main.rs#trip) [Markdown](page:samples/markdown)\
  Each window is a file that saves itself. Good for an editor of any kind.
- ![Pictures: a photo in a window](picture:userspace/programs/sdk/samples/pictures/src/previews.rs#a_small_picture) [Pictures](page:samples/pictures)\
  Opens what a person picks. Good for a viewer or a converter.
- ![Greenhouse: a chart beside a list of pages](picture:userspace/programs/sdk/samples/greenhouse/src/previews.rs#the_days) [Greenhouse](page:samples/greenhouse)\
  Pages beside a list, a chart and a table. Good for a tool that shows how
  something is.
- ![Preferences: a window of settings](picture:userspace/programs/sdk/samples/preferences/src/previews.rs#half_of_the_goal) [Preferences](page:samples/preferences)\
  Settings that every window follows.
- ![Clock: a clock's face](picture:userspace/programs/sdk/samples/clock/src/previews.rs#a_minute_and_a_half_left) [Clock](page:samples/clock)\
  Timers, and a face drawn by hand.
- [Comet](page:samples/comet): a game, with its loop and its tests. Good for
  anything that moves by itself.

[Counter](page:samples/counter) is the smallest app,
[Wordcount](page:samples/wordcount) a command for the terminal, and
[Hello HTTP](page:samples/hello-http) a service.

## What you have already

`dukovo init` makes an app of a Rust project you have. It writes `bundle.toml`
and `rust-toolchain.toml`, shows what it would add to `Cargo.toml`, and changes
no file without a yes. Add `--kind` as with `new`, but for
`tool` and `game`, which only `new` writes.

A program that is not in Rust can come to Dukovo as a port, which is built with
Dukovo itself and is in its [catalog](https://github.com/dukovo-os/dukovo/tree/main/ports).
Ask in the [discussions](https://github.com/dukovo-os/sdk/discussions) before you begin
one.

## More that new can do

- `--editor code` or `--editor zed` adds [tasks for your editor](your-editor.md).
- `--github` adds the files that [test and publish on GitHub](../guides/github.md).
- `--id com.example.notes` sets the app's ID. Use a domain that is yours, since
  the ID cannot change once people have the app.

Next, write [your first app](../../handbook/src/first-dukui-app.md), or go to
the tutorial for [a command](../learn/command.md) or
[a service](../learn/service.md).
