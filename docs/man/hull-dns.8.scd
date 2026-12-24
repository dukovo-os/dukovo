hull-dns(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull-dns - answer the names of the containers on a Podman network

# SYNOPSIS

*hull-dns* *--config* _folder_ [*--network* _name_] [*--foreground*] [*--resolver* _address:port_]++
*hull-dns* *--version*

# DESCRIPTION

hull-dns is the name server Podman starts in the place of aardvark-dns
0.x, through *hull-network*(8). A container
on a network that has DNS enabled finds the other containers on it by their
names and aliases, at the network's gateway address, port 53. It is not a
command for a person to run.

It reads the folder *--config* names (Podman's *aardvark-dns* folder in its
network run folder) and, for each network that has a container on it, makes
a network space of its own, takes the name server's place on the network's
segment with *serve_names* (*radix-network-space*(2)), and answers on port
53 of each of the gateway's addresses, over UDP and over TCP, from that
space. The kernel carries to it what members of the segment send to the
gateway's port 53; any other port of the gateway still reaches the machine.
A segment has one name server: if another program holds it, that network
cannot be served. When the program starts, a network that cannot be served
ends it with status 1 and the reason, if *--network* names that network;
a problem of another network is left to its own request. When the files
are read again, the other networks go on being served, and the reason of a
network is the answer to the request that asked for it (see RELOADING).
When the program ends, port 53 of every gateway goes back to the
machine's resolver.

Unless *--foreground* is given, the program goes to the background once
every network is served, and the process that started it waits for that:
what could not be done is its standard error and its exit status 1. After
that the program says what it has to say through the log service, as
*hull-dns*, and its standard descriptors are the null device. A second
program for the same folder is refused: the program holds a lock on
*aardvark.pid* in the folder, which has its process number, for as long as
it runs, so that a file left by a program that ended is no proof of one
that runs. SIGTERM ends it and removes the file.

# RELOADING

SIGHUP reads the files again. *hull-network*(8) makes a request first: a
file *.reload-*_pid_ in the folder, which has the network's name, and then
sends the signal. The program lists the requests before it reads the
files, serves the networks, and writes to *.reply-*_pid_ the reason a
network could not be served, or an empty file, for each request it saw;
*hull-network* waits for that for ten seconds. A signal that comes while
the files are being read is not lost: the requests it stands for are
answered by the next reading. A program that finds no network with a
container takes the lock on *.lock*, reads the files again and, if there
is still none, ends. One that is started again when a container comes.

# FILES

The files are aardvark-dns's, so that what is known about them holds. In
the folder, one file for each network, named for it:

```
GATEWAY[,GATEWAY6] [SERVER,...]
ID IPV4[,IPV4...] IPV6[,IPV6...] NAME[,ALIAS...] [SERVER,...]
```

The first line is the gateway's addresses and, if the network has any, the
servers that questions about other names go to. Each other line is a
container: its ID, its IPv4 and IPv6 addresses (an empty list is left
empty), its name and aliases, and the servers it asks. A file is written
whole to a name of its own and renamed, under a lock on *.lock* in the
folder, by *hull-network*(8); the server reads it without the lock.

A segment's name is not a line of the file, since aardvark-dns reads every
line after the first as a container and refuses the file for one with
fewer than four columns. It is the first line of the file of the same name
in *.segments*, and the lines after it are the network's prefixes, one on
each, and the line *internal* for an internal network, which the program
makes the segment's with: the gateways in the file
must be the first hosts of those prefixes, or the network is refused. A file with no segment file, or that cannot be read, is
told on the standard error and passed over, and so is a file with no
container on it. A name that is not safe in a file (an empty one, or one
with a comma, a space or a newline) is never written.

# ANSWERS

A name of a container, or an alias, with or without *.dns.podman* and in
any case, is answered with that container's addresses on the networks it
shares with the client, and a time to live of 60 seconds: the A records
of its IPv4 addresses and the AAAA records of its IPv6 ones, as the
question asks. The program reads the files of all the networks and finds
the client by the address the question came from, which is the address of
one of its places, so a container on two networks is known on both, as
aardvark-dns finds it. A container the client shares no network with is no
name of these: the question goes on as one about any other name does. A
client whose address no file lists is taken to be on the network of the
server that was asked. A name the networks hold with no address of the
type asked is answered with no records and no error. PTR questions about
the address of a container on a network the client is on are answered,
with a time to live of 0 and the names as the files have them (without
*.dns.podman*), but only for a client that is a container of a network;
any other is relayed. A question for a name that ends in *.dns.podman* and
that the client's networks do not hold is answered with NXDOMAIN and never
relayed. For a client on internal networks alone nothing is relayed: every
name those networks do not hold is answered with NXDOMAIN, whatever servers
a network or the container names. A client that is on another network too
has its questions relayed by the name server of each of its networks, as
aardvark-dns relays them, since its resolver may ask any of them.

Every other question is relayed, with the number it came with and in the
protocol it came in, to the servers of the container that asked, or else
those of its networks that are not internal, or else the machine's resolver
at 127.0.0.53 port 53 (or the
address *--resolver* gives). The relay uses the program's own network,
never the space that serves. The servers share five seconds: each has that time divided
by their number, and then the next one is asked, and a question no server answers is answered
with SERVFAIL. A name that no network holds goes on as the others do.

Over UDP an answer is cut at the size the client says it takes, 512 bytes
if it sends no EDNS record, and marked truncated, so that it asks again
over TCP, where the answer comes whole with the length in front of it, as
DNS over TCP has it. At most 64 questions wait for a server at once, 16 of
them from one address, and 16 TCP clients are served at once, 4 from one
address; one more is dropped.

# LAN NETWORKS

A network of the drivers *macvlan* and *ipvlan* has no name server and no
file: its containers are not served and their names are not known to any
other. Their resolvers are those of the machine's LAN, from its DHCP
server or the container's own options.

# OPTIONS

*-c*, *--config* _folder_
	The folder of the files. Required.

*-f*, *--foreground*
	Stay in the foreground. The pid file is still written.

*--resolver* _address:port_
	The machine's resolver, for a network and a container that name no
	server. The default is 127.0.0.53:53.

*--version*
	Print the program's name and version and end.

# DIFFERENCES FROM AARDVARK-DNS

There is no *--port*: the port is 53, at the gateway, in the network's own
space. A network is served only if its segment can give the name server's
place: a network whose file names a segment that does not exist, or that
another program serves, is refused with the reason. The program does not
bind addresses of the machine, and it does not read *NETAVARK_DNS_PORT*.
What it says goes to its standard error until it has gone to the
background, and to the log service after that, not to the syslog.

# EXIT STATUS

0 when the program was told to end, or went to the background; 1 when the
folder cannot be read, a network cannot be served, or the command line is
wrong.

# SEE ALSO

*hull-network*(8), *hull*(1), *resolved*(8), *radix-network-space*(2),
*radix-containers*(7)
