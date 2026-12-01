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
- **Your network, or none.** A container with no network namespace in its
  file shares your network; one with a network namespace and no path has no
  network at all.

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

- **A network of its own.** A container shares your network or has none. A
  network of its own, with an address and published ports, comes with the
  next step, the network spaces.
- **Joining a namespace by its path,** and `unshare`, `setns` and
  `CLONE_NEW*` inside a container, come with the same step.
- **CPU quotas and CPU sets.** The kernel can only weigh containers against
  each other. `linux.resources.cpu.quota`, `cpus` and the like are refused
  by name; so are huge page limits, a limit that turns the out-of-memory
  killer off, RDMA, network classes and priorities, and `linux.resources.unified`.
- **New files at the top of the root.** A container's `/`, and its `/dev`,
  are folders of its view, which take no new files: a program that makes
  `/output` is refused, though one that makes `/tmp/output` is not. A view
  whose folders make new files in the root filesystem comes in a later
  step.
- **A time namespace,** as the machine has one clock for every container,
  and **SELinux and AppArmor labels,** which Dukovo has no counterpart of.
- **Pause, resume and checkpoint.** `hull pause`, `resume`, `checkpoint`,
  `restore` and `ps` are read and refused with "Hull cannot pause or
  checkpoint a container yet".
- **Logs in the journal.** `hull-monitor` keeps a container's log in a
  file; the `journald` driver is refused until Dukovo has a journal for it.
- **Podman itself, and Linux bundles with services.** They come after the
  network spaces.
- **Some of the OCI runtime-tools' tests.** Hull is checked against the
  Open Container Initiative's own validation tests of a runtime. 20 of the
  58 run and must pass. 38 wait, each for a reason in
  `tools/xtask/src/test/containers-validation.txt`: CPU quota and CPU sets
  (two), huge pages (two), device rules and `net_cls`, which Dukovo has no
  counterpart of (four), joining a namespace by its path and the network
  sysctls (six, for the network spaces), AppArmor and SELinux labels
  (two), the root's propagation, which Hull takes and ignores (one),
  Linux's control group files of the machine itself, which the tests read
  in `/proc` and `/sys` and a Linux program outside `linux run` does not
  have (eight), new files at the top of the root (four), device nodes,
  which only root may make (three), and tests that cannot pass as they
  are written or that hold an older version of the runtime specification
  (six). The list also names the skips that a test may say and still
  pass: the checks runtimetest skips with any runtime (a setting the
  configuration leaves out, a default device's mode and owner, and
  seccomp rules other than the one it checks), and the root that takes
  no new files.

See radix-containers(7) for how the kernel makes each part, and
[Linux programs](linux-programs.md) for the layer the container's programs
run on.
