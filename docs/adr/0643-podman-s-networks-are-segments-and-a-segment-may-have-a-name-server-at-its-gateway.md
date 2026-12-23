<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0643. Podman's networks are segments, and a segment may have a name server at its gateway

- Status: Accepted
- Date: 2026-12-05

## Context

A container's network is a network space on a segment (ADR 0638), and
Hull makes both for a container whose file asks for them. Podman has
networks of its own: `podman network create` makes one, a container joins
one with `--network`, and containers on a network find each other by name.
On Linux, Podman asks a helper program for each of those things, netavark,
by a command line and JSON on its standard input and output, and netavark
starts aardvark-dns, which answers the containers' questions at the
bridge's gateway address from files netavark writes.

On a segment, the gateway's port 53 goes to the machine's resolver at
127.0.0.53 (ADR 0638), which knows nothing of containers' names. A program
on the machine may make a space on a segment and join it, but a segment's
gateway has no program that answers for it.

Podman 6.2.1 takes the helper's name and folder from its settings, so a
program with netavark's command line and protocol can take its place.

## Decision

- **`hull-network` is netavark's command line**, a program of the systools
  bundle that Podman runs by its own name from `/system/commands` (the
  bundle's `containers.conf` names that folder, ADR 0641):

  ```
  hull-network [--config DIR] [--rootless[=BOOL]] [--aardvark-binary PATH]
               [--plugin-directory DIR]... COMMAND
    create     (stdin: the network to make, stdout: the network, complete)
    setup      NETNS   (stdin: the options, stdout: each network's status)
    teardown   NETNS   (stdin: the options)
    update     NETWORK --network-dns-servers LIST
    --version
  ```

  The JSON is the one Podman's netavark backend reads and writes, taken
  from netavark 2.1.0's documentation and types and from Podman's side of
  the protocol, with no netavark code copied. A failure is `{"error":
  "TEXT"}` on the standard output and exit status 1, which Podman shows
  after `netavark:`.
- **A Podman network is a segment**, named by the network's interface
  name. `create` takes the `bridge` driver and refuses macvlan, ipvlan,
  other plugins, an `internal` network, bridge options (`mtu`, `vlan`,
  `mode`, `isolate`), the `dhcp` and `none` address assignments, and more
  than one subnet of a family, each with its reason. It names the network
  `podman1`, `podman2` and on, the first not in use, or takes the name it
  is given if a segment may have it (1 to 15 letters, digits, `.`, `-` and
  `_`); takes subnets from Podman's pools that no other network uses; gives
  the gateway as the first host; and makes an IPv6 prefix, a random /64 in
  `fd00::/8`, when asked.
- **`setup` puts a container on its network**: it opens the container's
  space through `/proc/PID/ns/net`, as Hull's `network join` does; opens
  the person's segment or makes it with the network's prefixes; joins it at
  the addresses Podman's address assignment gave; publishes each port of
  `port_mappings`, one publication for each port of a range and each
  protocol; with DNS on, writes the container's line in the network's name
  server file and tells `hull-dns` to read it, or starts it; and writes
  the status Podman reads, with a hardware address made from the IPv4
  address (`0a:58` and its four bytes) since a space has no link layer.
  A step that fails takes back the ones before it, the last first. Where
  every network inside the machine is internal it publishes nothing and says
  so on the standard error, as an internal network has no way in; the
  container runs, as with netavark, and has its ports from when it is
  connected to a network that is not internal until it leaves the last such
  one. It refuses, on a network with DNS, a DNS server inside one of the
  container's own networks, which the name server, asking from the
  machine's network, would not reach. A space
  publishes at most 64 ports (ADR 0638) and each port of a range counts.
  A container on two networks is refused, since a space has one place on a
  segment, with a reason that says so.
- **`teardown` takes away only what `setup` made**: it unpublishes and
  leaves only if the place it finds is on the planned segment at an address
  Podman gave, so that a process number that was reused is left alone.
  A space that is gone is no failure, and the container's names are
  removed in any case. `update` rewrites the servers that a network's name
  server asks about names it does not hold.
- **`hull-dns` is aardvark-dns's files and answers.** For each network that
  has a container, in the folder `aardvark-dns` of Podman's network run
  folder, a file in aardvark-dns's format: the gateways and the servers on
  the first line, then a line for each container with its ID, addresses,
  name and aliases. `hull-network` writes a file whole under a lock and
  renames it. `hull-dns` is a program of the person, one for each folder,
  which a lock on its pid file keeps to one. For each network it makes a
  network space of its own, takes the name server's place on the network's
  segment, and answers on port 53 of the gateway's addresses over UDP and
  TCP: the A and AAAA records of a container's name and aliases, with
  or without `.dns.podman`, with a time to live of 60; PTR for a container's
  address; NXDOMAIN for a name under `.dns.podman` that the client's
  networks do not hold, and for every name they do not hold where all of
  them are internal, as relaying would be a way out (aardvark-dns's rule: a
  client that is on another network too has that one's way out, whichever
  name server it asks); and every other question relayed (at most 64
  waiting, 16 from one address), with its number and in the
  protocol it came in, to the servers of the container or of its networks
  that are not internal, or to the machine's resolver, through a socket of
  the program's own and never through the space that serves. A UDP answer is
  cut at 512 bytes unless the client says more, and marked truncated. SIGHUP reads
  the files again after `hull-network` has made a request file, and the
  program tells the request's maker that it did, or why it could not
  serve the network; a program that finds no container ends.
- **A segment may have a name server**: `serve_names` (radix-network-space(2),
  `network_space` version 2, method 13) gives a space the segment's name
  server place. The space takes the gateway's two addresses as its own on
  the segment, and what another member sends to the gateway's port 53, a
  UDP datagram or a TCP connection, comes to its sockets bound to that
  port, and their answers come from the gateway's address. Any other port
  of the gateway still goes to the machine, and a name server holds no
  other port there. A segment has one name server at most; when the space
  leaves the segment or is gone, port 53 goes to the machine's resolver
  again. It fails with `exists` if the space has a place, `occupied` if the
  segment has a name server and `wrong_kind` if the capability is a space's,
  and needs the control right on both and a space whose owner is the
  segment's. The name server's route to the gateway's addresses is its own
  loopback, so it never carries to itself.

## Consequences

- A container on a network made by `podman network create` finds the
  others by name and alias, with no copy through a user program; a container
  on another network, or on none, does not find them, and its questions go
  to the machine's resolver as before. A network is the person's own, as
  every segment is (ADR 0638).
- Podman keeps the networks' own files and its address assignment, and
  Hull's `networks` folder is not used for them: `hull network list` lists
  the networks `hull network create` made, and not Podman's.
- A segment's gateway carries port 53 to the machine's resolver unless a
  program has taken the name server's place, so a segment with no name
  server is as it was.
- The kernel's rule for the gateway is a function of the port and of
  whether the segment has a name server, which the host tests of
  `radix_net` run; `containers-network` has a program of the machine serve a
  segment's names and checks a member's question, and then the machine's
  resolver answering again once the program ends. `containers-podman`
  checks names and aliases between containers, and a container on the
  default network that cannot find them. hull-network and hull-dns have host
  tests of each JSON shape, create's choices and refusals, the order in
  which a failed setup is taken back, the answers and the relay.
- **Not yet:** macvlan and ipvlan networks, internal networks, a
  container on two networks, and a container on a network with an IPv4
  subnet only that has no IPv6 address (it gets one, which Podman does
  not show); each has its row in `docs/deferred.md`. The kernel does not
  tell a live segment's prefixes, so the error for a network that is up
  with other subnets than Podman holds names Podman's only.
