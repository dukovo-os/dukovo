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
is a network space (*radix-network-space*(2)) that takes a place on its
network's segment, at the address Podman's address assignment chose, and
has its ports published on the machine. The segment's gateway is the first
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

# COMMANDS

*create*
	Reads the network Podman describes, with what is used already and the
	pools to take subnets from, and writes the network complete: the
	interface name, the subnets with their gateways, the creation time and
	*host-local* as the address assignment. See NETWORKS.

*setup* _netns_
	Puts a container on its network. _netns_ is the container's network
	namespace as a container runtime names it, */proc/*_pid_*/ns/net*,
	where _pid_ is the container's process. The options name one network.
	The steps are these, in this order, and a step that fails takes the
	ones before it back, the last first:

	- The container's network space is opened through the path. It must
	  have no place on a segment.
	- The space is given a place on the network's segment, at the
	  addresses in *static_ips*, or the next free host of a family with
	  none.
	- Each port of *port_mappings* is published: one publication for each
	  port of a range and each protocol, on the address in *host_ip* or,
	  for none or all zeros, on all the machine's.
	- For a network with DNS enabled, the container's line is put in the
	  name server's file, and *hull-dns*(8) is told to read it, or started
	  if it is not running.

	It then writes the network's *StatusBlock*: the interface, with the
	container's address and the gateway of each subnet, its MAC address,
	the gateways as the name servers (with DNS, and also without DNS when
	the container asked for no servers) and *dns.podman* as the search
	domain, with DNS only. Without DNS, the servers the container asked for
	are the answer. A container that publishes more than 64 ports is refused,
	for a space publishes 64 and each port of a range counts.

*teardown* _netns_
	Unpublishes the container's ports, takes it off its segment, and
	removes its line from the name server's file, which is read again. The
	places are taken off only for the place that *setup* made: the same
	segment and an address Podman gives, so that a space that has another
	place (a process number that was reused) is left alone. A space that is
	gone (the container ended) is no failure: its places went with it, and
	only the names are removed. Each step is tried whatever
	the one before it did, and the first failure is the answer.

*update* _network_ *--network-dns-servers* _list_
	Makes the comma separated _list_ the servers the network's name server
	asks about names it does not hold, in the file of _network_, and has
	the name server read it. A network with no container on it has no file
	and keeps nothing.

*--version*
	Writes the program's name and version on one line, which *podman info*
	shows.

# NETWORKS

*create* takes the driver *bridge* and a name Podman has checked, and
fills in, as netavark does:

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

# THE MAC ADDRESS

A network space has no link layer, so there is no hardware address to
give. Podman wants one to show, and *setup* makes one from the container's
IPv4 address, as the CNI plugins do: *0a:58* and the four bytes of the
address, as in *0a:58:0a:59:01:07* for 10.89.1.7. The first byte has the
locally administered bit and not the multicast one. No frame carries it, and
a program that reads it learns nothing a program that reads the address
does not.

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

*macvlan* and *ipvlan*
	"A container network on Dukovo is a segment of your own." They share
	a card's link layer, which a segment has none of. Other drivers are
	plugins that would be run, and none is.

*internal* networks
	A segment's members reach the machine's network through the gateway.

Bridge options (*mtu*, *vlan*, *mode*, *isolate*) and routes
	A segment has no link to set up, and the gateway's route only.

The *dhcp* and *none* address assignments
	Podman's *host-local* assignment gives each container an address, and
	a container on a segment has one.

More than one subnet of a family
	A segment has one prefix of each.

A subnet whose prefix a segment cannot have
	An IPv4 prefix from 1 to 30 bits, an IPv6 one from 1 to 120.

A container on two networks
	A network space has one place on a segment, and *setup* of a container
	that has one says which. (Podman refuses the second network before it
	asks.)

A fixed MAC address (*static_mac*), interface options, a port with no
machine port or the protocol *sctp*, more than one address of a family
for a container
	There is no link layer to give an address to, and a space publishes
	TCP and UDP ports of the machine's by number.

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
