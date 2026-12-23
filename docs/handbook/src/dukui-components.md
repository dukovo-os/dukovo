<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Components and commands

A component is a plain struct of state with four answers: what its window
shows (`view`), what each command does (`run`), which commands can run now
(`command_state`) and what it listens to (`subscriptions`). This page
follows [Your first DukUI app](first-dukui-app.md). The attributes are
listed in dukui-commands(5).

## Commands

Everything a person can do is a variant of an enum that derives
`Commands`. The clock in DukUI's examples has three:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:commands}}
```

A variant's doc comment describes the command, and its field is its
argument. Attributes say what kind of command it is:

- `view` changes what the window shows and nothing the person made, such
  as whether a calendar is open.
- `internal` is sent by the app's own code, such as a timer or a task.
- `standard = New`, `standard = Delete` and the like join the command to
  DukUI's standard commands, with their keys and menu places.
- `shortcut = "Ctrl+Up"` gives a command of the app's own a key.
- `destructive`, `confirm` and `long` say that a command destroys
  something, asks first, or takes a while.
- `returns = Type` is the answer a command gives to whoever sent it.

## View and run

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/clock.rs:component}}
```

`view` reads the state and returns a new description of the window. It
changes nothing. `run` is the only place the state changes, and DukUI
calls `view` again after it. A widget takes the value to show and the
command to send, so no widget holds the app's state.

## Models

State that several windows show goes in a model, held in a `Shared`. A
model has commands of its own, and a component reaches it with
`cx.send(&self.library, command)`. The notes app keeps its notes in one:

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/library.rs:model-commands}}
```

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/notes/library.rs:model}}
```

A component reads a model with `get()` in its view, which rebuilds that
view when the model changes. `Shared::of_app()` finds the model the app
registered with `.model_with(..)`.

## Effects and undo

The `Cx` that `run` is given is how a command affects anything outside its
own fields: `cx.spawn` starts a task, `cx.send` passes a command on,
`cx.focus` and `cx.reveal` move the person's attention, `cx.announce`
speaks to a screen reader and `cx.open_window` opens a window.

`cx.undo(inverse)` records the command that takes the change back. All
that one command records, with the commands it sends, is one step, and a
command that calls `cx.fail` records none. The `SetPinned` arm above keeps
the value from before and records a `SetPinned` with it.

## Command state

`command_state` says whether a command can run, so that its button, menu
item and key agree. Give a reason when it cannot: the person sees it and a
screen reader says it.

- `CommandState::available()`: it can run.
- `CommandState::unavailable(reason)`: not now, such as with nothing
  selected.
- `CommandState::gone(reason)`: what it names no longer exists, so an undo
  step that needs it is dropped.

## What the card of a call says

When an AI client calls a command, the person may be asked on a card
first. The card says the command's `.card` message, with each ID read as
the name your `Names` gives. Two methods add to it:

- `describe` gives the whole sentence, where one message cannot say it.
- `acts_on` names what the command reads besides its arguments, such as
  the recipients of a draft it sends. Each is a line of the card, and the
  command runs at the person's yes only if the same is read then.

A card has at most 64 lines, and each argument has its label and the start
of its value there. A long list is cut and says how many more there are. A
command whose single values need more lines is refused with nobody asked, so
`acts_on` adds a list as one value and not as a line for each item.

```rust,ignore
fn acts_on(&self, command: &NoteCommand, on: &mut ActsOn) {
    if let NoteCommand::Send { draft } = command {
        on.text(t!("note-recipients"), Text::data(&self.recipients(*draft)));
    }
}
```

## Parts

A component may hold another as a `Part<T>` field and show it with
`part!(self.folders)`. The part has its own state and commands, and its
holder sends it commands as it does to a model. For a part found by key,
`part!(self.tabs[id])` reads it from a map or a `Vec`.

## What an AI client leaves behind

What a command of an AI client or a web page changes keeps a mark, and so
does the work it sets going. Later the app may send something by itself, as
a timer does. DukUI then looks at the marks on all that this work read, and
holds the send back when the client's own command named no such use in its
`uses`. The person is asked on a card, which names the items that the client
changed. The send waits for the answer, and so do the commands that come
after it in the same work. A yes counts for these marks and this use from
then on. Where the work opens an address, which may hold what the client
read, the card shows it and a yes is to that address alone. After a no the
send is refused, as `cx.send(..).then(..)` or the `outbound` call hears, and
the work ends there.

An app that sends by itself says which item it sends, so that a client's
item holds up none of the person's:

- The model declares `reports_touched` and calls `cx.touched(key)` for each
  item it changes. A mark is then on that item alone.
- `cx.sending_from(&self.outbox, &id)` names the item a command sends. The
  send meets the marks of that item and of nothing else the command read.
- `cx.run_apart(command)` begins work of the app's own, such as the next
  send. A command with arguments takes along the marks that this work met,
  since they may hold what a client wrote. One without, such as `Try`,
  takes none.

A copy is a client's only where DukUI can tell. A command of the app's own
that touches an item leaves on it the marks of the items it named with
`cx.sending_from`, or, when it named none, those of the windows and parts it
read. So a draft that a timer saves from a window a client changed is still
the client's. These are not copied:

- the marks of a model that the command read without naming an item. Name
  the item with `cx.sending_from` before copying it to another model;
- any mark to a whole model, a window or a part.

A `Sender` from `cx.sender()` carries the marks that the command that made
it had met. DukUI cannot tell whose words a thread of the app's own sends.
Give what a client asked for to a task, never to such a thread.

## Troubleshooting

- A button stays dimmed: read its reason in a test with `.reason()`, or
  run the app with the [inspector](dukui-inspector.md).
- The view does not change after a model does: the view must read the
  model with `get()`, not from a copy kept earlier.
