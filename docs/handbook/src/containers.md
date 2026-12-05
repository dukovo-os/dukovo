<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Containers

Dukovo runs OCI containers, the kind Docker and Podman run, without
needing root. The program that does it is Hull. It takes the command line
of runc, the usual OCI runtime, so a tool that can be told which runtime to
use can be told `hull`. Podman is the first, and it is the next step of
this work: this chapter is about Hull itself.

A container is a Linux program, or several, run by Dukovo's Linux layer
(see [Linux programs](linux-programs.md)) with a narrower view of the
machine than your own. Hull makes the view, puts the program in it, and
starts it as process 1.

## What Hull is

Hull is the command `hull`, and beside it `hull-monitor`, which Podman
starts in place of conmon to watch each container, keep its log and answer
its attach socket. You do not run `hull-monitor` yourself. The manual pages
are hull(1), hull-monitor(8) and hull-init(8), and radix-containers(7) is
for programmers.

Hull's commands are runc's:

```
hull create [--bundle DIR] [--pid-file FILE] [--console-socket SOCK] ID
hull start ID
hull state ID
hull kill [--all] ID [SIGNAL]
hull delete [--force] ID
hull exec [--process FILE | ARGS...] [--detach] [--tty] ID
hull run [create's options] ID
hull list [--format table|json] [--quiet]
hull update [--resources FILE | --memory N --pids-limit N ...] ID
hull features
hull spec [--rootless] [--bundle DIR]
hull image unpack LAYOUT[:TAG] DIR
```

and `hull network`, Hull's own, for the networks of containers (see [A
container's network](#a-containers-network)).

A container lives in a *bundle*: a folder with a `config.json` that says
what to run and how, and a root folder that holds its files. `hull spec`
writes a `config.json` to start from, the one runc writes for a person
without root.

## Unpacking an image

An image is a stack of layers. `hull image unpack` reads an image in the
OCI layout, a folder with an `index.json` and a `blobs` folder, and makes
one folder for each layer:

```
$ hull image unpack ./busybox:latest /users/alice/containers
```

The word after the colon is the image's tag; leave it out when the layout
has only one image. Each layer becomes a read-only folder in `layers` named
by its chain id, a snapshot of the layer below it with the layer's files
unpacked on top. A second image that starts with the same layers shares
their folders and unpacks only what differs. A container then gets a
writable snapshot of the top layer in `containers`, which is what its
`config.json` names as its `root.path`.

This needs the folder to be on Btrfs, which your home is by default. On
another filesystem Hull says so and stops.

The files in a layer keep their owner and mode in a record, not in the
file: every file really belongs to you, so you can unpack and delete an
image without root, and the container still sees root, `www-data` and the
other owners the image gave its files (see below). Hull checks every
digest and size in the layout, refuses a layer whose files would reach
outside its folder, and removes a layer that fails halfway, so that the
next run starts it again.

`hull image` has no other command yet: it cannot list images or remove one.

## Running one

`hull run` makes the container, starts it, and ends when the container
does. `create` and `start` do the two steps apart, so that you can look at
the container between them with `hull state`. `hull exec` runs another
program in a running container, `hull kill` sends it a signal and `hull
delete` removes it. The container's name is the ID you give.

Hull refuses a `config.json` that asks for something it cannot do, by
name, in a line that starts `config.json:` and names the field, rather than
starting the container with less than the file asked for. A field it can
only take and ignore, such as the root's mount propagation, is accepted and
noted in Hull's log. `hull features` lists what Hull accepts.

## What a container sees

- **Process 1 and numbers of its own.** The container's first program is
  process 1, and the processes in it are numbered from 1. It sees only its
  own processes. When process 1 ends, so does everything else in the
  container.
- **Root and the other users.** The user and group maps in the
  `config.json` give the container its ids. Its files show the owners
  and modes the image gave them, and root in the container may change
  them, but nothing in the container can read or change what you could not.
- **A host name of its own,** which its programs may change, and System V
  shared memory and semaphores of their own.
- **Its own mounts.** A root folder, `/proc` and `/sys` that show the
  container's processes and limits, memory filesystems,
  pseudo-terminals, and the devices every container has (`null`, `zero`,
  `full`, `random`, `urandom`, `tty` and `ptmx`) and any more that its file
  lists, plus the files and folders it was given.
- **Its own limits.** `/sys/fs/cgroup` shows the container's memory,
  threads, CPU weight and disk limits as Linux's version 2 control group
  files do, and `/proc/self/ns` links tell its spaces from the machine's.
  They are read-only: limits change from outside, with `hull update`.
- **Its own seccomp profile.** A `linux.seccomp` object in the
  `config.json` is compiled to the filter the Linux layer takes and is in
  force before the container's first instruction. Podman's default profile
  works.
- **A network of its own, or yours.** A container whose file has a network
  namespace with no path, as `hull spec --rootless` writes it, has a
  loopback and ports of its own and an address on a network it shares with
  the other containers on it (see
  [A container's network](#a-containers-network)). One with no network
  namespace in its file shares your network.
- **Namespaces it makes itself.** A program in a container may make user,
  mount, host name, System V, process number, control group and network
  namespaces with `unshare`, join them with `setns`, and change its own
  mounts with `mount`, `umount2`, `pivot_root` and `chroot`, as on Linux,
  within what its capabilities in the container allow (see
  [Containers in a container](#containers-in-a-container)).

## A container's network

A container with a network namespace in its `config.json` and no `path` on
it, which is what `hull spec --rootless` writes, gets a *network space*: a
network of its own that the kernel makes for it. It has:

- a loopback, `lo`, with 127.0.0.1 and ::1, that no other container and
  not the machine shares, and ports of its own, so that two containers
  each listen on port 80;
- an address on a *network*, a small network of yours that the containers on
  it share, as `eth0`. The network called `default` is 10.88.0.0/16 and
  fd00:88::/64, its gateway is the first address of each (10.88.0.1), and a
  container takes the next free one (10.88.0.2, then 10.88.0.3). Containers
  on one network reach one another by those addresses, directly and not
  through the machine's cards or its firewall;
- the machine, at the gateway (see below), and the rest of the network
  through the machine, as your own programs reach it.

A network is yours alone: another person's containers cannot reach yours,
and cannot open a network of the same name, which is theirs. A network's
addresses are free again when its last container goes.

`hull network create` makes another network, with prefixes of its own if
you give them, and `hull network list` shows them:

```
$ hull network create --subnet 10.89.0.0/24 lab
$ hull network list
NAME        SUBNET         SUBNET6
default     10.88.0.0/16   fd00:88::/64
lab         10.89.0.0/24   fd00:88::/64
```

A container joins the network that the annotation
`org.dukovo.hull.network` in its `config.json` names, and `default` if
there is none:

```json
"annotations": {
	"org.dukovo.hull.network": "lab"
}
```

`hull state` says where a container is, in a `network` object with the
network's name and the container's IPv4 and IPv6 addresses, and `hull
network inspect lab` lists the containers on a network with theirs.
`hull network connect lab web` puts a container on a network, as
`hull network disconnect lab web` takes it off, and
`hull network connect --ip 10.89.0.10 lab web` picks the address. A
container is on one network at a time: connect it to another after
disconnecting it from the one it is on. `hull network remove lab` removes a
network no container is on.

The program in the container sees it as it would on Linux: `ip addr`
lists `lo` and `eth0` with the addresses above, `/proc/net/tcp` lists its
own sockets and no other's, and `/proc/self/ns/net` names a network space
that differs from the machine's and from every other container's.

A container's `linux.sysctl` may set `net.ipv4.ip_forward`,
`net.ipv4.ip_local_port_range`, `net.ipv4.ip_unprivileged_port_start` and
`net.ipv4.ping_group_range` for its own network, whose files in
`/proc/sys/net/ipv4` the container's root may write too. Hull refuses any
other key by name.

### Publishing a port

A container's port is reached from outside by *publishing* it: the
machine's port takes what comes to it and gives it to the container's, and
the program in the container sees the address of whoever connected, not the
machine's. In the bundle, in the annotation `org.dukovo.hull.ports`, a
comma-separated list of `HOST:CONTAINER`, with `/udp` for UDP and TCP
otherwise:

```json
"annotations": {
	"org.dukovo.hull.ports": "8080:80,8053:53/udp"
}
```

or for a container that exists, with `hull network publish`, and `hull
network unpublish` to stop:

```
$ hull network publish web 8080:80
$ hull network unpublish web 8080
```

A publish made before the program listens takes effect when it does.
A program on the machine reaches the port at once, at 127.0.0.1:8080 or at
the machine's own address. Other machines do not: a published port is as
closed to them as any port your own programs listen on, until a firewall
rule allows it, and one command does:

```
$ elevate firewall allow tcp 8080
```

You may publish the ports your own programs may listen on: a port below
that range is refused. A container publishes at most 64 ports, and a port of
the machine goes to one container at a time.

### Reaching the machine

The gateway of a network is the machine. A container that connects to the
gateway's address, 10.88.0.1 on `default`, reaches:

- the machine's resolver, at port 53, TCP and UDP, so that a
  `nameserver 10.88.0.1` in the container's `resolv.conf` finds names as
  the machine does;
- any other port on the machine's own address, the first card's: a service
  that listens on every address or on that card answers, and one that
  listens on 127.0.0.1 alone does not (the connection is refused).

Everything else that is not on the network goes out through the machine's
own interface, with its address, routes and firewall rules: a server on the
machine's network sees the machine's address as the peer, and the container
sees its own address in `getsockname`. Nothing is copied on the way, so a
container's connection is one connection, as your own program's would be.
A container has no multicast and no broadcast.

### Containers in a container

A program in a container may make namespaces of its own, as it could on
Linux. `unshare -r` makes a user namespace in which it is root with every
capability, and in it `unshare -m`, `-n`, `-p`, `-i`, `-u` and `-C` make
mount, network, process number, System V, host name and control group
namespaces; without a user namespace, they need CAP_SYS_ADMIN in the
container's own, which a container's usual capabilities leave out. A nested
sandbox such as

```
$ unshare -Urmnpf --mount-proc sh
```

has a process 1 of its own and sees only its own processes in `/proc`; a
loopback of its own, which is down until `ip link set lo up` brings it up,
and no other network; and a view of its own, in which it may `mount --bind`
a folder, mount a `tmpfs` (or `proc`, `sysfs` and `cgroup2`, which show the
container's own), `umount` them, and `pivot_root` or `chroot` into one,
without any change to the container's view. Its `/proc/self/ns/*` links
differ from the container's.

Nothing a container's program does this way reaches more than the
container has. A nested namespace is made below the container's own, and
joining one needs the capability over its owner, which a container's
program has only for its own namespaces and those below them. So `nsenter`
into another container's network space is refused (EPERM), and so is
joining a descriptor of another container's namespace that leaked into
this one. A place that the container's file masks or makes read-only stays
masked or read-only after any mount, bind or `unshare`: `umount` of it is
EINVAL, and a plain `mount --bind` of a folder with such a place beneath it
is too. Hull marks every mount it makes locked for this, as Linux marks the
mounts of a mount namespace copied into a user namespace.

### Joining a process's namespaces

A namespace in `linux.namespaces` may have a `path` of one of your
processes, `/proc/PID/ns/NAME` (`/proc/self/ns/NAME` for hull's own), for
the types `network` (`net`), `pid`, `user`, `uts`, `ipc` and `cgroup`. The
container is then in that process's namespace, as runc does it. A process of
yours that has a network of its own, and its number, are

```
$ unshare --user --net --fork sleep 600 &
$ echo $!
```

and `{"type": "network", "path": "/proc/PID/ns/net"}`, with that number for
`PID`, in `linux.namespaces` puts the container in its network. The network
is then the other process's, so the annotations `org.dukovo.hull.network`
and `org.dukovo.hull.ports` are refused for the container, and `hull
network connect`, `disconnect`, `publish` and `unpublish` refuse it ("the
container shares the network of process PID; change that one's"). The path
must be of a process of yours: another person's is refused. A `mount` path
is refused, with the reason that Hull builds the container's root in the
mount namespace it has and cannot do that inside another process's.

## Limits

A container runs in a resource domain below your own, so what it uses is
counted apart from your other programs (see radix-scheduling(7)). The
fields of `linux.resources` that Hull takes:

| `config.json` | Limit |
| --- | --- |
| `memory.limit` | the most memory the container may use; a process that passes it is ended by the out-of-memory policy |
| `pids.limit` | the most threads |
| `cpu.shares` | the container's CPU weight against other domains, which only matters while the CPUs are busy |
| `blockIO.weight` and `throttle*` | the container's share of disks, and the bytes and requests a second it may read and write |

`hull update` changes them for a running container.

## What is not there yet

- **More than one network for a container, and rules between containers.**
  A container is on one network at a time, and the firewall's rules do not
  apply between the containers of a network.
- **Mount propagation and block devices.** A mount a container makes
  stays where it is made: `MS_SHARED` and `MS_SLAVE` are taken and do
  nothing, and a container cannot mount a disk or a filesystem but
  `tmpfs`, `proc`, `sysfs` and `cgroup2`.
- **A container without a `pid` namespace.** It is refused, as its
  processes are numbered in a space of their own. Joining another process's
  `mount` namespace by its path is refused too.
- **CPU quotas and CPU sets.** The kernel can only weigh containers against
  each other. `linux.resources.cpu.quota`, `cpus` and the like are refused
  by name; so are huge page limits, a limit that turns the out-of-memory
  killer off, RDMA, network classes and priorities, and `linux.resources.unified`.
- **A time namespace,** as the machine has one clock for every container,
  and **SELinux and AppArmor labels,** which Dukovo has no counterpart of.
- **Pause, resume and checkpoint.** `hull pause`, `resume`, `checkpoint`,
  `restore` and `ps` are read and refused with "Hull cannot pause or
  checkpoint a container yet".
- **Logs in the journal.** `hull-monitor` keeps a container's log in a
  file; the `journald` driver is refused until Dukovo has a journal for it.
- **Podman itself, and Linux bundles with services.** They are the next
  step.
- **Some of the OCI runtime-tools' tests.** Hull is checked against the
  Open Container Initiative's own validation tests of a runtime. 27 of the
  58 run and must pass. 31 wait, each for a reason in
  `tools/xtask/src/test/containers-validation.txt`: CPU quota and CPU sets
  (two), huge pages (two), device rules and `net_cls`, which Dukovo has no
  counterpart of (four), the two tests of joining a namespace by its path
  that remain (one makes `unshare` calls without a user namespace, which
  Linux allows only to root, and waits for a run as root; the other removes
  the pid and user namespaces too), AppArmor and SELinux labels
  (two), the root's propagation, which Hull takes and ignores (one),
  Linux's control group files of the machine itself, which the tests read
  in `/proc` and `/sys` and a Linux program outside `linux run` does not
  have (eight), device nodes,
  which only root may make (three), and tests that cannot pass as they
  are written or that hold an older version of the runtime specification
  (seven). The list also names the skips that a test may say and still
  pass: the checks runtimetest skips with any runtime (a setting the
  configuration leaves out, a default device's mode and owner, and
  seccomp rules other than the one it checks).

See radix-containers(7) for how the kernel makes each part, and
[Linux programs](linux-programs.md) for the layer the container's programs
run on.
