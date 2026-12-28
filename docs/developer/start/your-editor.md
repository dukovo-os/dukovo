<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Your editor

Any editor works. What makes one pleasant is
[rust-analyzer](https://rust-analyzer.github.io/), which completes names, shows
the documentation of what is under the pointer and marks mistakes as you type.
It needs no setting up for Dukovo: a new project's `rust-toolchain.toml` names
the SDK's toolchain, and the editor takes DukUI's source from there.

## Tasks for running and testing

```sh
dukovo new notes --editor code
dukovo new notes --editor zed
```

`--editor` adds a task for `dukovo run` and one for `dukovo test`. For a project
you have, run `dukovo init --editor code` in its folder.

- **Visual Studio Code:** Terminal, Run Task. The errors of a build are listed
  under Problems. Code offers to install rust-analyzer when it opens the folder.
- **Zed:** open the command palette and choose `task: spawn`. rust-analyzer comes with
  Zed.

For another editor, have it run the same two commands in the project's folder.

## Keep the preview beside your code

`dukovo preview` opens a window with your app, alive, and follows each file you
save. Put it on the other half of the screen, and start it once:

```sh
dukovo preview
```

[Previews](../../handbook/src/dukui-previews.md) has its themes, languages and
sizes. To follow the app on a Dukovo in the same way, use `dukovo run --watch`.

## The reference at hand

The documentation your editor shows for a name is the text of this site's
[reference](page:reference/index). For more of it without leaving the terminal:

```sh
dukovo docs button
dukovo docs --open button
```

## An AI client in your editor

A client that writes code with you knows little of DukUI by itself. `dukovo mcp`
gives it these pages, the check, your tests and pictures of your previews. Most
clients take it with this in their settings:

```json
{ "mcpServers": { "dukovo": { "command": "dukovo", "args": ["mcp"] } } }
```

[The SDK](../../handbook/src/sdk.md#ai-clients) says what a client can do with it
and what it cannot.

## Troubleshooting

- **Every name of DukUI is marked as unknown.** The SDK is not here yet. Run
  `dukovo test` in the folder once, which fetches it, and restart rust-analyzer.
- **The words of `t!` are marked as missing.** `t!` reads `i18n/en-US/` when the
  code is checked. Save the `.ftl` file, then the Rust file.
- **The editor builds with another Rust.** It does not read
  `rust-toolchain.toml`, or a setting of its own names a toolchain. Open the
  project's own folder and not one above it, and remove that setting.
