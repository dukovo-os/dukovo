<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0943. A network space has places on several segments

- Status: Accepted
- Date: 2026-12-07

## Context

A network space (ADR 0638) had one place on one segment, so a container
had one `eth0`, one address and one gateway. Hull refused `network
connect` for a container that was on a network already, `join_segment` of
a space with a place failed with `exists`, and `hull-network` refused
`internal`, static routes, the bridge options `mtu`, `vlan`, `isolate`
and `mode`, and a network that is not the container's only one. A
container's name server (ADR 0643) answered every container of a network
whatever network the asker was on. A container's `/proc/net/dev` was zeros
and `podman stats` showed "0B / 0B" for the network.

Podman 5 and 6 with netavark and aardvark-dns give a container `eth0`,
`eth1` and on, one for each network, in the order they were joined, each
with its addresses and a default route with a metric (100 for every
bridge network and 99 for a macvlan or ipvlan one, whatever the
container's other networks are, or `-o metric=N`); `podman network
connect` and `disconnect` change them while it runs; `--internal` gives a
network no default route and no way out; and `podman network create
--route` adds static routes.
aardvark-dns answers a name with the addresses its container has on the
networks the asker shares with it, so a container on network `a` alone
does not resolve one on `b` alone.

## Decision

- **A space has up to eight places** (`PLACES_MAX`), `eth0` to `eth7` or
  the names the caller gives (1 to 15 bytes, no `/`, white space or NUL,
  not `lo`, unique in the space). Each place has its segment, a v4 and a v6
  address, the metric of its default route (or none), up to 16 static
  routes (`ROUTES_MAX`) and a link number: `lo` is 1, and each new place
  takes one more than the highest the space has used, as Linux numbers new
  links, and a number is not given again.
  radix-network-space(2) version 3 has `join_place`, `leave_place`,
  `set_routes` and `places` (methods 14 to 17); `join_segment` and
  `leave_segment` keep working as the one-place forms (`join_segment`
  takes the name `eth` and the lowest free number, with the metric 100
  plus that number; `leave_segment` takes every place away). `places`
  writes a record for each place, then the static routes of them all.
- **Routing picks the place** (`radix_net::subnet::route`, made to take a
  list), as Linux picks the interface:
  1. a loopback address or one of the space's own: the space's `lo`;
  2. an address of a place's prefix: that place, its gateway if the
     address is the gateway's (the longest prefix wins if two hold it, then
     the lower metric, then the place first in the list);
  3. otherwise the longest prefix among the static routes and the default
     routes of places whose segment has a way out, then the lowest metric,
     a default route before a static one of the same, then the first
     place;
  4. otherwise ENETUNREACH.
  The packet's source address is the chosen place's. A place with no
  address of the destination's version is passed over. The place that
  serves names (`serves_names`) is never chosen for a route.
- **A static route on a segment inside the machine goes through the
  segment's gateway**, as the segment has no link layer that could send to
  another member: a route through any other next hop is invalid_argument,
  and `hull-network` names the limit. On a LAN segment (ADR 0944) the next
  hop is any host of the prefix.
- **An internal segment** (`SegmentFlags.internal` of `make_segment`,
  radix-network(2) version 9) has no way out: no default or static route
  goes through it, and its gateway answers port 53 for the segment's name
  server and nothing else. Its members reach one another and the name
  server; they do not reach the machine or beyond.
- **A segment has an MTU.** On a segment inside the machine it is 1,500 by
  default, or 1,280 to 65,520 as `make_segment` is given; each place's link
  reports it.
- **The kernel lists what Linux lists.** `/proc/net/route` and
  `ipv6_route` (`net/proc.rs`) have a line for each place's prefix,
  default route and static route, with their metrics, and linuxd's
  netlink dumps (`RTM_GETROUTE`, `RTM_GETLINK`, `RTM_GETADDR`) list every
  place, so `ip route` and `ip addr` show what they show on Linux.
- **A place counts its link's traffic.** Each place has the counters
  `/proc/net/dev` shows: bytes, packets, errors and drops, received and
  sent (`SpacePlace`'s fields; linuxd's `/proc/net/dev` and
  `/sys/class/net/NAME/statistics/*`; `hull events --stats`'
  `network_interfaces`, which `podman stats` reads). A place on a segment
  inside the machine has no stack of its own, so the space's sockets count
  what they send and receive through it, each packet with its IP and
  transport headers estimated, not read from a frame; a place on a LAN
  segment counts its port's frames. `lo` counts too.
- **Hull and Podman.** The keeper's `connect` joins one more place, with
  the next free `ethN` unless netavark's `interface_name` says, and
  `disconnect` leaves it. `hull-network` takes `internal`, the network's
  static routes (`--route`), the options `mtu`, `metric` (by default
  netavark's 100 for a bridge network and 99 for a LAN one),
  `no_default_route`, `isolate` (no effect: segments are always apart) and
  `mode` `bridge`, and refuses the bridge option `vlan` with "use a
  macvlan network on a VLAN interface"; `setup` takes
  every network of the request in `interface_name` order, and teardown
  takes each. Published ports are the space's, not a place's: `setup`
  publishes them with the space's first place on a segment inside the
  machine, and teardown takes them back with its last, so a network that
  Podman connects or disconnects beside one leaves them as they are, as
  netavark leaves the ports of the other networks. Podman's reload of
  rootlessport after a connect or disconnect has nothing to do on Dukovo,
  where no such process forwards a person's ports.
- **hull-dns answers by shared networks.** It keeps a map from each
  container's address to its networks, answers a question with the
  target's addresses on the networks it shares with the asker (found by
  the question's source address), and answers NXDOMAIN when they share
  none; PTR the same. A segment's name server may be a space with several
  places, and serves at most four segments of its own (`NAME_SERVER_PLACES_MAX`)
  because each puts the gateway's two addresses on its `lo`, whose stack
  holds 16.

## Linux, and where Dukovo differs

Dukovo matches netavark's naming and order of interfaces, its default
route metrics, static routes, `--internal`'s lack of a default
route, `network connect` and `disconnect` of a running container, the
route choice by longest prefix and then lowest metric, and aardvark-dns's
answers by shared networks. It differs in these ways:

- **One space, several places, not several spaces.** A container with two
  networks is one network space with `eth0` and `eth1`, as on Linux, but
  no veth pair carries the traffic: a place is a member of a segment's
  stack, and what leaves the segment goes out through the machine's stacks.
- **An internal segment's gateway answers port 53 only.** On Linux the
  host's address on the network's bridge stays reachable from an internal
  network. Here nothing of the machine is.
- **The place's addresses are not on the container's `lo`.** A socket
  bound to 127.0.0.1 cannot reach the container's own place address, which
  it can on Linux, where an interface's addresses are local to the whole
  namespace.
- **A space has up to 8 places, 16 static routes for each, and serves at
  most 4 segments as their name server**; Linux has no such limits.
- **Static routes on a segment inside the machine need the gateway as the
  next hop.**
- **`isolate` changes nothing** and `mode` is `bridge` only (netavark
  refuses others), and the bridge option `vlan` is refused.
- **Counters are estimates on a segment inside the machine.** They come
  from the space's sockets, with the IP and transport header bytes
  estimated by size, not read from frames, so they differ from a Linux
  veth pair's. A place on a LAN segment counts its port's frames.
- **A loopback segment's MTU is 1,500 by default**, as an Ethernet's, and
  1,280 to 65,520 if given.

## Consequences

- `podman run --network a,b`, `podman network connect` and `disconnect`
  while the container runs, `--internal`, `-o mtu`, `-o metric`,
  `--route` and Compose's several `networks:` for a service work;
  `ip route`, `ip addr` and `/proc/net/dev` show each place.
- A space's `places` lock comes before a segment's `members` lock, as
  before; routing copies what it needs under `places` and lets go before
  it touches a stack, and no allocation is made under `members`.
- The boot case `containers-network` has steps for two networks, routes,
  DNS by networks, connect and disconnect, internal networks, the MTU, the
  refusals and the counters. Host tests cover every routing rule.
- Every port is rebuilt once with network version 9, network_space
  version 3 and resource_domain version 6 (ADRs 0940 to 0942).
- The row for a container on several networks is closed, and most of the
  row for Podman's networks, which keeps the `none` address assignment,
  more than one subnet of a family, and the bridge option `vlan`.
