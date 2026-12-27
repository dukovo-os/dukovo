<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Write an app for Dukovo

In Rust, on the computer you have. `dukovo new` makes a running app, and
`dukovo preview` shows each change as you save it.

```sh
# Linux, macOS or Windows, with Rust
cargo install dukovo
dukovo new hello && cd hello
dukovo preview
```

[Your first app, 10 minutes](../handbook/src/first-dukui-app.md)
[What to build](start/what-to-build.md)
[Without Rust yet?](start/without-rust.md)

![The Counter app: a count, and two buttons that change it](picture:userspace/programs/sdk/dukovo/templates/app/src/main.rs#counting)

## See it as you write it

Every theme, language and size beside each other. The state stays when the
code changes. [Previews](../handbook/src/dukui-previews.md)

## Try it on a Dukovo

The kit starts one in a window. The same sandbox and questions as on people's
computers. [The SDK](../handbook/src/sdk.md)

## Ready for AI clients

What people can do in your app, their AI client can do for them. You write no
second interface, and the system asks the person before a change.
[How it works](../handbook/src/dukui-ai-clients.md)

## For everybody

Keyboard, screen reader, large text and right to left come with every element,
and a check says what you missed.
[Accessibility](../handbook/src/dukui-accessibility.md)

## Ask for little

The tools say which permission is missing, and which one nobody needs.
[How an app is kept safe](guides/safety.md)

## Give it to people

A signed page of your own with updates. No account, no review, no fee.
[Publishing](../handbook/src/publishing-an-app.md)

## Begin

- [Your first app](../handbook/src/first-dukui-app.md)
- [The Notes app, in nine steps](learn/notes.md)
- [A command for the terminal](learn/command.md)
- [A service](learn/service.md)
- [Coming from SwiftUI](coming-from/swiftui.md), [WinUI](coming-from/winui.md),
  [Qt](coming-from/qt.md), [GTK](coming-from/gtk.md), [React](coming-from/react.md) or
  [Electron](coming-from/electron.md)

## Guides

- [How an app works](guides/how-an-app-works.md)
- [Commands and menus](../handbook/src/dukui-commands.md)
- [Layout](../handbook/src/dukui-layout.md)
- [Files](../handbook/src/dukui-files.md)
- [The network](guides/network.md)
- [Testing](../handbook/src/dukui-testing.md)
- [All guides](page:guides/index)

## Look it up

- [Every element, with its picture](page:reference/index)
- [All of it on one page](answers/one-page.md)
- [What an app can use of the system](page:reference/services)
- [The manual](page:reference/manual/dukovo.1)
- [Samples](samples.md)

## Get it right

- [Design](design/index.md)
- [How do I...?](answers/how-do-i.md)
- [What a message means](answers/messages.md)
- [Before you publish](guides/before-you-publish.md)
- [Questions people ask](answers/questions.md)

## News

- [SDK 1.0](news.md) preview, run, check and publish with one command
- [Changes to DukUI before 1.0](news.md#changes-to-dukui-before-10)
- [Ask or suggest](https://github.com/dukovo-os/sdk/discussions)
