<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1174. netd tells every app whether the machine has a network, in one file

- Status: Accepted
- Date: 2026-12-22

## Context

An app needs to know whether the machine has a network, so that it can
say so and wait rather than fail
([1070](1070-the-network-s-state-is-a-system-value-and-connections-that-should-last-reconnect-with-one-backoff.md)).
netd(8) knows it: it sets the cards up and looks at them every five
seconds. What it already writes is for services, in `/system/live/netd`:
the DNS servers, the leases and which card is metered. That names the
network the machine is on, so a bundle sees the folder only if it may
connect out.

## Decision

- **netd writes `/system/live/network/state`**, one line: `offline`,
  `local` or `online`, then `metered` if the connection that carries the
  default route is.
- **`online` says that the card the default route is on is up**, `local`
  that a card that is up has an address, and `offline` neither. It is the
  card `metered` is of, and the one the kernel sends by, so the line never
  joins one card's price to another's cable. A bridge or a VLAN is up when
  a card below it is, and a tunnel when any other card is. A link-local
  IPv6 address counts for nothing, since a card gives itself one, and
  neither does a tunnel's for `local`. netd asks no server
  whether the internet answers: that would tell a third party of every
  machine that starts.
- **The folder holds that file alone, and every bundle sees it**, with or
  without the right to the network. The line says nothing that tells one
  network from another.
- **The file is replaced whole**, and only when the line changes, so a
  reader sees one state or the next, and one that watches the folder wakes
  for a change and nothing else.
- **A reader passes over words it does not know.** `portal`, for a network
  that wants the person to sign in first, and `constrained` are taken by
  readers from the start, though netd does not say them yet.

## Consequences

- A pulled cable is told within five seconds, netd's own interval.
- A router with no internet behind it counts as `online`. An app finds out
  when it connects, as it must anyway.
- Without netd there is no file, which it takes away as it ends, and an
  app takes the machine as online.
- With two cards that have a router, pulling the first one's cable makes
  the machine `local` until that card's lease ends, though the other
  works: the kernel still sends by the first (docs/deferred.md).

## Alternatives

- **A socket of netd's.** Every app would hold a connection to a service
  that has nothing else to tell it, and netd would keep a list of them.
- **The kernel's files of the interfaces.** Each app would have to learn
  which card counts, look again and again, since nothing tells of a
  change, and handle addresses it has no business with.
- **A word in the window server's protocol**, as for the power. A program
  with no window needs it as much.
