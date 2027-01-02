network(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

network - how netd sets the network cards up

# SYNOPSIS

_/system/settings/network_

# DESCRIPTION

*netd*(8) gives every network card its address, router and DNS servers
by DHCP, unless this file names the card (ADR 0191). The default file
says nothing but comments, so every card asks DHCP. netd also makes the
bonds and VLANs the file has (ADR 0677). *service netd
reload* has netd read the file again and set each card up anew.

A card with an address of its own can in turn give the other computers
on its network their addresses by DHCP, with the *dhcp-server* settings
below (ADR 0486).

A section starts with the card's name in brackets, *[net0]*, or its MAC
address, *[52:54:00:12:34:56]*, which stays the card's when cards come
in another order; a bond, a bridge or a VLAN is named by its name alone,
*[bond0]*, *[br0]* or *[bond0.20]* (ADR 0333), as it has a card's MAC
address; upper and lower case are the same. The first section that names
a card is the one it takes. The settings after it, one a
line, are _setting_ *=* _value_. A line that starts with *#* is a
comment.

# SETTINGS

*address =* _address_[/_prefix_]
	An address of the card's own, without a prefix a /32; up to four,
	the first the one it sends from. An IPv6 one, without a prefix a
	/128, is given to the card beside those it makes itself (ADR 0331),
	up to the card's limit; a link-local one is not. A card with addresses does not
	ask DHCP unless *dhcp = yes* says to, and then has its lease's
	address first and these after it.

*router =* _address_
	The card's router, its default route. It must be on the network
	of one of the card's addresses. With *dhcp = yes*, the lease's
	router comes first. An IPv6 one is the card's IPv6 default route,
	beside those routers advertise.

*dns =* _address_
	A DNS server, IPv4 or IPv6, up to three; netd writes them into
	_/etc/resolv.conf_ before those DHCP, DHCPv6 and routers give.

*dhcp =* *yes* | *no*
	Whether the card asks DHCP. The default is *yes* for a card with no
	*address*, else *no*. *dhcp = no* with no *address* has netd leave
	the card alone, as the *ip=* flag (*dukovo-boot*(7)) or *ip*(8)
	sets it up.

*ipv6 =* *yes* | *no*
	Whether the card has IPv6: its link-local address, and the
	addresses it makes from the prefixes its routers advertise. The
	default is *yes*.

*temporary-addresses =* *yes* | *no*
	Whether it makes temporary addresses too (RFC 8981), which it sends
	from, so that what it connects to cannot tell one day's connections
	from the next. The default is *yes*; its stable addresses (RFC
	7217) it always makes.

*dhcpv6 =* *auto* | *settings* | *address* | *no*
	When it asks DHCPv6 (ADR 0335): *auto*, the default, as its routers
	say, for an address and the settings when they set the M flag, the
	settings alone when they set O; *settings*, always for the DNS
	servers and domains; *address*, always for an address too; *no*,
	never.

*metered =* *yes* | *no* | *auto*
	Whether the connection through this card costs by the byte, which
	*updated*(8) takes into account (*updates.toml*(5)). *auto*, the
	default, is *yes* when the server of the card's DHCP lease says so
	(its vendor option names ANDROID_METERED, as an Android phone's
	hotspot does) and *no* otherwise. A card with addresses of its own
	and no lease is *no* unless this says *yes*.

*constrained =* *yes* | *no*
	With *yes* apps are to use little of the connection through this
	card, as on a slow one: an app reads it beside whether the
	connection is metered (*dukui*(7)) and leaves out what can wait.
	*no* is the default.

*mtu =* _bytes_ | *default*
	The longest packet the interface sends (ADR 0676), from 1280 to what
	it takes, which _max_mtu_ in _/kernel/class/net_ says; 9000 is the
	usual length of jumbo frames. *default* takes back what was set. An
	interface above others never has more than they do, and a bond's
	ports have the bond's. An MTU longer than the switch takes loses
	frames without a word. Where a router on the way takes less and says
	so, TCP connections send shorter packets; behind a router or firewall
	that drops them silently, they stall.

*lldp =* *yes* | *no*
	Whether the card says who the machine is to what it is plugged into,
	with LLDP: the machine's name, the port's name and that it runs
	Dukovo, every half a minute (ADR 0678). The default is *no*. In a
	bond's section it is for each port of the bond. The machine hears
	what the other end says either way, which *network ports* shows.

*dhcp-server =* _first_*-*_last_
	Turns the card's DHCP server on: it gives the clients on the card's
	network the addresses from _first_ to _last_, both IPv4 ones. The
	card needs an address of its own, which the range lies inside the
	network of and does not hold, nor the network's own address or its
	broadcast address, and *dhcp = yes* cannot go with it. At most
	65536 addresses. A server that cannot run is left off, and the log
	says why. Every setting below belongs to it.

*dhcp-server-lease =* _time_
	How long a lease lasts: a number and *s*, *m*, *h* or *d*, from
	*1m* to *30d*; *12h* by default. A client asks for more at half of
	it.

*dhcp-server-router =* _address_ | *none*
	The router the clients are told of, on the card's network. By
	default the card's own *router*, if it is on that network, and
	otherwise none. *none* tells them of no router.

*dhcp-server-dns =* _address_[ _address_...] | *none*
	The DNS servers the clients are told of, IPv4 ones, three at most
	in all, on one line or on several. By default the IPv4 DNS servers
	that are not loopback addresses in the _resolv.conf_ netd writes
	(*netd*(8)), which the cards' settings and leases gave. *none*
	tells them of none.

*dhcp-server-domain =* _name_
	The domain name the clients are told of: labels of letters,
	digits, *-* and *\_*, with dots between them, up to 253
	characters. Without it they are told of none.

*dhcp-server-time =* _address_ | *none*
	The time server the clients are told of (DHCP option 42), which
	they ask in plain NTP. By default the card's own address while
	*timed*(8) answers plain NTP from the clients' network (*serve =
	nts+ntp* in *timed*(5), with *serve-allow* letting them in), and
	otherwise none. *none* tells them of none.

*dhcp-server-metered =* *yes* | *no*
	With *yes* the clients are told that the connection is metered, by
	the vendor option that names ANDROID_METERED, so that a client that
	takes it into account, such as *updated*(8) on another Dukovo
	machine, waits to download. For a machine whose own uplink is
	metered. *no* is the default.

*reserve =* _mac_ _address_[ _name_]
	Always gives the client with the MAC address _mac_ the address
	_address_ and never gives it to another; the address lies on the
	card's network, and may lie outside the range. _name_ is how
	*netd leases* lists it: up to 63 letters, digits, *-*, *\_* and
	*.*. A MAC address and an address are in at most one *reserve*,
	and a card has up to 1024. The line may come any number of times.

# BONDS AND VLANS

A section that has *ports* is a bond: the cards named are used as one
interface, which has the addresses; the ports have none, so any
*address*, *router*, *dns* or *dhcp* of a port's own section is left out.
The section is named by the bond's name, small letters, digits, *-* and
*\_*, as *bond0*. A bond asks DHCP unless it is given addresses, as a card
does.

*ports =* _port_[ _port_...]
	The cards, by their names or MAC addresses, up to eight. A card is in
	one bond.

*mode =* _mode_
	How the ports are used, by Linux's names: *active-backup*, the
	default, one port and another when its link goes down, which works
	with any switch; *802.3ad*, the ports LACP agrees on with the switch,
	each connection on one; *balance-xor* and *balance-rr*, which the
	switch must be set up for; *broadcast*, every packet on every port;
	*balance-tlb* and *balance-alb*, which work with any switch.

*hash =* *layer2* | *layer2+3* | *layer3+4*
	What picks a connection's port in *802.3ad* and *balance-xor*: the
	MAC addresses (the default), the MAC and IP addresses, or the IP
	addresses and TCP's and UDP's ports.

*lacp-rate =* *slow* | *fast*
	How often the switch is asked to send LACP's frames in *802.3ad*:
	every 30 seconds (the default), or every second, so that a port that
	carries nothing is left after 3 seconds.

*primary =* _port_
	The port used whenever its link is up, in *active-backup*,
	*balance-tlb* and *balance-alb*.

A section named as _parent_*.*_number_ with *vlan = yes* is a VLAN that
netd makes on the bond or card _parent_, numbered 1 to 4094.

*vlan =* *yes* | *no*
	Whether netd makes the VLAN the section's name says.

netd makes the bonds first, then the VLANs, when it starts and when it
reads the file again, and changes what differs. It takes away a bond or
VLAN it made once the file has it no more, and leaves alone one that
*ip*(8) made. A bond whose *ports* line does not read stays as it is.

netd says what is wrong in the file in the system's log, with the line's
number, and leaves out that line: a setting it does not know, an
address that is not a unicast one, a fifth address or a fourth DNS
server, a second router of a version, or a second *dhcp*, *ipv6*,
*temporary-addresses*, *dhcpv6*, *metered*, *mtu*, *lldp*, *vlan*,
*ports*, *mode*, *hash*, *lacp-rate*, *primary* or *dhcp-server*
setting, a setting of a bond in a section with no *ports*, a port in two
bonds, a
router on none of the card's networks, a value that is not what the
setting takes, a reservation that is not a client's address on the
card's network, or a card named twice.

# EXAMPLES

Every card by DHCP but *net1*, which has an address of its own, and a
card that is set up by hand:

```
[net1]
address = 192.168.1.10/24
router = 192.168.1.1
dns = 192.168.1.1

[52:54:00:ab:cd:ef]
dhcp = no

[br0.7]
dhcp = no
address = 192.168.7.1/24
address = fd07::1/64
temporary-addresses = no
```

A card that gives the computers on its network their addresses, for a
day each, with a router, two DNS servers and a domain, and keeps the
address of the printer:

```
[net1]
dhcp = no
address = 192.168.10.1/24
dhcp-server = 192.168.10.100-192.168.10.199
dhcp-server-lease = 1d
dhcp-server-router = 192.168.10.254
dhcp-server-dns = 192.168.10.254 9.9.9.9
dhcp-server-domain = office.example
reserve = 52:54:00:12:34:58 192.168.10.20 printer
```

A server's two ports as one link, with jumbo frames for storage on a
VLAN:

```
[bond0]
ports = net0 net1
mode = 802.3ad
hash = layer3+4
lacp-rate = fast
mtu = 9000

[bond0.20]
vlan = yes
dhcp = no
address = 10.0.20.15/24
```

# FILES

_/system/settings/network_
	This file; Spark copies the default one there when there is none
	(*spark*(8)).

# SEE ALSO

*netd*(8), *network*(8), *timed*(5), *updates.toml*(5), *ip*(8),
*spark*(8)
