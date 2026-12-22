network(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

network - show the network cards and bonds, and change the settings netd gives them

# SYNOPSIS

*network* [*show*] [_card_] [*--json*]

*network set* _card_ *dhcp* [*metered* _when_] [*--try* _seconds_]

*network set* _card_ *fixed* _address_/_prefix_... [*router* _address_] [*dns*
_address_...] [*metered* _when_] [*--try* _seconds_]

*network keep* | *undo*

*network ports* [*--json*]

*network optics* [_port_] [*--json*]

*network bonds* [*--json*]

*network bond add* _name_ _port_... [*mode* _mode_] [*hash* _hash_] [*lacp-rate*
_rate_] [*primary* _port_] [*--try* _seconds_]

*network bond set* _name_ [*mode* _mode_] [*hash* _hash_] [*lacp-rate* _rate_] [*primary*
_port_|*none*] [*ports* _port_...] [*--try* _seconds_]

*network bond remove* _name_ [*--try* _seconds_]

*network vlan add* _parent_ _number_ [*--try* _seconds_]

*network vlan remove* _name_ [*--try* _seconds_]

*network mtu* _card_ _bytes_|*default* [*--try* _seconds_]

*network lldp* _card_ *yes*|*no*

*network blink* _port_ [_seconds_|*stop*]

# DESCRIPTION

network shows each network card with what it has now, what *network*(5)
says of it, and the DHCP lease it holds (ADR 0518). It is the one command
that puts the kernel's view of a card (*ip*(8)) and *netd*(8)'s settings
side by side, which the web console's Networking page reads as JSON.

A card is every network card, bridge and VLAN that *netd* sets up: not
the loopback, not a tunnel such as a WireGuard interface, whose addresses
its own program gives, and not a bridge's port, whose bridge has the
addresses.

*show* runs as anyone. It reads what everyone may: the kernel's list of
the cards, the settings file, the name servers *netd* writes, *netd*'s
lease files, and Spark's answer to *show*. What it cannot read is left
out and does not stop it: a lease it may not read is shown as none.

*set* changes how *netd* sets one card up: by DHCP, or with addresses,
a router and name servers of its own. It writes the card's section of
_/system/settings/network_ and has *netd* read the file again, which
keeps the connections on the addresses that stay. With *--try*, Spark
puts the file back by itself unless *network keep* keeps the change in
time, so that a change that cuts the machine off from the network comes
undone without anyone at it (*spark*(8), ADR 0472).

*ports*, *bonds* and *optics* show what the cards and bonds are doing
(ADRs 0676 to 0678), and *bond*, *vlan*, *mtu* and *lldp* change what
*network*(5) says of them, which *netd* then makes so, a moment after the
command has ended. The next command goes by the file, so a VLAN can be made
and set up, or a bond taken away after its VLANs, at once. Those, *set*,
*keep* and *undo* need root, whose the file and Spark's control socket
are, as *blink* and reading a module do: run them with *elevate*.

# COMMANDS

With no command, *network* does *show*. A word that is no command is the
name of a card, so *network net0* is *network show net0*. *network --help*
prints a summary.

*show* [_card_] [*--json*]
	Each card, or the one named _card_ by its name or its MAC address (in
	upper or lower case), in the order of the kernel's numbers. For each: its
	name, MAC address, whether its link is up and its speed when the card
	says; its addresses, each with where it came from; its routers and
	the name servers; its settings; and its lease. When the *network*
	settings are being tried, the time left before they are undone is
	shown last.

*set* _card_ *dhcp* [*metered* _when_]
	The card asks DHCP for its address, router and name servers.
	A card that gives addresses by DHCP itself (*dhcp-server* in
	*network*(5)) needs an address of its own, so it cannot (*NET-178*).

*set* _card_ *fixed* _address_/_prefix_... [*router* _address_] [*dns* _address_...] [*metered* _when_]
	The card has the addresses given, one to four, IPv4 or IPv6, each
	with its prefix (1 to 32, or 1 to 128), none of them link-local or
	given twice, and asks no DHCP. The router must be on the network of
	one of them; an IPv6 router may be link-local. There are up to three
	name servers. A card that gives addresses by DHCP keeps an address on
	the network of its range (*NET-178*). The keys after the addresses
	may come in any order.

	_when_ is *auto*, *yes* or *no*: whether the connection costs by the
	byte (*network*(5)); without *metered*, it stays as it was.

	*set* edits only the card's section: the first that names the card,
	by its name or its MAC address, as *netd* reads the file, or a new one
	named by its MAC address at the end of the file, with a comment that
	says so. It takes out the section's *address*, *router*, *dns* and
	*dhcp* lines, and *metered* when it is given, and writes the new ones
	where the first was. Every other line, comment and section stays as
	it was. Before it writes, it reads the new file as *netd* will, and
	writes nothing unless *netd* would set the card up as asked and find
	nothing new to leave out. It refuses while the network settings are
	being tried (*NET-176*), since the trial's undo would put back the
	file as it was before it.

*--try* _seconds_
	With *set*, *bond*, *vlan* and *mtu*: try the change for 10 to 3600 seconds. Spark keeps a copy
	of the file first, then the new file is put in place and *netd* reads
	it; unless *network keep* keeps the change before the time is up,
	Spark puts the copy back and has *netd* read it, and so it does when
	the machine starts again before the change was kept. A change *netd*
	refuses is undone at once.

*keep*
	Keeps the change being tried: Spark drops its copy and its timer.

*undo*
	Undoes the change being tried now, without waiting for the time.

	Both say *NET-179* when nothing is being tried.

*ports* [*--json*]
	Each network card: its name, where it sits (*Slot 3, port 1*) when
	the machine says, whether its link is up and how fast, the bond or
	bridge it is a port of, and what it is plugged into, as the other end
	says over LLDP: the machine's name, its port and how many seconds ago
	it said so.

*optics* [_port_] [*--json*]
	The SFP+ and QSFP modules in the cards, or in the one card: what each
	is, its maker, part and serial numbers, and, when the module measures
	them, its temperature, voltage and each lane's light sent and
	received and bias current. A value outside the module's own limits is
	marked *warning* or *alarm*. It needs root.

*bonds* [*--json*]
	Each bond: its mode, speed, MTU, addresses, VLANs, how often it
	moved to another port, and each port's link and, in *802.3ad*,
	whether LACP agreed with the switch. It says when something is wrong:
	its ports answer to two switches, one port is up and none is spare,
	or none is up.

*bond add* _name_ _port_... [...]
	A new bond of one to eight cards, each named by its name or its MAC
	address. _mode_, _hash_, _rate_ and *primary* are *network*(5)'s
	*mode*, *hash*, *lacp-rate* and *primary*; the mode is
	*active-backup* unless given. A port must not be in another bond or
	a bridge, nor have a VLAN (*NET-186*). A port's section may hold
	only its addresses, routers, name servers, *dhcp* and *metered*, and
	only one port's: those lines move to the bond. Anything else is
	refused, as a port loses it (*NET-187*). The file names the ports by
	their MAC addresses.

*bond set* _name_ [...]
	Changes what is given and keeps the rest. *ports* gives all the
	bond's ports from then on; *primary none* prefers no port. The
	primary port goes too when it leaves the bond or the new mode has
	none.

*bond remove* _name_
	Takes the bond out of the file, with its addresses; its cards are
	cards of their own again. Remove its VLANs first.

*vlan add* _parent_ _number_
	The VLAN _parent_*.*_number_, 1 to 4094, on a card or a bond. Give it
	addresses with *set*; without, it asks DHCP.

*vlan remove* _name_
	Takes the VLAN out of the file.

*mtu* _card_ _bytes_|*default*
	The longest packet the card, bond or VLAN sends and receives, 1280
	bytes to the most its card takes (*NET-188*); *default* takes back
	what was told. A bond's port has the bond's (*NET-186*). Every
	machine and switch on the network must take packets that long.

*lldp* _card_ *yes*|*no*
	Whether the card says who the machine is to what it is plugged into,
	over LLDP: its host name and the card's name. A bond's setting is its
	ports'. It is not tried, as it cannot cut the machine off.

*blink* _port_ [_seconds_|*stop*]
	Has the card's light blink, to find its socket and cable, for 1 to
	3600 seconds (300 when not given), or stops it. Not every card can.

*bond set*, *bond remove* and *vlan remove* change only what the file
makes: one that *ip*(8) made is *ip*'s to change (*NET-189*).

*--json* and *--try* may come before the words or after them. *--json*
goes with *show*, *ports*, *bonds* and *optics*, and *--try* with *set*,
*bond*, *vlan* and *mtu*.

# OUTPUT

```
$ network show
net0  52:54:00:12:34:56  link up, 1000 Mb/s
  addresses  10.0.2.15/24 (dhcp), fe80::5054:ff:fe12:3456/64 (link-local)
  routers    10.0.2.2
  dns        10.0.2.3
  settings   no section, dhcp, metered auto
  lease      10.0.2.15, ends in 11:12:40
```

The addresses name where each came from: *dhcp* (DHCP, or DHCPv6),
*fixed* (an *address* of the card's section in *network*(5)), *router*
(made from what a router advertised), *link-local*, and *other* (given
with *ip address add*, or by the *ip=* flag of *dukovo-boot*(7)). An
IPv6 address that is still being tested is not shown, as it is not the
card's yet.

After *set*, it says what it wrote and how it is used:

```
$ elevate network set net0 fixed 10.0.2.15/24 router 10.0.2.2 dns 10.0.2.3 --try 120
network: net0: fixed 10.0.2.15/24, router 10.0.2.2, dns 10.0.2.3
/system/settings/network: trying the change for 120 s
network: Spark undoes it at 14:32:05 unless it is kept: `network keep`
$ elevate network keep
network: kept: the network settings stay as they are
```

```
$ elevate network bond add bond0 net0 net1 mode 802.3ad hash layer3+4 --try 120
network: bond add bond0 net0 net1 mode 802.3ad hash layer3+4
/system/settings/network: trying the change for 120 s
network: Spark undoes it at 14:32:05 unless it is kept: `network keep`
$ network bonds
bond0  802.3ad  up, 2000 Mb/s, MTU 1500, 0 failovers
  hash       layer3+4
  addresses  10.0.20.15/24
  net0  Integrated NIC 1, port 1  up, carries, LACP agreed
  net1  Integrated NIC 1, port 2  up, carries, LACP agreed
```

# JSON

The JSON of *ports*, *bonds* and *optics* is one line, an object of one
field, *ports*, *bonds* or *modules*: an array with an object for each.
A value the machine does not say is *null*.

A port has, in this order: *name*, *label* (where it sits), *mac* (its
own, also in a bond), *driver*, *model*, *bus*, *queues*, *offloads*
(it makes checksums and cuts large packets itself), *up*, *mbps*,
*fastest*, *why* (while down, *no-module* or *no-cable*), *mtu*,
*mtu_most*, *bond*, *carries* (frames go out of it), *bridge*, *lldp*,
*blinks*, *cage* (it takes a module), *neighbor* (*name*, *switch*
(it says that it works as one), *port*, *description*, *chassis*, *vlan*,
*address*, *age* in seconds) and *errors* (*receive*, *crc*, *dropped*,
*send*).

A bond has: *name*, *up*, *mode*, *hash*, *rate*, *primary*, *active*
(the port in use in *active-backup*), *mbps*, *mtu*, *addresses*,
*vlans*, *failovers*, *made_by_settings*, *partner* (the switch LACP
agreed with: *system* and *key*), *problem* (*partners*, *no-spare* or
*down*) and *ports*, each with *name*, *label*, *up*, *carries*, *lacp*
(*agreed*, *waiting*, *other-partner* or *silent*), *partner* and
*failures*.

A module has: *port*, *label*, *what*, *maker*, *part*, *serial*,
*revision*, *made*, *optical*, *temperature* (Celsius) and *voltage*
(volts), and *lanes*, each with *transmit* and *receive* (dBm) and
*bias* (mA). A measurement is *now* and *limits*: *low_alarm*,
*low_warning*, *high_warning* and *high_alarm*.

With *--json*, *show* writes one line with an object of two fields, in this order:

*cards*
	An array with an object for each card.

*trial*
	*{"left_ms": N}*, the time in milliseconds before the *network*
	trial is undone unless it is kept (*spark*(8)), or *null* when the
	settings are not being tried, or Spark does not answer.

A card has these fields, in this order:

*name*
	The card's name.

*mac*
	Its MAC address, in lower case.

*up*
	Whether its link is up.

*speed_mbps*
	Its speed in megabits a second, or *null* while the link is down or
	the card does not say.

*addresses*
	What it has now, IPv4 first: objects of *address* (without its
	prefix), *prefix* (a number) and *from* (above).

*routers*
	Its default routers, IPv4 first.

*dns*
	The name servers the machine asks, as *netd* writes them into
	_/system/live/netd/resolv.conf_. *netd* merges the servers of every card
	into one list, so the list is the same on each card. _/etc/resolv.conf_
	leads to *resolved*(8)'s own file, which names only *resolved*.

*settings*
	What *network*(5) says of the card, an object (below).

*lease*
	*{"address": A, "ends_ms": N}* for the lease the card holds, with
	the time it ends in milliseconds since 1970, or *null* for a lease that
	lasts for ever. It is *null* when the card holds no lease: it does not
	ask DHCP, it has not got one, the lease file's address is not one the
	card has, or the person may not read the file. *netd*'s files of the
	leases it holds are readable by everyone.

The settings are an object of these fields, in this order:

*section*
	The name of the section that sets the card up, as the file has it: the
	card's name or its MAC address. *null* when no section names it, and the
	card takes the defaults.

*mode*
	*dhcp* when the card asks DHCP, *fixed* when it has addresses of its
	own and does not, and *none* when *netd* leaves it as it finds it
	(*dhcp = no* and nothing of its own).

*addresses*
	The card's own addresses, IPv4 first, each as _address_*/*_prefix_.

*router*
	The card's own router: the IPv4 one, else the IPv6 one.

*dns*
	The card's own name servers.

*metered*
	*auto*, *yes* or *no*.

*dhcp_server*
	Whether the card gives addresses by DHCP (*dhcp-server*).

*other*
	The names of the section's other keys, in the file's order, each once:
	*ipv6* or *dhcp-server-lease*, for those the settings have no field for.

# FILES

_/kernel/class/net_, _/processes/net/route_
	The cards and the routes (*radix-sysfs*(5), *radix-proc*(5)).

_/system/settings/network_
	The settings (*network*(5)), which *set* writes.

_/system/state/spark/trials/network_
	Spark's copy of the settings while a change is being tried, which
	only root reads.

_/system/state/netd_
	*netd*'s lease files, a file for each card, named by its MAC address.

_/system/live/netd/resolv.conf_
	The name servers.

_/system/live/netd/made_
	The bonds and VLANs *netd* made from the file.

# EXIT STATUS

0 when the cards were shown, even none, and when a change was made, is
being tried, was kept or was undone. 1 for a card the machine does not
have (*NET-181*, with its page in the support center), and when the
kernel's list of the cards cannot be read; 1 when *set* refuses a value
or the change (*NET-176*, *NET-178*), when *keep* or *undo* finds nothing
being tried (*NET-179*), when it does not run as root, and when *netd*
did not take a change that was tried, which Spark then undid; 1 when
*bond*, *vlan*, *mtu* or *blink* refuses (*NET-186* to *NET-189*); 1 for a
mistake in the command line, which also prints its usage.

# SEE ALSO

*ip*(8), *netd*(8), *network*(5), *netcheck*(8), *firewall*(8),
*spark*(8), *service*(8), *elevate*(8), *systools*(1)
