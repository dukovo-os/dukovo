<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1070. The network's state is a system value, and connections that should last reconnect with one backoff

- Status: Accepted; built in part: `system::network()`, streams, `.reconnect(..)` and `Backoff` (Phase 23a, 5b); DukUI's own fetch of pictures and media comes in Phases 26 and 27
- Date: 2026-12-22

## Context

An app that talks to a server meets three things that are not its own
logic: the network goes and comes, the server drops the connection, and
the person moves to a phone's hotspot that costs by the megabyte. Each app
that handles them alone polls for the network, or tries again at once and
forever, which a server that just came back sees as an attack.

## Decision

- **`system::network()` says how far the network reaches**: `Offline`,
  `Local`, `CaptivePortal` or `Online`, and whether the person pays for
  it. A view that reads it is built again when it changes, and a model
  hears `SystemEvent::Network`, so "send when the network comes back"
  needs no timer. The network service tells it
  ([1174](1174-netd-tells-every-app-whether-the-machine-has-a-network-in-one-file.md)).
- **It says nothing of which network.** So it needs no permission.
- **Where nothing tells the state, the machine counts as online**, so an
  app tries and finds out, rather than waiting for word that never comes.
- **A stream is a subscription.** `stream(key, factory)` runs for as long
  as the state asks for the key, and its items are commands. A new key is
  a new connection, and one that nobody asks for ends.
- **It is the app's own work, over what a client may have left.** Its
  chain meets the marks of the component or model that asked for it and of
  the models and parts its subscriptions read, each time it connects, so an
  address a client put there is asked about before anything is sent to it.
- **It is read no faster than the app takes its items**: 64 wait at most,
  so a peer that sends too fast is held back by its connection.
- **`.reconnect(Backoff::standard(), make)` has it come back.** The waits
  are about 1, 2, 4 and up to 60 seconds, each changed by up to a fifth at
  random. A connection that lasted 30 seconds starts the waits anew. With
  no network at all it waits for one with no timer, and once the machine
  reaches the internet again it tries at once. `Connection` tells a view
  which of these it is.
- **`Backoff` is a value.** A model that sends by itself, such as an
  outbox, steps the same one, and the waits are no harder to test.
- **`service(client, make)` is the same for the system's services**, whose
  own client reconnects.

## Consequences

- A thousand apps whose server restarts call back over a minute, not in
  one second.
- An app's test sets the network and drives the stream by hand
  (`app.set_network(..)`, `app.stream(key)`), with no socket.
- `constrained()` and `proxy_for(..)` answer that there is none until the
  system has such settings, and nothing tells of a captive portal yet.

## Alternatives

- **An HTTP client in DukUI.** Networking is the platform library's; DukUI
  gives what a view needs before that exists.
- **A callback for the network's state.** A view would keep a copy of it,
  and one that forgot would show the old one.
- **Trying again at a fixed interval.** It is either too often for a
  server that is down for an hour, or too slow for one that is back in a
  second.
