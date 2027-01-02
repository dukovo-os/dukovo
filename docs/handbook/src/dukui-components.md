<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Components and models

A component is a plain struct of state that says what its window shows and what each command
does. State that several windows share goes into a model. DukUI builds the view again when
either changes, so your code never updates a widget by hand.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:window}}
```

## View and run

`view` reads the state and returns a new description of the window. It changes nothing.
`run` is the only place where the state changes, and DukUI calls `view` again after it. A
widget takes the value to show and the command to send, so no widget holds your app's state.

A component also answers which commands can run (`command_state`, in
[Commands and menus](dukui-commands.md#when-a-command-cannot-be-used)) and what it listens to
(`subscriptions`, in [Tasks and subscriptions](dukui-subscriptions.md)).

## Models

A model has state and commands of its own. A window holds it in a `Shared`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:model}}
```

Read it with `get()` inside `view`, which rebuilds that view when the model changes. Send it
a command with `cx.send(&self.bookmarks, command)`. The group names its model with
`#[commands(model = Bookmarks)]`, and a component whose view holds the model's commands lists
them with `uses(..)`.

A component that has no command, as one that only shows others beside one another, says
`type Command = NoCommands;`, and its `run` is `match command {}`.

A type of your own that a command carries derives `CommandArg`, which is all it takes: the derive
needs no window and no command. So the type stands where it has its meaning, in the module of the
rules or of the data, and the commands import it from there. The derive writes serde's `Serialize`
and `Deserialize` as well, so a stored file can hold the type.

## Giving windows a model

Register a model on the app with `.model(..)`, or `.model_with(..)` when it needs the app to
be running while it is made. `Shared::of_app()` finds it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:app}}
```

The app can run with no window, for example for an AI client's command. Set up in a model, not
in a window, what a model's commands need.

## Effects

The `Cx` that `run` receives is how a command reaches beyond its own fields. `cx.spawn` starts
a task and sends its result back as a command. `cx.send` passes a command on. `cx.focus` and
`cx.reveal` move the person's attention, `cx.announce` speaks to a screen reader, and
`cx.open_window` opens a window. `cx.undo` records how to take a change back.

## Parts

A component may hold another component in a `Part<T>` field and show it with
`part!(self.total)`. The part has its own state and commands, and its holder sends it
commands as it does to a model. In a map or a `Vec` of parts, `part!(self.tabs[id])` shows
the one with that key.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:part}}
```

A button of the part may be there for something the window does, such as Save in an editor's own
bar. The part then names the window's commands in `uses(..)`, as it does a model's, and holds the
button as if it were its own. The command goes to the nearest component around the part that has
such commands: its `command_state` dims the button and its `run` does the work. To hear what the
part itself does, its holder shows it with `.on_command(..)`.

A test builds the app and uses it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:test}}
```

## What the card of a call says

When an AI client calls a command, the person may be asked on a card first. The card shows
the command's `.card` message, with each ID read as the name your `Names` gives. `describe`
gives a whole sentence where one message cannot. `acts_on` names what the command reads
besides its arguments, and the command runs after a yes only if the same is read then.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/models.rs:acts_on}}
```

A card holds at most 64 lines and cuts a long list, so add a list as one value.

## What a client changes

What an AI client or a web page changes keeps a mark, and so does the work it starts. If your
app later sends such an item by itself, DukUI holds the send and asks the person, unless the
client's command named that use in `uses`. To keep the mark on one item, declare
`reports_touched` in the model and call `cx.touched(key)` for each item you change. Name the
item that a command sends with `cx.sending_from`. Start your app's own next job with
`cx.run_apart`. Do not pass a client's content to a thread of your own: give it to a task.
[Letting AI clients use your app](dukui-ai-clients.md) says more.

What the person starts in one window and a `Sender` takes to another is the
app's own there: `cx.origin()` says `Origin::App` and not `Origin::Person`. A
command that asks the person before it replaces something therefore refuses
`Origin::Client` and `Origin::Page`, and asks for all others.

## Troubleshooting

- The view does not change after a model does: the view reads a copy kept earlier. Read the
  model with `get()` in `view`.
- A trace shows a view described over and over, and nothing changes in it. If a model that
  changes often is why, read it with `get_by(|model| ..)`: the view is described again only
  when the closure gives another value. If a command of the component's own is why, call
  `cx.keep_view()` in it.
- `Shared::of_app()` panics: the app registers no model of that type. Add `.model(..)`.
- A command of a model does not compile in a view: add it to the group's `uses(..)`.
