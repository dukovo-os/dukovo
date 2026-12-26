<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# News

What is new in each SDK, and what a change means for the code you have.

## SDK 1.0

The first SDK is a preview. It is for apps in Rust with DukUI, for services
and for commands.

- `dukovo new` writes a project, and [`dukovo preview`](../handbook/src/dukui-previews.md)
  shows it on the computer you have as you write it.
- `dukovo run` tries it on a Dukovo in a window of its own, and says which
  [permission](../handbook/src/dukui-permissions.md) it lacks.
- `dukovo check` and `dukovo test` find what a person could not read or reach.
- [`dukovo trace`](../handbook/src/dukui-trace.md) shows what held up a frame.
- [`dukovo publish`](../handbook/src/publishing-an-app.md) puts the app on a page of
  your own, signed, and people's computers find each new version.
- `dukovo docs` has these pages without a network, and `dukovo mcp` gives them
  to an AI client.

## Changes to DukUI before 1.0

DukUI is a preview until its 1.0. A name or a default may change until then,
and each change is listed here with what to write in its place. An app says in
`bundle.toml` which SDK it wants, so nothing changes until you raise that
number. There have been no such changes yet.
