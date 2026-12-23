<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0677. Several cards are one interface, a bond

- Status: Accepted
- Date: 2026-12-22

## Context

A server has two or more network ports so that a cable, a card or a switch
can fail while it goes on, and so that it has the bandwidth of all of them.
Linux calls this a bond, and has seven modes of it; other systems call it a
team, a trunk or a LAG. Bridges and VLANs (ADR 0333) go through other
interfaces' links already.

## Decision

- **A bond is a link like a bridge**, made with `add_link`, joined with
  `set_master` and set up with `set_bond`, all with the control right. It has
  the addresses, and VLANs, bridges and LAN ports go on it. Its ports have
  none, and only cards can be ports, eight at most.
- **It has Linux's seven modes, by their names and numbers.** The usual one
  is active-backup, which works with any switch. `radix_net::bond` decides
  what goes where and holds no lock, clock or card, so that its tests run two
  bonds against one another on any machine.
- **LACP follows IEEE 802.1AX-2020**, with frames taken before they are sent:
  no port sends to one that does not take yet. One group of ports is used at
  a time. Ports to a second switch wait, and do not claim to be in sync. A
  port whose other end does not speak LACP is used alone, if no other group
  is ready, so that a machine is reached before its switch is set up. All
  three are as on Linux.
- **A bond has its first port's MAC address.** If that port leaves, it has
  another port's from then on, and says so to the network: the card that left
  may be used on the same network again. Linux keeps the address, and logs a
  warning.
- **In balance-tlb and balance-alb each port sends from an address of its
  own.** The active port has the bond's; the card whose address that is has
  the active one's in exchange. Frames of machines behind the bond, a
  container's or a bridge's, keep their address and stay on the active port.
- **balance-alb tells each machine a port's address in the ARP answers it
  gets**, as Linux does, and again when the bond's own question may have told
  it another, when its port fails, and when one is back. This is of IPv4
  alone: over IPv6 everything comes to the active port.
- **The links are looked at every 50 ms.** When the bond goes over to another
  port, every interface above it says where its addresses are, with an ARP
  request and a neighbor advertisement that nobody asked for.
- **A bond's MTU is its ports',** at most what each of their cards takes.
- **`/kernel/class/net/<bond>/bonding` and `<port>/bonding_slave` have Linux's
  files,** so that programs that read those work, and three that Linux has
  not: `failovers`, `ad_partner_system` and a port's `ad_partner_key`.

## Consequences

- A connection goes on through a failure: the bond is on another port within
  50 ms of the link going down, and TCP sends again what was lost.
- One connection has one port's bandwidth in every mode but balance-rr, whose
  packets may overtake one another. Many connections share all of it.
- A cut-through failure, where the link stays up and nothing gets through, is
  noticed with LACP alone: after 3 seconds with `fast`, else after 90.
- A bond's thread wakes 20 times a second for its ports.
- A port cannot have VLANs of its own, which Linux allows. They go on the
  bond.

## Alternatives considered

- **LACP and active-backup alone.** The others are asked for by switches that
  are set up for them already, and are little code beside LACP.
- **ARP probing** (Linux's `arp_ip_target`), to notice a dead path behind a
  link that is up. LACP does this with a switch that speaks it, and most
  that servers are plugged into do. `docs/deferred.md` has it.
- **A program that does LACP**, as `teamd` does. The machine would lose its
  network with the program.
