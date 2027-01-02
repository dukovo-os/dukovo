linuxd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

linuxd - answer the calls and files a Linux program asks of what the kernel does not have

# SYNOPSIS

*linuxd serve* [*--again*] [*--container*]

# DESCRIPTION

linuxd is the server beside a Linux program. *linux*(1) starts one for
each program it runs, as the person who ran it, in their own root and with
no view of its own, and ends it when the program ends. For an app its root
holds only what every app sees of the system, and the processes of that run
of the app (ADR 1481). Nobody runs it by
hand: it takes what it serves from the descriptors and the slot *linux*
gives it, and fails without them.

The Linux table the kernel serves a Linux program with (*radix-linux*(7))
ends each call in a method of the program's own capabilities. Some of
what Linux programs ask has no such method: the files of _/proc_ and
_/sys_ that describe the program and the machine in Linux's formats, the
netlink sockets that list the network interfaces, and the few calls that
tell a program what system it runs on. linuxd answers those. It holds no
authority the person does not: it reads _/processes_ and _/kernel_ as
them, and a program sees of another process only what the person's own
access shows.

linuxd serves two things, and in a container (*linuxd serve --container*,
below) shows them as the container sees them.

*The forwarded calls.* The program's slot 57 (*SLOT_LINUX*) holds the
send end of an endpoint, and linuxd's holds the receive end. A call the
kernel's table does not know, a *socket* of a family the kernel does not
have, a socket call on a descriptor that is no socket of the kernel's, and
an interface *ioctl*, go there as a message with the call's number and six
arguments (*radix-linux-call*(2)). Three threads of linuxd receive them. Each
takes a capability to the call, which reaches the program's memory and
descriptors for as long as the call lasts, and replies with Linux's
result. The threads take them in the last six of the 256 slots a
program starts with, clear of the slots *radix-startup*(2) gives a
meaning, so linuxd lowers its own descriptor limit to 186. A call that
would wait is answered as a non-blocking one is, so that no program
holds a thread of linuxd. The calls linuxd answers are:

- *socket* of *AF_NETLINK*, and the socket calls on the sockets it makes
  (*connect*, *bind*, *getsockname*, *getpeername*, *sendto*, *sendmsg*,
  *recvfrom*, *recvmsg*, *shutdown*, *setsockopt* and *getsockopt*);
- *ioctl* of the interface requests *SIOCGIFNAME*, *SIOCGIFFLAGS*,
  *SIOCSIFFLAGS*, *SIOCGIFINDEX* and *SIOCGIFTXQLEN*, on a socket (NETLINK,
  below), and ENOTTY for any other request that reaches it;
- *personality*, which answers 0 to a question about the persona and to
  *PER_LINUX*, and EINVAL to any other;
- *socket* of any other family the kernel has not: EAFNOSUPPORT.

Any other number is ENOSYS, as it is for a program with no linuxd.

*The filesystem.* The connection of _/devices/fuse_ that *linux* gave it
is the kernel's link to a filesystem linuxd serves (*radix-directory*(2),
*serve_fuse*). The program's view holds its _proc_ folder at _/proc_ and
its _sys_ folder at _/sys_.

# /proc

_/proc/self_ leads to the asking process and _/proc/thread-self_ to the
asking thread, and each process of yours (for an app, each of its own) has a
folder with Linux's *cmdline*, *comm*,
*environ* (of the program's own processes), *status*, *stat*, *statm*,
*maps*, *mounts*, *mountinfo*, *cgroup*, *limits*, *oom_score_adj*,
*exe*, *cwd*, *root*, *fd* and *task*. The kernel answers the program's
own links in _/proc_ itself (*radix-linux*(7)), so linuxd's are for other
processes and for what a path met part way through leads to. The top
level has *cpuinfo*, *meminfo*, *stat*, *loadavg*, *uptime*, *version*,
*filesystems*, *mounts*, *swaps*, *net* and the files of *sys*:
_kernel/_ (*ostype*, *osrelease*, *version*, *hostname*, *domainname*,
*pid_max*, *threads-max*, *ngroups_max* and _random/_), _vm/_, _fs/_ and
_net/_. The text is from _/processes_, _/kernel_ and the call's own
process (*radix-proc*(5), *radix-processes*(7)), in Linux's formats, so
that *ps*, *top*, *free* and the language runtimes that read them find
what they look for.

*Owners, modes and who may look.* The files of a process are its user's
and group's, with Linux's modes, but that those Linux lets their owner
write are 0444, as linuxd takes no write of them: *comm*, *oom_score_adj*
and in a container *uid_map*, *gid_map* and *setgroups*, which the kernel
takes for a process's own (*radix-linux*(7)). A process's *maps* and
*environ* open, and its *exe*, *cwd*, *root* and the links of *fd* lead
somewhere, only for a process that may look into it: by Linux's check for
_/proc_ (*ptrace*(2) of Linux, *PTRACE_MODE_READ_FSCREDS*), its own
user's, or one with CAP_SYS_PTRACE; for others they are EACCES. Outside a
container every program linuxd answers acts for the person who runs it, so
that is every process of theirs that has a folder, and for root every
process. The check is
made at each read, not at the open alone: a file one process opened and
handed to another that may not look is EACCES there too. Linux's rule for a
program that may not be dumped (*PR_SET_DUMPABLE*) is not kept, and *stat*
gives the addresses in it as 0 to everyone.

*What a read gives.* A program that reads a file of _/proc_ or _/sys_ from
its start has the text made for it then, and reads the rest of that text,
whoever else has the file open or reads it. linuxd keeps at most 4 MiB of
texts that programs are in the middle of, and 3 MiB for one program; past
that, the one that keeps the most loses its oldest and goes on in one made
again. A file of the
kernel's of more than 3 MiB, as the *maps* of a process with some forty
thousand mappings is, is ENOMEM.

*The network.* _/proc/net_ leads to _self/net_, and each process's folder
has a *net* folder of *dev*, *route*, *tcp*, *udp*, *tcp6*, *udp6*,
*if_inet6* and *ipv6_route*, in Linux's formats. They are the kernel's
_/processes/_*n*_/net_ files of the network space that process is in
(*radix-proc*(5), ADR 0638): a process in a network space of its own shows
its *lo*, a line for each of its places (*eth0*, *eth1* and so on, up to
eight, ADR 0943) and its own sockets, and one in none shows the machine's,
as _/processes/net_ does. A place's line of *dev* counts the bytes and
packets its sockets sent and received, the errors and the drops, and
*route* and *ipv6_route* list each place's network, its default route
with the metric the network gave it and each static route, so that two
networks show two defaults with two metrics.

_/proc/sys/net/ipv4_ has four files, *ip_forward*, *ping_group_range*,
*ip_unprivileged_port_start* and *ip_local_port_range*, that are the
settings (*radix-network-space*(2), *setting*) of the network space of the
process that reads them, made again at each read, so that two programs in
two spaces read their own. A process in none reads what Linux shows a
machine that does not forward: *0*, *0 2147483647*, *1024* and *49152
65535*. The files are root's and 0644. A write takes one line, which
replaces the setting, as *echo 1 > ip_forward* does (the open's *O_TRUNC*
cuts nothing): EINVAL for a value the setting does not take, or an empty
one, and EACCES for a process in no space, whose settings are the kernel's,
and for any other file of _/proc/sys_, which are all read-only. Whether the
writer may is the file's mode: only root of the container's user map does,
where Linux also lets a process that has CAP_NET_ADMIN.

The mounts a program sees in _/proc/mounts_ and _/proc/self/mountinfo_
are the ones *linux* put in its view: _/usr_ as *linux-base*, _/proc_ as
*proc*, _/sys_ as *sysfs*, _/tmp_ as *tmpfs*, and each folder of yours as
*dukovo*. *linux* writes them, in _/proc/mounts_'s format, to a file in
its private folder and gives linuxd its path in *LINUXD_MOUNTS*. Without
the variable there is one line, for _/_.

A process's _oom_score_adj_ is 0, or in a container the
_process.oomScoreAdj_ of its _config.json_, which *hull*(1) gives linuxd
in *LINUXD_OOM_SCORE_ADJ*. It is kept and shown: the kernel's
out-of-memory policy stops whole domains, by their class and size, and
reads no score.

# /sys

_devices/system/cpu_ (*online*, *possible*, *present*, *kernel_max*, and
each processor's folder with its topology and, where known, its frequency),
_class/net_ (each interface's *address*, *mtu*, *operstate*, *ifindex*,
*flags*, *type* and *carrier*, and in *statistics* its *rx_bytes*,
*rx_packets*, *rx_errors*, *rx_dropped* and the four *tx_* ones; for a
process in a network space the interfaces are the space's, below),
_fs/cgroup_, a read-only version 2
hierarchy of one group whose *cgroup.controllers* name *cpu memory
pids* and whose limits say *max* (a container's is its resource domain,
below), and _kernel/mm/transparent_hugepage/enabled_.

# IN A CONTAINER

Hull starts *linuxd serve --container* for a container (ADR 0635),
where *linux run* starts the plain one. It finds six more things:

- in slot 59 (*SLOT_NUMBERS*), the container's number space
  (*radix-number-space*(2));
- in slot 60 (*SLOT_USERS*), its user map (*radix-user-map*(2));
- in slot 61 (*SLOT_HOST*), its host name (*radix-host-name*(2));
- in slot 56 (*SLOT_DOMAIN*), a capability to its resource domain with
  the read right, for the cgroup files (*radix-resource-domain*(2));
- as its _/processes_, the view of the domain's processes
  (*resource_domain processes*);
- on descriptor 5, the control socket (CONTROL SOCKET, below); a
  linuxd Hull gave none runs without the thread that serves it.

It fails with status 2 if one of the four slots is empty. linuxd runs in
the container's domain, so its memory counts with the container, and in
the machine's number space, so that it is never among the container's
processes. In a container that has used up its memory limit linuxd goes
on: the domain's server may go up to 16 MiB past the limit
(*radix-resource-domain*(2), *set_server*), and what a container can make
it keep, the texts being read and the answers its netlink sockets hold, is
bounded below that. It runs five threads there: the filesystem's, the control
socket's and the three that answer calls, which the domain's thread limit
has room for beside the container's own. Its worker slots are 250 to
255, clear of slots 56 to 61.

*Numbers.* Every process and thread number linuxd shows is the number
in the container's number space, and every number it is given is taken
back to the machine's through the same space. _/proc_ lists only the
container's processes. A process the view lists that has no number in
the space, which is linuxd itself, is left out, and so is a process
whose number the reader gives that the space does not hold (ENOENT).
_/proc/self_ and _/proc/thread-self_ lead to the asker's numbers in the
space, and are ENOENT for an asker with none. In *status*, *Tgid*,
*Pid*, *PPid*, *NStgid*, *NSpid*, *NSpgid*, *NSsid*, and in *stat* and
_task/_, the numbers are the space's; a parent, process group or
session outside the space is 0, as *getppid* answers. A call linuxd
answers (a netlink socket's port) uses the caller's number in the
space.

*Owners.* The files of a process are owned by its effective user and group
in the container's user map (*radix-user-map*(2), *look*), as *Uid* and
*Gid* in *status* say beside its real and saved ones: a server that
became user 33 there is 33's to *ps* and *pkill -u*. Who may look into a
process (above) is by those ids too, so that a user of the container sees
nothing of root's processes but what everyone does. A process that has not
taken the map yet shows the id the map gives its real user and group, or
65534, and is only its own to look into.

_/proc/_*n*_/uid_map_, _gid_map_ and _setgroups_ show the map: each
range on a line, its inside id, outside id and count each right-aligned
in 10 columns, as Linux writes them; *setgroups* says *allow* where the
map has groups and *deny* where it has none. A process outside a container
has none of the three files.

_/proc/sys/kernel/hostname_ and _domainname_ read the host name object.
They are read-only: *sethostname* and *setdomainname* are the Linux
table's (*radix-linux*(7)).

_/sys/fs/cgroup_ is the container's resource domain as a cgroup
version 2 group, from *resource_domain*'s *info*, *usage* and *io* and
the processes the view lists:

[[ *File*
:[ *Contents*
|  *cgroup.controllers*, *cgroup.subtree_control*
:  *cpuset cpu io memory pids*
|  *cgroup.procs*, *cgroup.threads*
:  the container's processes and threads, by their numbers in its space
|  *cgroup.type*
:  *domain*
|  *cgroup.events*
:  *populated* (1 while the container has a process) and *frozen* (1 while
   every thread of the container waits because it is paused, else 0)
|  *cgroup.freeze*
:  1 once *hull pause* has asked for the container to be paused, else 0;
   read-only, as the container is paused from outside
|  *cgroup.stat*
:  no descendants
|  *memory.current*, *memory.peak*
:  the pages charged to the domain, now and at most, in bytes
|  *memory.max*
:  the limit in bytes, or *max*
|  *memory.events*
:  *max*, the charges the limit refused; *oom* and *oom_kill*, the times the
   out-of-memory policy stopped the domain
|  *pids.current*, *pids.max*
:  the domain's threads, and its thread limit or *max*, both without
   linuxd's own five threads
|  *cpu.weight*
:  the domain's CPU weight
|  *cpu.max*
:  the quota and the period in microseconds, *max* for a domain with no
   quota (*max 100000*)
|  *cpu.max.burst*
:  the burst in microseconds
|  *cpu.idle*
:  1 for a domain that runs only where no other wants the CPU, else 0
|  *cpu.stat*
:  *usage_usec*, *user_usec* and *system_usec* of the domain's threads,
   those that ended too; and while the domain has a quota, *nr_periods*,
   *nr_throttled*, *throttled_usec*, *nr_bursts* and *burst_usec*
|  *cpuset.cpus*, *cpuset.mems*
:  the CPUs and memory nodes the domain was given, as lists (*0-3*,
   *0,2*); empty while it was given none
|  *cpuset.cpus.effective*, *cpuset.mems.effective*
:  those its threads may use
|  *io.weight*
:  *default* and the disk I/O weight
|  *io.max*
:  one line for device *0:0*, which stands for every disk, with the rates
   the domain keeps to, and nothing while it has none
|  *io.stat*
:  one line for *0:0* with the bytes and requests the domain has read and
   written, and nothing before it has used a disk

Writing any of them is refused (EACCES), even by the container's root:
limits change from outside, with *hull update*, and the container is
paused and resumed with *hull pause* and *hull resume*.

# NETLINK

A netlink socket of the *NETLINK_ROUTE* protocol is a file of linuxd's
filesystem, in a folder no one lists, which linuxd opens and gives to the
program as the descriptor *socket* returns. The file and its folder are
linuxd's own, mode 0600 and 0500, in a container too, and no program's
view reaches them. It answers the dump requests
*RTM_GETLINK*, *RTM_GETADDR* and *RTM_GETROUTE*, and an *RTM_GETLINK* for
one interface by number or name (ENODEV for one it has not), which is what
*getifaddrs*(3), Go's *net.Interfaces* and Node's *os.networkInterfaces*
read; any other request to get gets an *NLMSG_ERROR* of EOPNOTSUPP.
*bind* gives the socket the asking process's number as its port, *recvmsg*
takes the queued answer (*MSG_PEEK*, *MSG_TRUNC* and *MSG_DONTWAIT* work),
nothing queued is EAGAIN, and the socket options *SO_RCVBUF*, *SO_SNDBUF*
and the *NETLINK_\** ones are accepted and remembered. There are no
multicast groups. The answers all sockets hold are at most 1 MiB together:
past that the socket that holds the most loses its own, which its next
*recvmsg* says with ENOBUFS, as it does when an answer finds the socket's
own buffer full. There are at most 1024 sockets open; one more is ENFILE.
The kernel is the only peer: to connect or send to another port or to a
group is EPERM for a socket whose program held no CAP_NET_ADMIN over its
network, and otherwise ECONNREFUSED for a port, while a group has no one
in it.

*Its network.* A program in a network space (*radix-network-space*(2), ADR
0638) has the space's network, as a Linux socket has the network namespace
of the process that opened it. The kernel puts a capability to the space in
linuxd's slot when the socket is made (*radix-linux-call*(2)'s
*network_space*), with the control right if the program held CAP_NET_ADMIN
in its user map, and the socket keeps it. The interfaces and their
addresses are the space's *links*, *lo* and a link for each place it has
on a segment, *eth0*, *eth1* and so on, each with the number, MTU,
addresses and counters the kernel gives it, and for a place on a LAN
segment (ADR 0944) its MAC address, and the routes are the *net/route*
and *net/ipv6_route* of a process in it (*radix-proc*(5)), whichever is
there, so that a socket whose maker has gone still lists them, and lists
none once no process is in the space: each place's
network, its default route and each static route, in the main table, with
the metric the route has, as *ip route* shows them (two defaults with
metrics 100 and 101 for a container on two networks). A place on a
loopback segment has no MAC address. A link keeps its number for as long
as the space lives, and a place that leaves takes its number with it. A
program in no space has the machine's, from _/kernel/class/net_ and
_/processes/net_.

*Changes.* A program that held CAP_NET_ADMIN when it made the socket may
change its space with:

- *RTM_NEWADDR* and *RTM_DELADDR* of an IPv4 or IPv6 address of *lo*, given
  as *IFA_LOCAL* or *IFA_ADDRESS*, at most four with its own two;
- *RTM_NEWLINK* with *IFF_UP* in *ifi_change*, which brings *lo* up or
  down, as *ip link set lo up* does in a space an *unshare* made, whose
  *lo* is down.

A request that works is answered with an *NLMSG_ERROR* of 0 if it asks for
an acknowledgment. The others are an *NLMSG_ERROR* of: EPERM for any
request to change from a program that had no CAP_NET_ADMIN; EINVAL for a
message that is short, an address of the wrong length, a prefix that is too
long or an address that is not a unicast one, and for a request that names
no interface; ENODEV for an interface the space has not; EOPNOTSUPP for
any change to a place's link (*eth0*, *eth1*), whose addresses and state
the segment gives, for a
family that is neither IPv4 nor IPv6, for *RTM_NEWLINK* without *IFF_UP* in
its change mask (an MTU, a name), and for every other request to change
(*RTM_SETLINK*, *RTM_NEWROUTE* and the rest); EEXIST for an address the
link has; EADDRNOTAVAIL for one it has not; ENOSPC for more than four. A
program in no space changes nothing: its request is EPERM, or EOPNOTSUPP
for root, as the machine's network is the kernel's to set (*ip*(8)).

*The interface requests.* BusyBox's *ip* and *ifconfig* and musl's
*if_nametoindex*(3) and *if_indextoname*(3) ask for an interface by
*ioctl* on a socket, not by netlink. linuxd answers five requests, on a
socket of the kernel's (*AF_INET*, *AF_INET6* or *AF_UNIX*) or a netlink
socket of its own, from the links its netlink sockets list, the program's
space or the machine, so that the two agree. The program gives a *struct
ifreq* of 40 bytes, whose name is at most fifteen bytes, the sixteenth
being taken as a NUL, and has the whole record back with the answer in it:

- *SIOCGIFNAME*, the name of the interface that *ifr_ifindex* numbers;
- *SIOCGIFINDEX*, the number of the interface *ifr_name* names;
- *SIOCGIFFLAGS*, its flags in *ifr_flags*, the low sixteen bits of those
  *RTM_GETLINK* gives (*IFF_UP*, *IFF_LOOPBACK*, *IFF_RUNNING* and the
  rest);
- *SIOCGIFTXQLEN*, its transmit queue length in *ifr_qlen*, 1000, as
  *IFLA_TXQLEN* says;
- *SIOCSIFFLAGS*, which brings it up or down by *IFF_UP* of *ifr_flags* as
  *RTM_NEWLINK* does, ignoring the other flags, with the same errors: EPERM
  for a program that did not hold CAP_NET_ADMIN in its user map and for one
  in no space, whether or not the flags would change and before the
  interface is looked for, as Linux checks it first, and EOPNOTSUPP for
  a place's link (*eth0*, *eth1*).

The others are ENODEV for an interface that the links do not have, EFAULT
for a record that is not wholly in the program's memory, EBADF for a
descriptor that is not open, and ENOTTY for one that is no socket. A program
that has no linuxd, as one run from a shell by its name has none, gets
ENOTTY of all five.


# CONTROL SOCKET

In a container, descriptor 5 is a connected stream socket whose other end
the container's keeper holds (ADR 0952). A thread of linuxd's own reads
one request from it at a time and writes one answer, each one line of
JSON:

```
{"request":"describe"}
{"ok":true,"state":{"version":1,"netlink":{"last":3,"sockets":{"1":{...}}}}}

{"request":"adopt","state":{"version":1,"netlink":{...}}}
{"ok":true}

{"ok":false,"error":"this linuxd has made netlink sockets already"}
```

*describe* gives linuxd's state and changes nothing: the number the last
netlink socket was given, and each open socket by the number in its file's
name, with its port, groups, options, queued answers, the list it is
giving out and the number in the container of the process that made it.
*hull checkpoint* asks for it once the container is frozen and settled,
and keeps it in the image as _linuxd.json_. *adopt* takes such a state
back, all of it or none, in a linuxd that has made no socket yet, and
refuses a state of another version or a socket it cannot make, naming the
socket; *hull restore* gives the image's state to the new linuxd once the
container's processes are made and before any of them runs. A restored
socket takes the network space of the first process that calls on it;
the call fails with EPERM if the caller's right to change that space is
not the one the socket had, and with ENETDOWN if the caller is in no
space. A request that is not one is answered with its error; one longer than 128
MiB is refused and ends the service.

The keeper holds its end for as long as it runs. When that end closes, the
keeper has ended before its container, and nothing else could end what is
left: linuxd kills every process of its own resource domain, which is the
container's, but itself, says so on its standard error (the container's
_keeper.log_), and exits 1. A container whose number space the container
joined is in a domain of its own and goes on. Where a process still runs
after 5 seconds, linuxd names it by its number on the machine and exits all
the same.

# STARTING AND STARTING AGAIN

*linuxd serve* finds the connection on descriptor 3, the filesystem's root
on descriptor 4, and the endpoint in slot 57 (and in a container the
control socket on descriptor 5), and writes its messages to the standard
error, which is the terminal's. It serves until the filesystem ends, which
is when the program's last process has gone and the kernel lets go of the
mount, and exits 0.

*linuxd serve --again* is how *linux* starts it when the one before ended
while the program runs: the connection is the same and its filesystem is
the same, so the session takes it up where it was and does not wait for
the kernel's first message, and the numbers that name each file in it are
the ones the kernel already holds, derived from the file's path and the
process's number and not counted in the order files are met. *linux*
starts it again at most 5 times in a minute (*linux*(1), LINUXD); a call
made while it is not there waits in the endpoint for a thread to receive
it. What the one before had read from the connection and not answered is
asked again: linuxd first tells the kernel to (FUSE's
*FUSE_NOTIFY_RESEND*), and what cannot safely be done twice, a write, fails
with EIO for the program that asked (*radix-directory*(2), *serve_fuse*).

When *linux*, or a container's keeper (*hull*(1)), gives linuxd up, it
closes the connection, so that _/proc_ and _/sys_ fail with ENOTCONN, and
answers the endpoint with ENOSYS itself.

# EXIT STATUS

0 when the filesystem ended, 1 when it stopped on an error, which it
writes first, and 2 for a command line that is not *serve* with *--again*
and *--container* or either, and for *--container* without the slots
above.

# FILES

_/system/commands/linuxd_
	The program.

_/tmp/.linux-PID/mounts_
	The mounts _/proc/mounts_ shows, while the program runs.

# SEE ALSO

*linux*(1), *radix-linux*(7), *radix-linux-call*(2), *radix-directory*(2),
*radix-proc*(5), *radix-processes*(7), *radix-number-space*(2),
*radix-user-map*(2), *radix-host-name*(2), *radix-resource-domain*(2),
*radix-network-space*(2), *ip*(8)
