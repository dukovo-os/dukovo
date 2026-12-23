<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0944. A container can have an address of its own on the machine's LAN

- Status: Accepted
- Date: 2026-12-07

## Context

A segment (ADR 0638) is a stack on a loopback link inside the machine:
its members reach one another and, through its gateway, the machine, and
no container has an address on the machine's own network. Podman's
`macvlan` and `ipvlan` networks give a container a link on a machine's
interface, with an address the LAN's other hosts reach it at, and
`hull-network` (ADR 0643) refused both.

The kernel's links (ADR 0333) put VLANs and bridges on other interfaces,
through hooks each interface has. The network card drivers could not
receive for more than one unicast address: the Intel drivers (`em`,
`igb`, `igc`, `ixgbe`) programmed their first address register and the
multicast table, Realtek (`realtek`, `rge`) and Broadcom one address
register, and only QEMU's virtio-net received every frame. A bridge with a
hardware port therefore heard only the frames for that card's own address
on real cards.

Linux's macvlan gives each child its own MAC address on the parent and
sorts frames by destination MAC; ipvlan gives the children the parent's
MAC and sorts by destination IP. netavark's `podman network create -d
macvlan|ipvlan -o parent=IF -o mode=M --subnet S --gateway G` makes them;
the container's default route is the LAN's gateway, `--mac-address` sets a
macvlan child's MAC, publishing with `-p` is ignored, and `--ipam-driver
dhcp` on macvlan gets each container's address from the LAN's DHCP server
through netavark's `dhcp-proxy`.

## Decision

- **A LAN segment is a segment of another kind.** `make_segment`
  (radix-network(2) version 9) takes a `SegmentOptions` with a kind
  (`loopback`, `macvlan`, `ipvlan`), a mode, flags, an MTU, a name, a
  parent interface, and the network's prefixes and routers. A macvlan
  mode is `bridge`, `private` or `vepa`; an ipvlan mode is `l2` or `l3`;
  `passthru` and `l3s` have no number, and `hull-network` refuses them by
  name. Making a LAN segment needs the control right. The parent is a
  card, a VLAN or a bridge: `lo`, a tunnel, and an interface that is a
  bridge's port are not_supported, and no device is no_device.
  `join_place`, the address checks, `hull-network` and `hull-dns` treat
  both kinds of segment alike; only the link under the place differs.
- **A member's place is a LAN port** (`net/links/lan.rs`): an Ethernet
  stack of its own, on a thread of its own, on the parent's link through the
  hooks VLANs use. A port is the space's, listed in the container's links
  and not the machine's, so it uses none of the machine's sixteen virtual
  interfaces. A parent takes up to 1,024 ports (`MEMBERS_MAX`) and the
  machine 4,096 in all.
- **Receive sorts by a demux** kept for each parent, in the parent's
  `sift` hook. macvlan: a unicast frame for a port's MAC goes to that
  port alone; broadcast and multicast go to every port that takes groups
  and to the parent. ipvlan: an IPv4 or IPv6 unicast packet goes to the
  port that has its destination address, and ARP and neighbor
  solicitations to the port that has the target (`layer2::ipvlan_target`);
  broadcast and multicast go to every `l2` port and the parent. The
  demux is a set of sorted lists, made anew with no lock held when a port
  comes and changed in place under `STATE` when one goes or has new
  addresses, so a frame is sorted with no allocation.
- **Send goes out of the parent's link**, VLAN-tagged when the parent is a
  VLAN, unless the mode delivers it inside: in macvlan `bridge` and the
  ipvlan modes, a frame for another port of the same parent, or for the
  machine's own address on the parent, is delivered directly, and a frame
  from the machine's own stack on the parent for a port is too (the new
  `divert` hook of `Hooks`). So the machine reaches its own LAN containers.
  In `private` mode a port reaches neither the others nor the machine; in
  `vepa` mode everything goes out, to the switch.
- **ipvlan `l3`** has the port send everything to the parent's MAC and
  answers its ARP inside, with no broadcast or multicast from the port but
  the neighbor resolution of its own addresses.
- **Addresses** are checked to be hosts of the segment's prefix and not
  another member's or the gateway's, nor the machine's own on the parent
  or that of an ipvlan port of another segment there, whose frames the
  port would take (`occupied`); the LAN's other machines are not known.
  A port announces its addresses as it joins: one gratuitous ARP and one
  unsolicited neighbor advertisement, so a clash shows in the LAN's
  caches and logs and an address moves to a new MAC after a container
  restart. A member's MAC is a random locally administered one, or the
  unicast one `join_place` is given; another member's MAC is `occupied`.
  IPv6 is static.
- **A macvlan segment may take its IPv4 addresses from DHCP** (the
  `dhcp` flag). A place on such a segment joins with no IPv4 address;
  until it has one it sends and takes DHCP (UDP 67 and 68) and ARP alone,
  and a socket that sends elsewhere gets ENETUNREACH. The container's
  keeper runs a DHCP client for the place (`hull/lease.rs`, over netd's
  `Client` state machine), with the place's MAC as its hardware address and
  the container's host name as option 12, and sets the lease with
  `set_place_address` (network_space method 18). It renews at T1,
  rebinds at T2, takes the address away if the lease ends, and releases it
  when the container stops. The lease's router becomes the place's gateway
  and default route, and its DNS servers go into the container's
  `resolv.conf`. Hull's start waits up to 10 s for the first lease. An
  ipvlan segment refuses `dhcp`: its ports share one MAC address, so a
  server cannot tell them apart.
- **Cards take more than one unicast address** through a method of the
  `Nic` trait (radix-nic):

  ```rust
  pub enum Receive<'a> { Own, Extra(&'a [[u8; 6]]), All }
  pub enum Filtered { Exact, Promiscuous }
  fn set_receive(&mut self, receive: Receive<'_>) -> Result<Filtered, Error>;
  ```

  `Own` is the card's own address, broadcast and the multicast it was
  given; `Extra` adds those unicast addresses; `All` takes every frame, as
  a bridge port does (`set_master` now calls `set_receive(All)`). A card
  with too few address slots for `Extra` takes every frame and answers
  `Promiscuous`, and the stack drops the frames for no one. The default
  answers `Err(Unsupported)`: making a macvlan segment on such a card is
  not_supported ("this card's driver cannot take more than one address;
  use ipvlan"), and ipvlan works on every card. The card's stack thread
  owns the `Nic`, so it calls `set_receive` when the parent's list of ports
  changes, and the log names each change ("Net: net0 takes the frames of 2
  more MAC addresses"). A port's solicited-node multicast address is added
  to the card's multicast list as the machine's own are.

  | Driver | Extra addresses |
  | --- | --- |
  | virtio-net | The control queue's MAC table; needs `CTRL_VQ` and `CTRL_RX`, without which macvlan is refused on it |
  | Intel `em` | 15, then unicast promiscuous |
  | Intel `igb` | 16, 24 or 32 by model, then unicast promiscuous |
  | Intel `igc` | 16, then unicast promiscuous |
  | Intel `ixgbe` | 128 (pool 0), then unicast promiscuous |
  | I219 family, 82579, I217, I218 | Every unicast frame for extra addresses, in place of the spare address registers |
  | Realtek `realtek`, `rge` | Every frame, as soon as there is an extra address |
  | Broadcom | Three extra address registers, then promiscuous |
- **Hull and Podman.** `hull-network create` takes the drivers `macvlan`
  and `ipvlan` with `parent` (by default the interface of the machine's
  default route, as netavark picks), `mode`, `mtu`, and either a subnet
  and gateway, which Podman's host-local assignment needs as a LAN has no
  default subnet, or the IPAM driver `dhcp` with no subnet, which a macvlan
  network given no subnet gets, as netavark chooses;
  `setup` takes a static MAC for macvlan, and publishing on these networks
  is skipped with netavark's warning text. LAN networks have no name
  server, as Podman gives DNS to bridge networks only, and `hull-network`
  sets `dns_enabled` false for them; `serve_names` on one is wrong_kind.

## Linux, and where Dukovo differs

Dukovo matches macvlan's per-child MACs and its modes `bridge`, `private`
and `vepa`, ipvlan's shared MAC, its sorting by destination address and
its modes `l2` and `l3`, netavark's options, its default route through the
LAN's gateway, `--mac-address`, and the lack of publishing. It differs in
these ways:

- **The machine reaches its macvlan containers.** On Linux the parent's
  own stack cannot reach its macvlan children without a second macvlan on
  the host. Here the parent's demux sees the machine's own frames too.
- **LAN segments are limited.** At most 1,024 ports for a parent and
  4,096 in all; an MTU of at most 1,500 (the parent's if smaller); the
  `internal` flag is refused; an interface with LAN ports cannot become a
  bridge port, and a bridge's port is not a parent.
- **ipvlan `l3` does its own ARP and is not routed through the machine.**
  On Linux the l3 mode goes through the parent's routing. Radix has no IP
  forwarding, so a port sends to the parent's MAC and answers ARP inside,
  and the machine's firewall does not see its traffic.
- **IPv6 is static**: router advertisements are not taken on a LAN port.
- **The card sets how exact the filter is.** A card takes the addresses of
  its ports exactly up to the limits in the table, and every unicast
  frame after; the I219 family and the Realtek cards take every frame for
  any extra address, and the stack drops those for no one.
- **`passthru` and ipvlan `l3s` are refused.**
- **The host's firewall does not see a LAN port's traffic**, as on Linux
  (the child is in another namespace); the LAN reaches the container
  directly.
- **Real cards are checked by the lab only.** QEMU's `e1000e`, which checks
  its receive address table, runs in the boot case; the I219, I350
  (`igb`) and Realtek paths are checked by the lab test `containers/lan`,
  which needs its own run.

## Consequences

- A container is on the machine's network with an address of its own, by
  `podman network create -d macvlan|ipvlan`, and the LAN's other hosts and
  the machine reach it; a bridge with a hardware port now hears the frames
  for other addresses on the cards listed.
- The boot case `containers-lan` has a QEMU hub joining an `e1000e` card
  and a user network, and checks macvlan bridge and private modes, a
  static MAC, ipvlan `l2` and `l3`, IPv6, the refusals, a restart's new
  MAC, and DHCP. Host tests cover the demux, `ipvlan_target` and the
  Intel address programming.
- No bench row times a LAN container yet: a macvlan network needs the
  control right, and the benchmarks' program runs as alice.
  `docs/deferred.md` has the row.
- The row for Podman's networks keeps the `none` address assignment, more
  than one subnet of a family, and the `vlan` option. Rows for router
  advertisements on a LAN port, macvlan `passthru`, ipvlan `l3s`, the
  cards whose drivers cannot filter, ipvlan `l3` through the machine's
  routing, and the LAN limits are in `docs/deferred.md`.
