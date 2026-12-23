<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0678. A card says what it is plugged into, and shows which port it is

- Status: Accepted
- Date: 2026-12-22

## Context

A person who plugs a server into a rack asks which port of which switch each
cable goes to, which of the holes at the back is `net2`, and why a link that
was good for a year now loses frames. Switches answer the first over LLDP
(IEEE 802.1AB), a card's lights the second, and the module in an SFP+ or QSFP
cage the third: it measures its light, its temperature and its supply.

## Decision

- **The kernel keeps LLDP's frames and does not read them.** Each card has the
  newest frame of up to four neighbors, in `/kernel/class/net/<name>/lldp`.
  What is in them comes from whoever is at the other end of the cable, so a
  program without rights parses it.
- **A card hears for itself**, whether it is a bond's or a bridge's port or
  none's, and nothing passes the frames on. So the cables of a bond's ports are
  told apart, and each port says who the machine is from its own address.
- **netd(8) writes what the machine says** and hands it to the kernel with
  `announce`, which sends it every 30 seconds and when a link comes up. The
  kernel writes the frame's header itself: this right cannot send any other
  protocol, or from any other address.
- **A card's jack is apart from the card.** A driver gives the kernel two
  objects: one that sends and receives, under the stack's lock, and one for
  the lights and the module, which has a lock of its own. A module is read over
  two wires at 100 kHz, which takes tens of milliseconds, and frames go on
  meanwhile.
- **A module's memory is a file, `module`,** root's alone, read when the file
  is opened: SFF-8472's bytes or SFF-8636's, as they are. A card without a cage
  has no such file, and one without a module an empty one.
- **`blink` has the lights go on and off** twice a second for up to an hour,
  told by the card's thread and not by the card, so that it works the same on
  every card and with the link down. Then they show what they did before.
- **What a card counts itself is in `statistics`:** frames whose check
  sequence was wrong are `rx_crc_errors`, which a bad cable or connector
  makes, and those that the card had no room for are in `rx_dropped`.

## Consequences

- A machine listens from the first start on. It says who it is only where the
  setting `lldp = yes` of network(5) has it do so: a laptop's name is no
  business of every network it joins.
- The gigabit chips in a board's chipset, and Intel's 2.5 gigabit cards, do
  not blink: their lights are set in the PHY.
- Reading a module twice at once takes twice as long, as it has one pair of
  wires. Programs read it once a minute at most.
