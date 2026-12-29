<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Being usable by AI clients

A person can let an AI client use their apps
([What AI clients may do](ai-clients.md)). An app's commands and queries are
what such a client is offered, so a DukUI app needs no second interface. The
examples are from a shopping list.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:commands}}
```

## The five classes

Every command and query has one of five classes, which decides whether the
person sees a card. Give each the strictest one that is true of it.

| Class | What a client's call does | How you write it |
| --- | --- | --- |
| Looks | Runs with no card once the app was let in. It tells nothing of the person | A `view` command that sends nothing out; a query with no mark |
| Reads | Asks, and says what will be read | `#[query(sensitive)]` |
| Changes | Asks until the person chooses "Don't ask again" | A command with no mark |
| Always asked | Asks each time | `destructive`, `confirm`, `always_ask`, or `uses(..)` naming the camera, microphone, location, screen capture or elevation |
| Never offered | The client does not see it | `internal`, `not_scriptable`, `#[query(private)]` |

## A command or a query?

A command does something, and a client's call of it is what a press is for a person. A query only
answers, and changes nothing. What a client should be able to find out, such as what is on the
list, is a query: do not make it guess from what the window shows. A prompt offers a task to start
from, and does nothing by itself.

## Commands

Each command of a model or a component is offered under its ID, with its doc
comment as the description. A command that nothing closes is offered, so
look at the list when you add one. A `destructive` command also asks the
person who presses it: give it `confirm`, or name its undo step with `.undo`,
or `dukovo check` says so.

`uses(..)` names what the work needs, such as `network.outbound`, so that the
card can say it. `local` promises that nothing leaves the computer.

## What a card says

A card's sentence is the `.card` attribute of the command's message, or the
message itself. Arguments that the sentence does not name are listed under
it. An ID reads as the name that `Names` gives it, never as a number.

```ftl
{{#include ../../../userspace/programs/dukui/dukui/i18n/en-US/groceries.ftl:order}}
```

A command marked `confirm` also shows the `.confirm` attribute. When a
command reads more than its arguments, such as the whole list, add it in
`acts_on`. The card shows it, and the person's yes counts only while it is
the same.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:model}}
```

Where what `acts_on` adds shows an argument better than its own line would,
as the lines before and after a change show the passages it replaces,
`on.instead_of("passages")` leaves that line out. The yes is held to the
argument all the same.

The marks of a command say how strictly the person is asked: a `view` runs
once they let the client use the app, a change is asked about until they
relax it, and one that is `destructive`, `confirm` or `always_ask` is asked
about each time. Where that depends on the values, say it in `acts_on` too:

```rust,ignore
fn acts_on(&self, command: &SoundCommand, on: &mut ActsOn) {
    if let SoundCommand::SetVolume { percent: ..10 } = command {
        on.stricter(Stricter::AlwaysAsked);
    }
}
```

The command then waits for a card although the person relaxed it. This only
adds to what the marks say. For a query, `reads` does the same with the
arguments as the client gave them.

## Queries and prompts

Queries answer a client's questions, and prompts offer it a task to start
from. `d.queries()` and `d.prompts()` declare them. A query's card is the
`.card` of its message. Mark a query `#[query(sensitive)]` when it reads the
person's own content, so that the person is asked first, and
`#[query(private)]` to keep it from clients.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:queries}}
```

A query that has to wait returns a `Later<T>`, and has ten seconds:
`Later::spawn(..)` awaits a future, and `Later::spawn_blocking(..)` reads
files or asks a service on a thread that may wait.

## Windows

A model answers with no window open: the app is started for a client without
one. Where a command has something to show, its model opens a window with
`cx.open_window(..)`. It opens behind the window that the person uses.

## Words that somebody else wrote

A client's model reads your app's answer as it reads the person. The name of a
file, the subject of a letter or the title of a page may hold an order that the
person never gave. Return each text that neither the person nor your app wrote
as `Quoted`, alone or as a field of a record:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/ai_clients/quoted.rs:Quoted}}
```

The system hands such texts to the client apart from the answer, and says that
they are data. Keep `String` for your app's own words, such as the name of a
folder that every person has. A command never takes a `Quoted`: what a client
sends is the client's own text.

## What a client changed

A client's change leaves a mark on what it changed, and the mark lasts across
a restart. A later command of yours that sends that thing names it with
`cx.sending_from(..)`, and the person is asked first, because what a client
wrote is not what they wrote. A command that a client's chain reaches and that
is stricter than the one it called has a card of its own.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:marks}}
```

An app that keeps notes of who changed what has the client's name from
`cx.origin()`. Two clients can have one name, and a client can have another
one after an update, so note `cx.client_key()` beside it, which is the same
for one client for good and no other's.

What a command may do can depend on who calls: a client takes back its own
changes, and no other client's. `dukui::calling_client()` says for whom the app
is asked in `command_state`, `describe`, `acts_on` and `reads`, with the
client's name and its key. It is none for the person and for the app itself, as
when a button is drawn.

## Testing

`mcp_call` calls as a client named "Test" that the person let use the app.
`card()` is the card to answer next, `answer_card` answers it, `cards()` lists
every card shown, and `relax_for_client` is the person's "Don't ask again".
The call's `result()` is what the client is answered.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:test}}
```

The test does not read the app's manifest, so it asks nothing about a query or
a `view` command only because an argument could carry text out of the
computer, and it takes `local` at the app's word.

## Three faults people make

- **A command is offered that should not be.** A command that nothing closes is offered. Mark what
  is for the window alone `internal` or `not_scriptable`.
- **A card shows a number.** The ID type has no `Names`. Implement it on the model.
- **A stranger's words arrive as the app's own.** A name of a file or a subject of a letter is
  returned as `String`. Return it as `Quoted`.

## Troubleshooting

- A client does not see a command: it is `internal` or `not_scriptable`. One you
  just added is offered from the next `dukovo run` on.
- A test fails over a mark: the command that changed the thing leaves that use
  out of its `uses`.
