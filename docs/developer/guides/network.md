<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The network

An app may reach the network once `bundle.toml` asks for it. The person is not
asked at the first request: installing the app gives it, with your reason beside it,
and they can take it back in Settings.

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_app.toml:network}}
```

DukUI brings no HTTP of its own. The SDK has a client beside it, `web-client`, which
holds each server to a size and a time, asks again what may be asked again, and keeps
tokens where they belong. Name it in `Cargo.toml` by the version that your `dukui` has:

```toml
[dependencies]
web-client = "1.0.0-alpha.2"

[dev-dependencies]
web-client = { version = "1.0.0-alpha.2", features = ["testing"] }
```

Write these lines by hand: `cargo add` would look on crates.io, and what it may find
there under this name is somebody else's. Its cryptography is a library in C, which
the SDK's Clang builds the first time. Make one client for the app:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:client}}
```

The authorities it trusts are the computer's own, so an app works in a company that
has one of its own. This page has the first steps; signing in, long lists, answers
kept for later and all the limits are in
[Apps and servers](../../handbook/src/dukui-network.md).

## A request

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:fetch}}
```

Before it sends, the client asks DukUI whether it may. That is what lets an AI client
use your app without sending a person's data where they never said: the answer is yes
for the person, and for a client only when the command that began it names the network
in its `uses`. It also has your tests check that those words are right. Another client
from crates.io works too, and asks nobody: call
[`outbound`](reference:outbound) before each request then.

Then run it as a [task](../../handbook/src/dukui-subscriptions.md), so that the window
goes on:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:run}}
```

`.latest("recipes")` drops the answer to an older request when a newer one is on its
way. Closing the window ends the request.

## When it fails

A server that is down is a matter of every day, so say what happened, and keep what
the person has on the screen. `reason()` is a sentence for them, such as
"recipes.example.org takes too long to answer." Where you know more than the client,
say that:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:reason}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-network.ftl:reason}}
```

What does no harm twice, such as reading, is asked again by itself, up to four times
with longer waits. `Backoff::standard()` counts the waits for [a stream that connects
again](../../handbook/src/dukui-subscriptions.md).

## Offline, and networks that cost money

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:offline}}
```

A view that reads `system::network()` is made again when the network changes. Show
what you have from last time and say that it is old; [Keeping data](data.md) has where
to put it. On a metered network, fetch what the person asked for and leave the rest.
`Connectivity::CaptivePortal` is a hotel's network that wants a sign-in first, which
the system shows.

Do not ask it before a request, though: a request that fails is the only sure answer.

## A large file

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:download}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:run_download}}
```

The person sees how far it is and can stop it. `cx.cancel` ends an async task at its
next `await`. What came is on the disk, so the next try goes on from there.

## A server on this computer or in the house

`network.outbound` reaches the internet and the computer that the app runs on. The
other devices of the local network, such as a printer or a television, take
`network.local`, which the person is asked for when the app first wants it.

A test server on your own computer is at `10.0.2.2` from inside the test machine. That
is an address of the machine's local network, so it takes `network.local` too. If only
your test server needs it, take it out again before you publish:

```console
$ dukovo permissions add network.local --why "Reaches my test server."
$ dukovo permissions remove network.local
```

An app that others connect to asks for `network.listen` with its ports, as
[the service](../learn/service.md) does.

## In a test

A test needs no network. Recorded answers stand in for the server, and a request that
there is none for fails the test:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:test}}
```

`app.set_network(TestNetwork::offline())` has the app hear that the network is gone.

## Troubleshooting

- **It works on your computer and not on a Dukovo.** `bundle.toml` lacks
  `network.outbound`. `dukovo run` says what was refused as it happens.
- **A test says that a command leaves `network.outbound` out of its `uses`.** Add
  `uses("network.outbound")` to that command: a client that begins it is refused the
  network until then.
- **"outbound was awaited outside a task".** The request was made on a thread of your
  own. Make it in `cx.spawn`.
- **The build finds no C compiler.** The client's cryptography is written in C. `dukovo
  doctor` says what is missing for a Dukovo; for your own computer it is what
  [the `cc` crate](https://docs.rs/cc) names for your system.
