hull-network(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull-network - make Podman's networks and put its containers on them, as netavark does

# SYNOPSIS

*hull-network* _option_... *create*++
*hull-network* _option_... *setup* _netns_++
*hull-network* _option_... *teardown* _netns_++
*hull-network* _option_... *update* _network_ *--network-dns-servers* _list_++
*hull-network* *--version*

The options, all of them optional, are netavark's: *--config* _folder_,
*--rootless*=_bool_, *--aardvark-binary* _path_ and *--plugin-directory*
_folder_, which may be given more than once.

# DESCRIPTION

hull-network is the program Podman 6.2.1 starts, by the name *hull-network* in
*/system/commands*, as its network
backend, the place of netavark, for *podman network* and for each container's network.
It takes netavark's command line and speaks the protocol Podman speaks to
netavark, so that Podman needs no change to give its containers networks
on *hull*(1). It is not a command for a person to run.

A Podman network is a segment of the kernel's (*radix-network*(2)), named
by the network's interface name: the first member of the segment makes it
with the network's subnets, and the last to leave lets it go. A container
is a network space (*radix-network-space*(2)) that takes a place on the
segment of each of its networks, at the address Podman's address assignment
chose, and has its ports published on the machine. The segment's gateway is the first
host of each subnet, as it is for the networks of *hull*(1).

Podman writes a JSON document on the standard input of *create*, *setup*
and *teardown*, and reads one from the standard output of *create* and
*setup*. A command that fails ends with status 1 and writes
*{"error": "TEXT"}* on the standard output, and nothing else there:
Podman shows the text after *netavark:*. Nothing is written to the
standard error for a failure that is reported so; the error is written
there only if the standard output cannot take it.

The options before the command are netavark's, as Podman writes them:
*--rootless* and *--plugin-directory* are read and have no effect, since a
network on Dukovo is the person's own and no plugin is run.

A network of the driver *macvlan* or *ipvlan* is a segment on the machine's
LAN: its containers are reached at their own addresses, as the machine's
neighbours are, and not through the machine. See LAN NETWORKS.

# COMMANDS

*create*
	Reads the network Podman describes, with what is used already and the
	pools to take subnets from, and writes the network complete: the
	interface name, the subnets with their gateways, the creation time and
	the address assignment (*host-local*, or *dhcp* for a macvlan network
	that asks for it). See NETWORKS and LAN NETWORKS.

*setup* _netns_
	Puts a container on its network. _netns_ is the container's network
	namespace as a container runtime names it, */proc/*_pid_*/ns/net*,
	where _pid_ is the container's process. The options name the networks
	of the container, which may be several (*podman run --network a,b*).
	The steps are these, in this order, and a step that fails takes the
	ones before it back, the last first:

	- The container's network space is opened through the path. It must
	  have no place on a segment of the networks asked for, and none named
	  as one of their interfaces.
	- The space is given a place on the segment of each network, in the
	  order of the interface names (*eth0*, *eth1*...), at the addresses in
	  *static_ips*, or the next free host of a family with none. The
	  metric of a place's default route is the network's option *metric*,
	  or netavark's: 100 on a bridge network and 99 on a macvlan or ipvlan
	  one, whatever other networks the container has. Of two default
	  routes of one metric, the place first in the order of the interface
	  names carries the traffic. The network's routes are then set on the
	  place.
	- Each port of *port_mappings* is published once: one publication for
	  each port of a range and each protocol, on the address in *host_ip*,
	  on all the machine's for none, and on all of one family for *0.0.0.0*
	  or *::*. One port may be published on several addresses, each
	  counting as one publication. Where every network
	  is a LAN network, nothing is published and nothing is said, as
	  netavark publishes through a bridge network alone: the container is
	  reached at its own address. Where every network inside the machine is
	  *internal*, nothing is published either, as such a network has no way
	  in from outside, and the standard error says so; the container runs.
	  *setup* for a network that is not internal, as *podman network
	  connect* asks, publishes them then.
	- For each network with DNS enabled, the container's line is put in
	  the name server's file, and *hull-dns*(8) is told to read it, or
	  started if it is not running.

	It then writes the *StatusBlock* of each network: the interface, with the
	container's address and the gateway of each subnet, its MAC address,
	the gateways as the name servers (with DNS, and also without DNS when
	the container asked for no servers) and *dns.podman* as the search
	domain, with DNS only. Without DNS, the servers the container asked for
	are the answer. A container that publishes more than 64 ports is refused,
	for a space publishes 64 and each port of a range counts.

*teardown* _netns_
	Unpublishes the container's ports, unless it stays on a network inside
	the machine that is not internal, takes it off its segments, and
	removes its lines from the name servers' files, which are read again. The
	places are taken off only for the places that *setup* made: the same
	segment and interface name, and an address Podman gives, so that a space
	that has other places (a process number that was reused) is left alone. A space that is
	gone (the container ended) is no failure: its places went with it, and
	only the names are removed. Each step is tried whatever
	the one before it did, and the first failure is the answer.

*update* _network_ *--network-dns-servers* _list_
	Makes the comma separated _list_ the servers the network's name server
	asks about names it does not hold, in the file of _network_, and has
	the name server read it. A network with no container on it has no file
	and keeps nothing. A server inside one of the network's own subnets
	is refused.

*--version*
	Writes the program's name and version on one line, which *podman info*
	shows.

# NETWORKS

*create* takes the drivers *bridge*, *macvlan* and *ipvlan* and a name
Podman has checked. For a bridge network it fills in, as netavark does:

- The interface name, the first of *podman1*, *podman2*... that is not an
interface of another network or the name of one, unless the network names
one (or Docker's option *com.docker.network.bridge.name* does). It is the
segment's name: 1 to 15 letters, digits, dots, hyphens and underscores. A longer name
or another character is refused with the words *hull network* uses.
- A subnet for each family the network lacks: the first subnet of Podman's
pools not used by another network or the machine, of the pool's size, for
IPv4 (a network has one always, since a segment has the prefix of each
family or the default's); for IPv6 when Podman asks for it, a random
*/64* in *fd00::/8*, as RFC 4193 has it.
- The gateway of each subnet, its first host. A gateway given that is
another address is refused.
- The creation time.

The options of a bridge network, given with *-o* as netavark takes them:

*mtu*=_bytes_
	The segment's MTU, from 1280 to 65520.

*metric*=_number_
	The metric of the container's place on the network, which decides
	which network's default route is used: the lower wins.

*no_default_route*=_bool_
	The place has no default route through the gateway.

*isolate*=_bool_
	Taken and without effect: a segment's members reach each other and
	the machine's network through the gateway only.

*mode*=*bridge*
	The only mode.

*internal* (Podman's *--internal*) is given to the segment: its members
reach no network beyond it, and no published port comes in through it. For
a container on internal networks alone, their name servers answer for no
name the networks do not hold (*hull-dns*(8)).

The routes of *podman network create --route* _DEST_,_GATEWAY_[,_METRIC_]
are set on each place of the network, at most 16. Each is a unicast route
whose gateway is a host of one of the network's subnets, of the same
family as _DEST_; on a bridge network it is the subnet's gateway, the only
router its members have. A route without a metric has 0.

# LAN NETWORKS

A network of the driver *macvlan* or *ipvlan* is a segment on a parent
interface of the machine, so that its containers have addresses on the
LAN. *create* takes:

*parent*=_interface_
	The machine's interface the segment is made on (Podman's
	_network_interface_). Without it, the interface of the machine's
	default route is the parent.

*mode*=_mode_
	For *macvlan*, *bridge* (the default), *private* or *vepa*; for
	*ipvlan*, *l2* (the default) or *l3*. *passthru* and *l3s* are refused
	by name, with the reason.

*mtu*=_bytes_
	As for a bridge network.

The address assignment is chosen as netavark chooses it. A network given
a subnet takes Podman's *host-local* addresses in it, and its gateway, if
it has one, is the LAN's router and must be a host of the subnet; a subnet
without one gives the containers no default route. A network given no
subnet is on *dhcp*, asked for or not, which only a macvlan network can be:
"ipam driver dhcp is not supported with ipvlan", as the server cannot tell
apart the containers of an ipvlan network, which share the parent's MAC
address. *dhcp* with a subnet is refused ("ipam driver dhcp set but subnets
are set"), and so is *host-local* without one. A network with IPv6 needs
an IPv6 subnet: a place on the LAN does not take the router's
advertisements. *metric*, *no_default_route* and the routes are taken as
for a bridge network, with any host of the subnets as a route's gateway. A
LAN network has no name server (*dns_enabled* is false): the names of its
containers are not served, and its containers use the servers of the
machine's LAN.

On a *dhcp* network, *setup* joins the place with no IPv4 address, and
*hull*(1) runs a DHCP client for it from the container's start, in the
container's own space; Podman is told of the interface with no address. A
container has the MAC address Podman gives it (*--mac-address*) or one the
kernel makes.

# THE MAC ADDRESS

A place on a bridge network's segment has no link layer, so there is no
hardware address to give. Podman wants one to show, and *setup* makes one
from the container's IPv4 address, as the CNI plugins do: *0a:58* and the
four bytes of the address, as in *0a:58:0a:59:01:07* for 10.89.1.7. The
first byte has the locally administered bit and not the multicast one. No
frame carries it.

A place on a macvlan network has a real one: Podman's *static_mac*, which
must be six hexadecimal bytes that are a unicast address, or the one the
kernel made, which *setup* reports. On a bridge network, *static_mac* is
taken only when it is the address made from the container's IPv4 address,
which *podman container restore* asks for with the address the container
showed at its checkpoint; there is nothing to set, and any other address is
refused. A place on an ipvlan network shows its parent's address, and a
fixed one there is refused.

# FILES

The program keeps no files of its own. Podman keeps the networks' JSON
files and the address assignment's database. The name server's files are
in *aardvark-dns* in the folder *--config* names, in the format of
aardvark-dns, written whole under a lock and renamed, as *hull-dns*(8)
describes; the program starts *hull-dns* from *--aardvark-binary* (Podman names
*/system/commands/hull-dns*) when no process holds the lock on the pid
file in that folder. A request file and its reply file, *.reload-*_pid_
and *.reply-*_pid_, are how the name server tells *setup* that it could not
serve the network; *.segments* has the network's segment and prefixes. Where the binary named
does not exist, or is empty, the names are not served: the container's
resolver is then the gateway, which carries port 53 to the machine's.

# WHAT IS REFUSED

Each refusal is a failure with its reason in the error text. A network on
Dukovo is a segment of the kernel's, and what a segment cannot be is
refused:

Drivers other than *bridge*, *macvlan* and *ipvlan*
	They are plugins that would be run, and none is.

The option *vlan*
	"use a macvlan network on a VLAN interface": name the VLAN's interface
	as the *parent*.

The modes *passthru* and *l3s*
	The first gives a container the parent itself, the second needs
	connection tracking the segment does not have; the error says so.

*internal* on a LAN network
	A LAN network is reached on the LAN.

A DNS server inside one of the container's own networks inside the
machine, on a network with DNS
	The name server asks from the machine's network, where that address is
	not the container's network's. Without DNS the container asks it itself.

The *dhcp* address assignment on a bridge or ipvlan network or with a subnet, and *none*
	Only a macvlan network has a MAC address of its own for a server to
	know a container by, and a network on *dhcp* takes its prefix from
	each lease.

*host-local* on a LAN network without a subnet
	A LAN has no default subnet: the network is given the LAN's.

Other options, *routes* among them
	As netavark refuses them. Routes are given with Podman's *--route*.

More than one subnet of a family
	A segment has one prefix of each.

A subnet whose prefix a segment cannot have
	An IPv4 prefix from 1 to 30 bits, an IPv6 one from 1 to 120.

A container on one network twice, or two networks on one interface name
	A network space has one place on a segment, and *setup* says which, as
	Podman says it: "container ID is already connected to network NAME".

A fixed MAC address on a network that is not macvlan, other than the one
made from the container's IPv4 address on a bridge network, a malformed one
or a group address, interface options, a port with no machine port or the
protocol *sctp*, more than one address of a family for a container
	A bridge segment has no link layer to give an address to, and a space
	publishes TCP and UDP ports of the machine's by number.

More than 8 networks for a container
	A space has 8 places.

A network that is up with other subnets than Podman holds for it
	The kernel refuses to open it. The error names the subnets Podman
	asked for only; the kernel does not tell a live segment's, which
	*hull network list* shows.

A name server that is told to ask its own gateway
	A DNS server of a network or of a container that is the gateway of the
	network would have *hull-dns* ask itself.

# EXIT STATUS

0 when the command did its work, 1 when it did not, with the JSON error on
the standard output.

# SEE ALSO

*hull-dns*(8), *hull*(1), *radix-network*(2), *radix-network-space*(2),
*radix-containers*(7)
