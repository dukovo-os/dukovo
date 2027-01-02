<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# How an app is kept safe

People install an app of somebody they do not know. That works because the system
holds the app, and no promise of its author's is needed. This page says what holds
yours, what that means for your code, and what is left to you.

## The sandbox

An app sees the system's programs and libraries, to read only, a folder of its own,
and what the person gives it. It does not see their files, other apps or their data,
nor the network or a device that it did not ask for. You turn nothing on for this. It is
the same for every app, in `dukovo run` as well as once it is installed.

| Your app wants | How it gets it |
| --- | --- |
| A window, sounds, the clipboard, its own folder | It has them. |
| A file | The person picks, drops or opens it. That is the consent, for that file alone. |
| The internet, a folder of the person's, a port | `bundle.toml` asks, with your reason. |
| The location, a camera | The app [asks as it needs it](../../handbook/src/dukui-permissions.md), with your reason. On a Dukovo no question shows yet, and the app is told that nobody was asked. |
| Something of the administrator's | It does not. |

[What an app can use](page:reference/services) has every line.

## Ask for less

Each thing an app asks for stands in the sheet that people read before they install
it, and on its page. An app that asks for little is installed more.

- A file chooser needs no permission. A folder does.
- Ask for one folder to read before you ask for all to write.
- Make it `optional` when the app is of use without:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_app.toml:optional}}
```

- `dukovo run` says at the end what the app asks for and has not used in its last five
  runs.
- A version that asks for more than the last one waits for the person's yes.

## Only your version

`dukovo publish` signs the app with a key that you alone have. A computer takes an
update from the key that the app came with and from no other, so nobody can put a
version of theirs in its place: not who holds the web server, and not the network
between. The feed is signed for 30 days, so nobody can hold a computer at an old
version without it being noticed.

Keep the key as you would the key to your house. `dukovo key copy` writes a copy, locked
with a password, and `dukovo key password` locks the key itself, if other people use your
account or your disk is not encrypted. [Publishing](../../handbook/src/publishing-an-app.md) says what to do
when it is lost.

## AI clients and scripts

An AI client that a person runs can use your app's commands, and the system stands
between. It does this without code of yours:

- The person gives each client leave for your app, once, on a card.
- A command that only changes what a window shows runs. Any other shows a card that says
  in your words what will happen, until the person says that it need not ask again.
- What you mark `destructive` or `confirm` asks each time.
- A client is never given a `Secret` and can give none: it is told to have the person type it.
  It is given what is `sensitive` only after a yes, and it cannot answer a card.
- What a client began carries its name through every task, so your app cannot be led into
  sending data for it. That is why [the network guide](network.md) calls `outbound`.

What is left to you is to say truly what a command does. [For AI
clients](../../handbook/src/dukui-ai-clients.md) shows how.

## What is left to you

The sandbox keeps your app from the rest of the computer. It does not keep a stranger's
file from your app. So:

- **Rust, without `unsafe`.** A new project has `#![forbid(unsafe_code)]`. Leave it there.
- **Take what comes from outside as wrong until it is read.** A file, an answer of a
  server, a link: read it into a type, with a limit on its size, and show an error in
  words when it does not fit.
- **Text of others is data.** `Text::data` shows a name as it is, with no way for it to
  change the sentence around it.
- **No secrets in the bundle.** Whoever has your app can read all that is in it, so a
  server's key in it is public.
- **Nothing of the person's in a log or on a server** that they did not send there.
- **Few crates.** Each is code of somebody else's, in your app, with all that it may do.

## If you find a hole

In your app: publish a fixed version and [withdraw](../../handbook/src/publishing-an-app.md)
the bad one, with the reason. `--harmful` stops it at once where it is installed. In
DukUI, the SDK or the system: report it in private, as
[the security page](https://github.com/dukovo-os/dukovo/blob/main/SECURITY.md) says.
