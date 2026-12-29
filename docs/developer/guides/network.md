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

DukUI brings no HTTP of its own. Take the client that you like from crates.io. The
one here is [`reqwest`](https://docs.rs/reqwest):

```sh
cargo add reqwest --features json
```

Its cryptography is a library in C, which the SDK's Clang builds the first time. Make
one client for the app:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:client}}
```

The authorities it trusts are the computer's own, so an app works in a company that
has one of its own.

## A request

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:fetch}}
```

Call `outbound` before you send. It is what lets an AI client use your app without
sending a person's data where they never said: it says yes for the person, and for a
client only when the command that began it names the network in its `uses`. It also has
your tests check that those words are right.

Then run it as a [task](../../handbook/src/dukui-subscriptions.md), so that the window
goes on:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:run}}
```

`.latest("recipes")` drops the answer to an older request when a newer one is on its
way. Closing the window ends the request.

## When it fails

A server that is down is a matter of every day, so say what happened, and keep what
the person has on the screen. Never show a library's own error:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:reason}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-network.ftl:reasons}}
```

Try again by yourself only for what does no harm twice, and wait longer each time.
`Backoff::standard()` counts the waits for [a stream that connects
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
next `await`. For files of more than some hundred megabytes, write each piece to a
[`FileRef`](reference:FileRef) that you opened, in place of keeping them all in memory.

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

A test needs no network. Here a small server stands in for the real one. The app's
client goes through it as through a proxy, so the app asks for the address that it
always asks for:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:server}}

{{#include ../../../userspace/programs/sdk/examples/src/guides/network.rs:test}}
```

`app.set_network(TestNetwork::offline())` has the app hear that the network is gone.

## Troubleshooting

- **It works on your computer and not on a Dukovo.** `bundle.toml` lacks
  `network.outbound`. `dukovo run` says what was refused as it happens.
- **`outbound` answers with a refusal in a test.** The command that a client began does
  not name the network: add `uses("network.outbound")` to it.
- **"outbound was awaited outside a task".** The call was made on a thread of your own.
  Make it in `cx.spawn`.
- **`network.local` is missing from a command's `uses` in a test.** The test's server has
  an address of this computer, and the app asked for that. Go through a proxy as above.
- **The build finds no C compiler.** `reqwest`'s cryptography is written in C. `dukovo
  doctor` says what is missing for a Dukovo; for your own computer it is what
  [the `cc` crate](https://docs.rs/cc) names for your system.
