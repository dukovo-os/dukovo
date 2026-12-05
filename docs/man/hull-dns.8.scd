hull-dns(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hull-dns - answer the names of the containers on a Podman network

# SYNOPSIS

*hull-dns* *--config* _folder_ [*--foreground*] [*--resolver* _address:port_]++
*hull-dns* *--version*

# DESCRIPTION

hull-dns is the name server Podman starts in the place of aardvark-dns
0.x, through *hull-network*(8), which Podman runs as netavark. A container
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
ends it with status 1 and the reason; when the files are read again, the
other networks go on being served and the reason is said on the standard
error, which nobody reads once the program is in the background. When the
program ends, port 53 of every gateway goes back to the
machine's resolver.

Unless *--foreground* is given, the program goes to the background once
every network is served, and the process that started it waits for that:
what could not be done is its standard error and its exit status 1. Its
process number is in *aardvark.pid* in the folder. SIGHUP reads the files
again, and SIGTERM ends it.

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
fewer than four columns. It is the only line of the file of the same name
in *.segments*. A file with no segment file, or that cannot be read, is
told on the standard error and passed over, and so is a file with no
container on it. A name that is not safe in a file (an empty one, or one
with a comma, a space or a newline) is never written.

# ANSWERS

A name of a container on the network, or an alias, with or without
*.dns.podman* and in any case, is answered with that container's addresses
and a time to live of 60 seconds: the A records of its IPv4 addresses and
the AAAA records of its IPv6 ones, as the question asks. A name the network
holds with no address of the type asked is answered with no records and no
error. PTR questions about a container's address are answered with its
names and the *.dns.podman* name of each.

Every other question is relayed, with the number it came with and in the
protocol it came in, to the servers of the container that asked, or else the
network's, or else the machine's resolver at 127.0.0.53 port 53 (or the
address *--resolver* gives). The relay uses the program's own network,
never the space that serves. A server that gives no answer in two seconds is
followed by the next one, and a question no server answers is answered
with SERVFAIL. A name of another network is not an answer of this one: it
goes on as the others do.

Over UDP an answer is cut at the size the client says it takes, 512 bytes
if it sends no EDNS record, and marked truncated, so that it asks again
over TCP, where the answer comes whole with the length in front of it, as
DNS over TCP has it. At most 64 questions wait for a server at once, and
16 TCP clients are served at once; one more is dropped.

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
What it says goes to its standard error, not to the syslog, and stops once
it has gone to the background.

# EXIT STATUS

0 when the program was told to end, or went to the background; 1 when the
folder cannot be read, a network cannot be served, or the command line is
wrong.

# SEE ALSO

*hull-network*(8), *hull*(1), *resolved*(8), *radix-network-space*(2),
*radix-containers*(7)
