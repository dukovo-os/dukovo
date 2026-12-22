ixgbe(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

ixgbe - Intel's 82599, X540 and X550 10 gigabit Ethernet cards

# DESCRIPTION

Intel's 82599 (SFP+ and KX4), X540 and X550 (10GBASE-T) controllers,
with advanced descriptors. The link of the X540 and X550 is the NVM's,
and their PHYs negotiate it by themselves. On those two the card is reset
with the semaphore of the PHY the firmware shares held, as Intel's
datasheets say.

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

If something could not be done, such as when the NVM has no sequence for
the kind, the same line ends with it, and the link is set all the same.
*network*(8)'s _optics_ shows the module's memory, with what it measures.

The kernel finds the card on the PCI bus as it starts, resets it and
gives it an interface, *net0*, *net1*... in the order the cards were
found, which *netd*(8) sets up by DHCP or as its settings say, and *ip*(8)
shows. Its frames are copied through slots of 2048 bytes in memory the
card alone may reach behind the IOMMU, one queue each way, with no
offloads (ADR 0197). The kernel log names the card as it starts:

```
Net: net0 is an Intel X550-T2 network card at 0000:04:00.0, MAC a0:36:9f:00:00:01, 255 receive and 255 transmit slots, MSI vector 0x31
```

A card the kernel cannot give an interrupt is polled: every millisecond
while frames move, every 10 ms when quiet. A card that stops with an
error is left stopped, and the log says so.

# SEE ALSO

*igb*(4), *e1000*(4), *ip*(8), *netd*(8), *network*(8)
