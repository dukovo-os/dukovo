i40e(4) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

i40e - Intel's X710, XL710, XXV710 and X722 Ethernet

# DESCRIPTION

Intel's X710 (four ports of 10 Gb/s), XL710 (40 Gb/s), XXV710 (25 Gb/s) and
X710-TL (10GBASE-T) controllers, and the X722 in the chipset of Xeon Scalable
processors, on cards and on servers' boards. None of them has been tried on
hardware yet.

The kernel finds the card on the PCI bus as it starts, resets each port's
function and gives it an interface, *net0*, *net1*... in the order the ports
were found, which *netd*(8) sets up by DHCP or as its settings say, and *ip*(8)
shows. The kernel log names the port as it starts:

```
Net: net2 is an Intel X710 SFP+ network card at 0000:5e:00.0, MAC 24:6e:96:00:00:01, 4095 receive and 511 transmit slots, MSI-X, 8 receive queues
```

A port has a receive queue with an interrupt of its own for each of up to eight
CPUs, makes and checks the checksums of TCP and UDP, cuts large TCP packets into
frames, and takes an MTU of up to 9706 bytes. *network*(8) shows its counts and
settings.

# FIRMWARE

The card's firmware runs the link, the cage and the switch between the card's
ports: the driver asks it for each. The driver takes any version whose commands
are version 1, which is every one released. What older firmware lacks is left
out: before 5.0 the port also takes what no other port of the card does when a
bridge asks for every frame, and only since about 2019 (commands 1.9) is a
module's memory read. A card in recovery mode, after an update of its NVM that
failed, is not started, and the log says so.

*nic -i* and *hardware firmware* say which version the card's NVM has, as its
maker counts them: _9.53_.

The link comes up with the settings of the NVM. A port that another system left
switched off is switched on again.

# MODULES

A cage takes an SFP+, SFP28 or QSFP+ module or direct-attach cable. The log says
what was found, about a second after it is put in, and *network*(8)'s _optics_
shows its memory with what it measures. Cards sold by Intel take only modules
that their NVM knows, which are Intel's own and a few others; most cards sold in
a server take any. If the card refuses one, the log says so:

```
Net: net2: a 10GBASE-SR module from Example Optics, part EX-85-03 in its cage; the card's NVM does not let it be used
```

# LIMITS

- The lights of an X710-T4 cannot be made to blink.
- A card that is reset as a whole while the machine runs, by an error or by
  another port's driver, is left stopped, and the log says so.
- Virtual functions (SR-IOV), remote memory access (RDMA) and priorities agreed
  with the switch (DCB) are not used.

# SEE ALSO

*ixgbe*(4), *igb*(4), *ip*(8), *netd*(8), *network*(8), *nic*(8), *hardware*(8)
