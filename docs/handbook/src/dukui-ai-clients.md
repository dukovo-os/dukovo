<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# For AI clients

A person can let an AI client use their apps
([What AI clients may do](ai-clients.md)). An app's commands and queries are
what such a client is offered, so a DukUI app needs no second interface. The
examples are from a shopping list.

```rust
{{#include ../../../userspace/programs/dukui/dukui/examples/groceries.rs:commands}}
```

## Commands

Each command of a model or a component is offered under its ID, with its doc
comment as the description. The person is asked before a client's command
runs, unless it changes only what a window shows (`view`) and sends nothing
out. With no mark, each call is asked about until the person chooses "Don't
ask again". `destructive`, `confirm` and `always_ask` are asked about each
time, as is a command whose `uses` names the camera, microphone, location,
screen capture or elevation. `internal` and `not_scriptable` are never
offered.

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

## Troubleshooting

- A client does not see a command: it is `internal` or `not_scriptable`. One you
  just added is offered from the next `dukovo run` on.
- A card shows a number: the ID type has no `Names`. Implement it on the model.
- A test fails over a mark: the command that changed the thing leaves that use
  out of its `uses`.
