<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Questions people ask

## What is ready?

The SDK is a preview. Apps with windows, commands for the terminal and services can be
written, tested and published with it today, and an app made with it runs on every later
Dukovo. DukUI itself can still change a name until its 1.0. Each change is in the
[news](page:news) with what to write in its place, and none reaches you until you raise
the SDK's number in `bundle.toml`.

## Which languages can I write in?

Rust. We want one kit that is good before there are several, so everything is proved in
Rust first, by apps of our own among others. Other languages follow when that is a
standard worth copying. You can say which one you want in the
[discussions](https://github.com/dukovo-os/sdk/discussions).

If Rust is new to you, [Without Rust yet](../start/without-rust.md) says how little of it
a first app needs.

## What does it cost?

Nothing. There is no account, no fee and no share of what you earn. The SDK is open source
under the Apache License 2.0 or the MIT license, as you choose. Your app has the license
that you give it, and may be closed and sold.

## Do I need a Dukovo?

No. You write, preview and test on Linux, macOS or Windows, and `dukovo run` starts a
Dukovo in a window. A real one is good to have before you publish, for its touchpad and
its screen.

## Who checks my app before it is out?

You do, with [`dukovo check`](../guides/before-you-publish.md), your tests and your eyes.
Nobody else has to say yes. What keeps people safe is [the sandbox](../guides/safety.md) and
your signature, not a reviewer.

## Can my app run on Linux, macOS or Windows too?

DukUI draws an app there for its preview and its tests, which is not a way to hand it out.
Keep what your app does in a crate of its own, with no DukUI in it, and other programs can
use it.

## Can I bring an app that I have?

When it is in Rust, `dukovo init` makes a project of it, and a command for the terminal
often runs as it is. Its windows are written again with DukUI. The pages on
[SwiftUI](../coming-from/swiftui.md), [WinUI](../coming-from/winui.md),
[Qt](../coming-from/qt.md), [GTK](../coming-from/gtk.md), [React](../coming-from/react.md)
and [Electron](../coming-from/electron.md) show what becomes what.

## Do I have to do something for AI clients?

Not for an app with windows. Each command that you write for people is offered to the AI
clients that they run, with your words, and `dukovo` writes that into the app's manifest.
The system asks the person before anything of theirs changes. Mark what is private or
cannot be taken back: [For AI clients](../../handbook/src/dukui-ai-clients.md).

A command for the terminal, a service and a bundle of files offer AI clients nothing by
themselves yet.

## Can I turn that off?

Yes. `#[command(not_scriptable)]` keeps one command from scripts and clients, and
`internal` keeps one for the app alone. The person has the last word: no client reaches an
app that they did not let it use.

## May an AI write my app?

Yes, and it does better when it can look things up: `dukovo mcp` gives an AI client these
pages, the checks and pictures of your app. You sign the app, so read what you sign.

## Does the SDK send anything home?

No. There is no count, no report and no account. It uses the network to fetch what you ask
for and to publish. [The SDK](../../handbook/src/sdk.md#what-leaves-your-computer) has the
whole list.

## Do I learn how many people use my app?

Only what your web server or GitHub counts. The app tells you nothing by itself, and one
that does has to ask for the network and say so.

## Can people pay for my app in it?

There is nothing for it in the SDK. Sell it on a page of yours, and give the buyer a file or
a code.

## Which computers do my apps run on?

Those that run Dukovo, which are PCs with a 64-bit Intel or AMD processor.

## Can I use the pages without a network?

Yes. `dukovo docs button` shows a page in the terminal, and `dukovo docs --open` opens the
site from your disk.

## How do I ask, or say that something is wrong?

- To ask or to suggest: the [discussions](https://github.com/dukovo-os/sdk/discussions).
- A fault: an [issue](https://github.com/dukovo-os/sdk/issues), with the smallest app that
  shows it.
- A security problem: in private, as
  [the policy](https://github.com/dukovo-os/dukovo/blob/main/SECURITY.md) says.
- A mistake on a page: **Change it** beside each page opens its source.
