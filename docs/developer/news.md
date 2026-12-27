<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# News

What is new in each SDK, and what a change means for the code you have.

## SDK 1.0

The first SDK is a preview. It is for apps in Rust with DukUI, for services
and for commands. Other languages follow once it has proved itself in Rust.

- `dukovo new` writes a project, and [`dukovo preview`](../handbook/src/dukui-previews.md)
  shows it on the computer you have as you write it.
- `dukovo run` tries it on a Dukovo in a window of its own, and says which
  [permission](../handbook/src/dukui-permissions.md) it lacks.
- `dukovo check` and `dukovo test` find what a person could not read or reach.
- [`dukovo trace`](../handbook/src/dukui-trace.md) shows what held up a frame.
- An app whose windows are [documents](../handbook/src/dukui-documents.md) saves
  by itself, keeps earlier versions and [prints](../handbook/src/dukui-printing.md).
- [`dukovo publish`](../handbook/src/publishing-an-app.md) puts the app on a page of
  your own, signed, and people's computers find each new version.
- What people can do in an app is offered to their
  [AI clients](../handbook/src/dukui-ai-clients.md) too, with the person asked before a
  change. `dukovo` keeps what an app offers in its manifest by itself.
- [`dukovo gallery`](../handbook/src/sdk.md) shows every control on the computer
  you have, each with the code that makes it.
- `dukovo docs` has these pages without a network, and `dukovo mcp` gives them
  to an AI client.

## Changes to DukUI before 1.0

DukUI is a preview until its 1.0. A name or a default may change until then,
and each change is listed here with what to write in its place. An app says in
`bundle.toml` which SDK it wants, so nothing changes until you raise that
number. There have been no such changes yet.
