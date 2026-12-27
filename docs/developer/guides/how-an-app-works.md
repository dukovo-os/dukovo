<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# How an app works

An app is state, a view of it, and commands that change it. You write those
three. DukUI does the rest: it draws, listens to the keyboard and the pointer,
speaks to screen readers, and offers your commands to menus, scripts and AI
clients. This is a whole app:

```rust
{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs:struct Counter}}

{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs:enum CounterCommand}}

{{#include ../../../userspace/programs/sdk/samples/counter/src/main.rs:impl Component for Counter}}
```

## From a press to the picture

1. A person presses **Increment**. The button holds the command
   `CounterCommand::Increment` and no code.
2. DukUI asks `command_state` whether the command can run now. If not, the button
   was gray already, and nothing happens.
3. It calls `run` with the command. This is the only place where your state changes.
4. It calls `view`, which describes the window as the state now has it.
5. It compares that with the view before, and draws what is different.

You never change a widget. When the count is on the screen in three places, all
three are right, because each is made from the state.

A shortcut, a menu, the command palette, a test, a script and an AI client all come
in at step 2. That is why a command is worth more than a closure on a button: you
write it once, with its words, its key and its rules, and each way in has it.

## Where your code goes

| What you want | Where |
| --- | --- |
| Keep something | a field of the component, or of a [model](../../handbook/src/dukui-components.md) that windows share |
| Show something | `view`, from the state, with no effect on anything |
| Change something | `run`, for a command |
| Say when a command cannot be used, and why | `command_state` |
| Do what takes time: a file, the network, a long sum | a [task](../../handbook/src/dukui-subscriptions.md), begun in `run` with `cx` |
| Begin work as the window opens | `start` |
| Hear a clock, a stream or the system | `subscriptions` |
| Give memory back | `trim` |

## One thread for the window

`view` and `run` are called on the thread that draws, one after another, so your
state needs no lock. It also means that a slow `run` holds the window up. At 60
pictures a second there are 16 milliseconds for all of it, so anything that waits
for a disk or a network goes into a task:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:run}}
```

The task runs elsewhere, and what it brings comes back as a command. `view` needs no
such care: build the whole window each time, and put long lists in
[`list`](reference:list), which makes only the rows that show. When something is slow all
the same, [a trace](../../handbook/src/dukui-trace.md) names the line.

## State that DukUI keeps

What is only about how the window stands at this moment is not in your state: where a
list is scrolled to, which field has the focus, the text cursor, what is halfway
through an animation. DukUI keeps those for each element, and finds an element again
by its place in the view. In a list whose rows move, `.key(..)` tells it which row is
which:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/testing/chores.rs:fn list}}
```

## Around the app

- **The system** starts your program in [a sandbox](safety.md), gives it a window and
  hands it the files that a person picks.
- **Your words** are in `i18n/`, a folder for each
  [language](../../handbook/src/dukui-words.md). `view` names a message, and the text
  is looked up in the person's language.
- **`bundle.toml`** says who the app is and what it asks for.
- **`commands/`** says what the app offers to scripts and
  [AI clients](../../handbook/src/dukui-ai-clients.md). `dukovo` writes it from your
  code, and you commit it, so that a change of it is seen in a review.

## An app with several pages

`dukovo new my-tool --kind tool` writes one, [Greenhouse](page:samples/greenhouse): a list
of its pages at the left, a chart, a table, settings and help. Each page is a method that
`view` picks by where the person is, and what the pages are about is in a model that knows
of no window:

| File | What is in it |
| --- | --- |
| `src/house.rs` | the model: its rows, its commands, and what an AI client is asked about |
| `src/main.rs` | the window: the list, a method for each page, and the keys that go to one |
| `src/prefs.rs` | the settings, a field for each |
| `previews/` | the made-up rows, until yours take their place |

```rust
{{#include ../../../userspace/programs/sdk/samples/greenhouse/src/main.rs:fn view}}
```

## In a terminal too

An app with windows can work in a terminal as well, as a game that plays in text
over SSH does. Say so in `bundle.toml`:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_app.toml:terminal}}
```

The app's name, the last part of its ID, is then a way to use it from a
terminal: the words after it reach `main`, and its input and output are the
terminal's. `display` becomes optional, so the app also installs and runs where
there is no desktop. `main` chooses:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/terminal.rs:start}}
```

[`can_show_windows`](reference:can_show_windows) opens nothing and does not
wait. `dukovo run --text` runs the app at your own terminal, and `dukovo check`
starts it with no display and `--help`, which it has to answer without a window
and without waiting.

## Next

- [Components and models](../../handbook/src/dukui-components.md), when a second window
  shows the same thing.
- [Commands and menus](../../handbook/src/dukui-commands.md), for undo, menus and
  shortcuts.
- [Testing](../../handbook/src/dukui-testing.md): a test presses the buttons and reads
  what a screen reader reads.
