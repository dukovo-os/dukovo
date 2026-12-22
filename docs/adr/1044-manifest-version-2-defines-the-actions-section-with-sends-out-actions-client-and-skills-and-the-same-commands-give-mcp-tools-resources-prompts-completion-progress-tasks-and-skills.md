<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1044. Manifest version 2 defines the `actions` section, with `sends_out`, `actions.client` and skills, and the same commands give MCP tools named with the app's name once, resources, prompts that embed any query, completion, progress, tasks and skills

- Status: Accepted
- Date: 2026-12-22

## Context

Every change in a DukUI app is a command with a lasting ID, recorded in
the commands folder of the app's source with its arguments, its marks
and what its work uses (ADR 1031). A script or an AI client can use an
app through the same commands, if the system knows them without starting
the app and can tell what each may do. ADR 0221 kept the name `actions`
in the bundle's manifest for this.

What the section says decides what a person is asked. actionsd, the
broker between clients and apps, lets a `read` action run without a
question once the app is granted, and asks each time before a `change`.
A bundle may be anybody's, so a section that says less than the app does
is an attack and not only a mistake. A client's model also reads the
names, the descriptions and the schemas, so text in them can steer it.

A client speaks MCP, whose names, lists and answers have limits of their
own, and clients of several revisions of it are in use (ADR 0692).

## Decision

- **Manifest version 2 defines `actions`** (*manifest.json*(5)), and
  ADR 0221's reservation of the name ends. The section has the app's
  description of itself, its `kinds`, `client`, `sends_out`, a list with
  each command, query and prompt that is neither internal nor private,
  and `skills`. Version 2 also has `short_name`, for an app whose ID ends
  in something that cannot start a tool's name, and
  `arguments_reach_data`, for a bundle whose programs can be made to run
  code or show the app's data by their arguments. A version 1 manifest
  with any of them is refused.
- **The bundle build writes the section** from the commands folder
  (`dkv::actions`), never the author by hand. The folder is the same in
  every language, so the module knows nothing of DukUI. It names each
  rule an app breaks (*dukui-commands*(5)): an error stops the build, a
  warning or a note does not.
- **The reader holds every manifest to the same rules.** The `manifest`
  crate checks the limits, the names and what an action's own fields
  imply, whoever signed the bundle, so what *bundle check* takes is what
  installing and actionsd take. A schema may hold only the keywords and
  patterns the build writes: a client's validator runs it, and its model
  reads it.
- **`sends_out` says whether data can leave the app.** It is worked out
  from the permissions, from commands that run outside the sandbox, from
  another bundle's socket in `uses` and from what the actions use, and a
  manifest that says `false` against them is refused. In an app that can
  send data out, a query or a `view` command that takes from a client
  anything but an ID, a `bool`, a choice, a list of IDs, or a list of at
  most 8 of these is a `change`, unless it is `local`: what a client
  puts in an argument may be another app's data.
- **`local` is the app's own promise.** DukUI holds its own calls to it,
  but runs inside the app, so whoever writes the app can break it. The
  sealed image and the Dukovo catalog vouch for it: actionsd takes the
  promise of their bundles. For any other bundle it uses the stricter
  risk (`risk_unless_vouched`), under which a query or a `view` command
  that only `local` keeps from being a `change` is one.
- **`actions.client` names the programs of a bundle that are clients.**
  Such a client is known by its bundle and not by the terminal that
  started it, and it answers for what it runs as itself.
- **What the tests saw is held against the marks.** An app's tests record
  what the work of each command used. The build refuses a command whose
  record uses more than it says, and warns when no test has run since the
  folder changed.
- **A release is compared with the one before.** The folder of the last
  release stays in the source. A version that takes away an action or
  narrows its arguments needs a new major version, since key bindings and
  scripts name both.
- **The same section gives a client everything it sees.** actionsd serves
  it with no app running, and an app declares nothing twice:
  - *Tools.* A tool's name is the app's prefix and the action's name,
    with the app's name in it once: `notes_note_set_pinned`, but
    `viewer_find_duplicates` for `viewer.find-duplicates`. The build
    leaves room for a suffix of four characters in the 48 a name may
    have, for an app whose short name is taken. An answer always has an
    object at its root, in a property `value` when it is none, because
    older clients drop a whole list that holds any other schema.
  - *Resources.* A model's query without an argument, or with only an ID,
    is also a resource. A query of a document type is one for each open
    document, by an ID that DukUI draws at random when the document opens
    and forgets when it closes, never the file's path, and the person is
    asked before each is read.
  - *Prompts* have arguments of the commands' types, and embed the answer
    of any query they name as an attachment, never as a part of their
    text.
  - *Completion* of a prompt's argument or a resource's ID comes from the
    query that lists its choices.
  - *Progress and tasks.* A `long` command's call stays open, or is a
    task, for as long as its work. When the app itself cancels that work,
    the call is answered at once with the app's reason.
  - *Skills* are folders of the bundle in the Agent Skills format, listed
    with the SHA-256 and the size of each file, which signing and
    installing check. A skill's `allowed-tools` may name only what the
    app offers, since its host lets it use those without asking.

## Alternatives

- **Ask the running app what it offers.** Listing the tools of ten apps
  would start ten apps, and an app could change its answer after the
  person agreed to it. The signed manifest is the same for everyone and
  is read without running anything.
- **A second file for clients,** written by hand beside the commands. It
  would say the same as the code in other words, and soon other things.
- **Trust the marks the author wrote.** The marks decide what is asked,
  so a wrong one costs the person and not the author. The checks across
  fields, the tests' records and the reader's own rules each catch what
  the others cannot.
- **Any JSON Schema.** A pattern that backtracks stops a client's
  validator, and a comment in a schema reaches its model unread by anyone.

## Consequences

- A bundle that offers clients anything has a version 2 manifest. A
  Dukovo that reads only version 1 refuses it with a message to update.
- An app's commands are an interface: they are kept or a major version
  ends them, and the build says which it is.
- The marks that make an action less strict are held to: `uses` by DukUI
  and by the app's tests, and `local` by DukUI for its own calls, in an
  app that does not work around it. Neither sees a socket the app opens
  itself, so the build warns of a program that opens sockets and never
  calls `dukui::outbound`, and `local` counts only where someone vouches
  for it.
- **Not yet:** actionsd, which reads the section and serves it over MCP.
  The origins of a command that a web page may send are an empty list
  until DukUI has web views, and the commands folder does not record a
  document type's queries until documents declare them.
