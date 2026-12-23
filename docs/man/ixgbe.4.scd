ixgbe(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

ixgbe - Intel's 82599, X540, X550, X552, X553 and E610 Ethernet

# DESCRIPTION

Intel's 82599 (SFP+ and KX4), X540 and X550 (10GBASE-T) controllers,
with advanced descriptors. The link of the X540 and X550 is the NVM's,
and their PHYs negotiate it by themselves. On those two the card is reset
with the semaphore of the PHY the firmware shares held, as Intel's
datasheets say.

# X552 AND X553

These are the 10 gigabit ports inside Xeon D (X552) and Atom C3000 (X553)
processors. The device ID says what the board wires a port to, and the
driver sets up each kind after the reset:

- a KR or KX4 backplane, negotiated at 10 or 1 Gb/s, or 1 Gb/s alone;
- an SFP+ cage, driven by the processor itself or through the board's
  CS4227 or CS4223 retimer;
- an X557 10GBASE-T PHY. On an X552 the driver follows the speed of the
  copper, looking once a second, and links at 10 or 1 Gb/s;
- a 1 Gb/s PHY, by SGMII or through the firmware.

The X557 is left as its firmware starts it: the driver does not reset it,
choose what it advertises or watch its temperature. The XFI and QSFP ports
(8086:15b0, 15ca and 15cc) are not taken, as no known board has them. None
of these ports has been tried on hardware yet.

# E610

The E610's firmware runs its PHY, its link and its module. The driver has
it bring the link up with the settings of its NVM, then asks it once a
second what the link is and which module is in, and reads the module's
memory through it. So a change of the link is seen within about a second.
The driver does not choose what a port advertises, and cannot blink the
port's lights. It has not been tried on hardware yet.

# SFP+ MODULES

An 82599 with cages takes every SFP and SFP+ module and direct-attach
cable, whoever made it. At the start, and about a second after one is put
in, the driver reads what the module is, runs the sequence the card's NVM
has for that kind, turns the laser on and sets the link to 10 Gb/s, or to
1 Gb/s for a 1 gigabit module. A module or cable of both speeds is tried
at 10 Gb/s and then at 1 Gb/s while the link is down: when the signal
changes, and every ten seconds. The log says what was found once:

```
Net: net0: a 10GBASE-SR module from Example Optics, part EX-85-03 in its cage
```

An X552 or X553 takes the same modules except 1000BASE-T ones, which it
cannot drive, and has no sequences or laser control: the driver tells the
module, the internal PHY and the retimer the speed.

If something could not be done, such as when the NVM has no sequence for
the kind, the same line ends with it, and the link is set all the same.
*network*(8)'s _optics_ shows the module's memory, with what it measures.

The kernel finds the card on the PCI bus as it starts, resets it and
gives it an interface, *net0*, *net1*... in the order the cards were
found, which *netd*(8) sets up by DHCP or as its settings say, and *ip*(8)
shows. Its frames are copied through slots of 2048 bytes in memory the
card alone may reach behind the IOMMU (ADR 0197). The kernel log names the
card as it starts:

```
Net: net0 is an Intel X550-T2 network card at 0000:04:00.0, MAC a0:36:9f:00:00:01, 4095 receive and 511 transmit slots, MSI-X, 8 receive queues
```

The card has a receive queue with an interrupt of its own for each CPU,
up to eight (ADR 0675): the slots are those of all of them, here on a
machine with eight CPUs or more. It makes and checks the checksums of TCP
and UDP and cuts large TCP packets into frames (ADR 0674). *network*(8)
shows its queues, its counts and its settings.

A card the kernel cannot give an interrupt is polled: every millisecond
while frames move, every 10 ms when quiet. A card that stops with an
error is left stopped, and the log says so.

# SEE ALSO

*i40e*(4), *igb*(4), *e1000*(4), *ip*(8), *netd*(8), *network*(8)
