<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0638. A network space gives containers addresses and ports of their own on the machine's sockets

- Status: Accepted; amended by [1311](1311-a-box-gives-an-ai-client-in-a-terminal-the-folders-the-person-picked.md)
- Date: 2026-12-04

## Context

A container's programs had the person's own network, as every program of
the person has: the machine's cards, addresses and routes, and one table
of ports for the whole machine. Two containers could not both listen on
port 80, a container's `lo` was the machine's, a container could not be
given an address that another could reach it by, and Hull (ADR 0635)
refused a `network` namespace, which asks for a network of the
container's own, because there was none to give. A Linux program's
`/proc/self/ns/net` showed the machine's id for every process (ADR 0634),
`unshare(CLONE_NEWNET)` was refused, and linuxd's netlink sockets (ADR
0621) listed the machine's interfaces to every program.

Podman gives a container a network of its own, with an address on a
bridge it shares with the containers beside it, ports it publishes to the
host, and the host reachable at a gateway address. Rootless, it does so
by copying each byte through a user program, pasta, between the
container's sockets and the host's. Dukovo's sockets are the kernel's own
(ADR 0183), so a container's network can be a kernel object whose sockets
are the machine's own, with nothing to copy.

## Decision

- **A network space** is a kernel object of kind 31
  (radix-network-space(2), interface 0x003a, version 1). It has a
  loopback of its own, `lo` with 127.0.0.1/8 and ::1, in a stack of its
  own; tables of ports of its own, so that a port a socket of the space
  holds is free to every other space and to the machine; at most one
  place on a segment; the ports it publishes; and four settings. A
  program finds it in its `SLOT_NETWORK` (radix-startup(2)), and a
  process's space is in its record, so that `fork` copies it and a
  socket made through the capability is made in it. A socket method on
  another space's capability is `wrong_kind`.
- **Making one.** `make_space` (radix-network(2), method 11, version 8)
  makes a space from a network capability and gives back a capability
  with every right. The space keeps as its `Authority` what that
  capability and the caller's other network capabilities allow together:
  the rights of all of them, and the ports of the first with the receive
  right. That is what its sockets and published ports may use of the
  machine. A person's session holds the send right and the receive right
  (from port 1024) in two capabilities, and a container of theirs both
  connects out and publishes. Its `lo` is up. `unshare(CLONE_NEWNET)` and
  `clone` with it (ADR 0639) make one below the caller's, with what the
  caller's network capabilities allow (in a space, its space's), its `lo`
  down as Linux's is, and on no segment, at most 32 one below another. A
  space keeps its depth as a number and holds none of those above it, so
  the end of a process frees no chain of them. A process `join`s a space
  (radix-process(2), version 16) with the read right; its `SLOT_NETWORK`
  then holds a capability to it and its other network slots are empty, so
  that it holds no network capability of the machine's.
- **A segment** is a small network of a person's own, found by that
  person and a name of 1 to 15 letters, digits, `.`, `-` and `_`
  (`open_segment`, radix-network(2), method 12). Another person's segment
  of the same name is not the same one, and no process of another person
  reaches the address of a member. A new segment has 10.88.0.0/16 and
  fd00:88::/64 unless it is given prefixes, its gateway is the first host
  of each, and it holds at most 1024 members. It goes with its last member
  and its last capability. A space takes its place on one with
  `join_segment` (`exists` for a second place, `occupied` for an address
  that is taken or is the gateway's, `no_room` for none free or 1024
  members, `invalid_argument` for an address that is not a host of the
  prefix) and leaves it with `leave_segment`. The members of a segment
  reach one another through it directly, and never through the machine's
  cards or its firewall.
- **Routing.** Where a socket's packet goes is one of four ways, from the
  address it is sent to: `Loopback` for 127.0.0.0/8, ::1 and the space's
  own addresses, through the space's `lo` if it is up; `Segment` for
  another member's address in the segment's prefix; `Gateway` for the
  gateway's address; and `Outside` for the rest. A space has no multicast
  and no broadcast, and a space with no place on a segment has only its
  loopback: any other address is `unreachable`. A socket binds and
  listens on `lo` whether it is up or down, as on Linux; nothing is sent
  through it until it is up.
- **Outside.** A socket that connects or sends outside the segment is made
  on the machine's stack that routes to the address, with a port from the
  machine's tables taken through the space's `Authority`, exactly as a
  socket of the person's own: the machine's address, routes, firewall
  rules and connections carry it. Its `getsockname` shows the space's
  address and the port of the space's own table. Nothing is copied, no
  helper runs and no address is translated: the bytes go through the one
  connection, where rootless Podman's pasta copies each through a user
  program.
- **The gateway** is the machine. Port 53, TCP and UDP, goes to the
  machine's resolver at 127.0.0.53; any other port goes to the machine's
  own address, the first card's. A service bound to every address or to
  the card answers, and one bound to 127.0.0.1 alone does not (a Linux
  program's `connect` is ECONNREFUSED). Podman 5.3 and later point
  `host.containers.internal` at an address pasta maps to the host's own,
  and a service bound to the host's loopback alone is opt-in there too.
  A space made without the local right reaches port 53 there and nothing
  else of the machine's (ADR 1311).
- **Publishing.** `publish` (radix-network-space(2)) has the machine's
  interfaces, `lo` included, take what comes to a port of the machine,
  TCP or UDP, and give it to a port of a socket of the space, which sees
  the real client's address and has the space's address and the
  container port as its own. A publish made before the socket listens
  takes effect when it does. A UDP socket's answer to a program of the
  machine, which it sees at 127.0.0.1, goes back out of the machine's
  `lo` the datagram came in on, as Linux's connection tracking sends it
  back: what it sends to a loopback address and port is one if a
  datagram came from there to the published port, among the last 256
  senders of that kind the port remembers. Anything else sent to a
  loopback address stays on the space's own `lo`, so that a published
  port opens no other of the machine's loopback services to the space.
  The space needs the receive right for the host port in its `Authority`
  (`missing_rights`: a port below the person's range is refused as it is
  for the person's own sockets) and nothing more: the machine reaches
  the port at once, and other machines as a firewall rule allows, as for
  any socket of a person's (ADR 0334), unless the `Authority` has the
  inbound right as well. A person who publishes a port for other
  machines runs `elevate firewall allow tcp PORT`. A space publishes 64
  ports, 8 for one container port (`no_room`). It may publish on one
  address, or on every address of one version of IP: each address of the
  machine's has the port for itself, for one space or for several. A
  port that is taken, or published already, on an address asked for is
  `occupied`; `unpublish` takes the address too, and of one that is not
  published is `not_found`.
- **The four settings** are the files of `/proc/sys/net/ipv4` a container
  has: `ip_forward`, `ping_group_range`, `ip_unprivileged_port_start` and
  `ip_local_port_range`, read and written with `setting`. Raw sockets stay
  refused in a space, as for the person on the machine.
- **Links and addresses.** `links` lists `lo` and, with a place on a
  segment, `eth0`, which the segment gives its addresses. `set_link`
  brings `lo` up or down and `address` adds or takes away an address of
  `lo` (at most four); both are `not_supported` for `eth0`.
- **The Linux table.** A program's `/proc/self/ns/net` and the links of
  the other processes of its user show the space's id (`info`); the
  `network_space` call of radix-linux-call(2) (version 3) puts the space of
  the calling process in linuxd's slot, with the control right if the
  process has CAP_NET_ADMIN over the user map that owns the space, which a
  map it made and entered since is not. The same holds wherever a process
  in a user map is given its space: by `namespace_of`, and in the network
  slot that `unshare`, `clone` and `setns` fill, which a Dukovo program it
  execs keeps. linuxd answers a program's
  netlink socket from its space (RTM_GETLINK, RTM_GETADDR, RTM_GETROUTE,
  and RTM_NEWADDR, RTM_DELADDR and RTM_NEWLINK with IFF_UP on `lo`),
  answers the interface ioctls from the same links (busybox does `ip link
  set lo up` with SIOCSIFFLAGS, not with netlink), and serves its settings
  as the files of `/proc/sys/net/ipv4`; the kernel
  writes `/processes/<n>/net` for the space process `n` is in
  (radix-proc(5)); and a segment's capability is no space's, so every
  method of the space fails on it with `wrong_kind`.
- **Nothing else reaches a segment.** A program on the machine that wants
  a container's address makes a space of its own on the segment
  (`make_space`, then `join_segment`), as `hull network` and the tests do.
- **Hull** gives a container a network space when `linux.namespaces` names
  a `network` namespace without a path (ADR 0635). The annotation
  `org.dukovo.hull.network` names its segment (`default` if left out) and
  `org.dukovo.hull.ports` lists the ports to publish, `HOST:CONTAINER`
  with `/tcp` or `/udp`. The `linux.sysctl` keys of the four settings are
  set in the space. A `network` namespace with a path
  (`/proc/PID/ns/net`, ADR 0639) joins that process's space, and the
  container cannot change it. One left out is the person's own network,
  as before. `hull network` (hull(1)) makes networks, which are segments
  with prefixes, connects and disconnects a running container, and
  publishes and unpublishes its ports; `hull state` shows the container's
  address.

## Consequences

- Each container has its own loopback and ports, an address on a segment,
  and the machine at its gateway: two containers on `default` listen on
  port 80 each and reach one another by address, and `ip addr` in a
  container shows `lo` and `eth0`. The default segment has the addresses
  of Podman's default network, and its gateway is the first host, as
  there.
- A container's connection to a machine on the network is one TCP
  connection, with no copy between two sockets. The bench rows
  `ct_tcp_segment` and `ct_tcp_carried` time it against Linux's veth pair
  and pasta's path, `Gate::Yet` until a later PR gates them.
- A container on a segment is reached from the machine through a port it
  publishes, at 127.0.0.1 or the card's address, or by a program that
  makes a space of its own on the segment. The firewall's rules decide
  what other machines reach (ADR 0334).
- Every port is rebuilt once with the new interfaces: network version 8,
  process version 16 and directory version 18 (with ADR 0639),
  linux_call version 3, resource_domain version 5, user_map version 2
  (ADR 0639) and the new network_space version 1. The kernel has 32
  object kinds.
- Another person's processes cannot open a person's segment by name: they
  get a segment of their own of that name, and cannot reach its members.
- The boot case `containers-network` runs two containers on `default`
  (TCP and UDP, each its own `getsockname`, the same port in each, their
  own loopbacks), a server on the machine as the peer a container's
  connection has, the gateway's resolver and card address, a published
  port reached from outside QEMU and from the machine, another person's
  refusal, a nested `unshare --net`, and `/proc/net/tcp`; the lab test
  `containers/network` runs the same on QEMU. The host tests cover routing
  and address choice, the tables of ports per space, and linuxd's netlink
  per space.
- **Not yet:** a container on more than one segment; firewall rules between
  the containers of a segment; a change to a space's links beyond `lo`'s
  addresses and state (netlink's RTM_SETLINK, and NLM_F_REPLACE); and a
  process with CAP_NET_ADMIN that is not the root of its user map writing a
  setting, which Linux lets it do (`/proc/sys/net` files are 0644,
  root's).
