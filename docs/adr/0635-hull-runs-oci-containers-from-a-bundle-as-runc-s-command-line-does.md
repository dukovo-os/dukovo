<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0635. Hull runs OCI containers from a bundle, as runc's command line does

- Status: Accepted; a container has a network space of its own since
  [0638](0638-a-network-space-gives-containers-addresses-and-ports-of-their-own-on-the-machine-s-sockets.md),
  and a mount namespace left out is its maker's, a namespace path is joined
  and the container's sysctls are set since
  [0639](0639-a-namespace-call-only-ever-narrows-what-a-process-sees.md)
- Date: 2026-12-01

## Context

Podman runs containers through an OCI runtime, runc or crun, which it
names in `containers.conf` and drives by its command line: `create`,
`start`, `state`, `kill`, `delete`, `exec`, `update`, `features`, with
the texts of its failures matched in libpod. Dukovo now has what a Linux
container is made of: a resource domain below the person's (ADR 0630),
number spaces (ADR 0631), user maps and the owners they show (ADR 0632),
records on local sockets (ADR 0633), and System V IPC, host names,
`join`, `exec_filter` and `namespace_of` in the Linux table and the
process interface (ADR 0634). A person needs a runtime that puts them
together without root, from a bundle as runc reads it.

## Decision

### The commands

- **`hull`**, a name of systools, takes runc's global options and
  commands, as hull(1) lists them; `pause`, `resume`, `checkpoint`,
  `restore` and `ps` fail with "Hull cannot pause or checkpoint a
  container yet". `--root` defaults to `/tmp/hull`, 0700, in the
  person's own `/tmp`, which no one else's session is given and which goes
  when the machine stops, as runc's rootless `$XDG_RUNTIME_DIR/runc` does;
  for root to `/system/state/hull`. Nobody but root may make a folder in
  `/system/state`.
  The failures Podman matches keep runc's words: "container does not
  exist", "container not running", runc's `start` and `delete` refusals,
  and an exec of a program that is not there as `exec: "x": executable
  file not found in $PATH`, which Podman turns into status 127. With
  `--log`, a failure is written there too, as logrus writes runc's, in
  JSON with `--log-format json`.
- **The state folder** `<root>/<id>` holds `state.json`, written whole
  by a rename, the `lock` every command that changes the container takes
  with `flock`, a copy of `config.json`, the program `start` runs, the
  mount list linuxd shows and the keeper's socket and log.

### What `create` builds

In this order, each a kernel call through the systools module
`hull/assemble.rs`, which the host's tests check against a fake system:

1. A pid or mount namespace left out of `linux.namespaces` is refused:
   the container's processes are numbered in a space of their own, and
   a view is its mount table. A uts namespace left out gives the
   machine's name; an ipc one left out gives the person's `/devices/shm`.
2. The domain, `resource_domain create` below the person's, named for the
   ID, or for one of more than 23 bytes its first 14, `-` and 8
   hexadecimal digits of the SHA-256 of `--root` and the ID, so that `ps`
   tells two that start alike apart; with the weight from `cpu.shares`,
   the memory limit, `set_threads` from `pids.limit` with room for
   linuxd's own threads, which the container's figures leave out, and
   `set_io` from `blockIO`.
3. `make_number_space`, `make_user_map` of `uidMappings` and
   `gidMappings`, and `make_host_name`. With no user namespace, the map
   has the process's user and group standing for the person's own, as
   `unshare --map-root-user` maps root, and each of its other groups
   standing for the overflow group, 65534: the container acts as the
   person either way, under the numbers `config.json` gives it. Root's
   container with no user namespace has Linux's first map,
   `0 0 4294967295`, as a container's ids are the machine's when root
   runs it on Linux, so that its programs take any user (nginx gives its
   folders to the user its workers run as).
4. The person's root without control, and through `map_owners` for the
   files the container sees; `memory_filesystem` for its IPC; an
   endpoint, and `serve_fuse` on a `/devices/fuse` connection.
5. linuxd (`linuxd serve --container`, linuxd(8)), in the domain, with
   the domain's `/processes` in its root and `process.oomScoreAdj`,
   which it shows as each process's `oom_score_adj`: kept and shown, as
   the kernel's out-of-memory policy is by domain (ADR 0029).
6. The view: `make_view` of the mapped root, so that a path walked from
   the view's root passes the mapped gate and shows owners through the
   map (a place attached keeps no map of its own), and `attach` of each
   place the layout gives: the root filesystem under the view's root
   (`attach_under`, ADR 0640), then `mounts` in order, the devices,
   `maskedPaths` and `readonlyPaths`. A view attaches nothing beneath a
   place, so a place with places beneath it goes under the view's folder
   there in the same way, before them, and takes new files as on Linux.
   Each place is opened as Hull reaches it, not through the map, which
   would check it as the container too: root may give its container a
   folder within a private one, and a person who keeps their own id inside
   (ADR 1153) the files Podman makes for the container's root. The
   container may have put a link into a folder that is bound: a masked or
   read-only path follows links within the container, as a mount's
   destination does, and a place beneath a bind's folder is opened from
   that folder, which the kernel lets no link lead out of.
   A mask takes the places beneath it out of the view, as a mount over a
   folder hides those in it. A path of either list that Hull can neither
   mask nor make read-only is refused, but in linuxd's `/proc` and `/sys`,
   where a note says so: every file runc or Podman writes has such paths.
   A device is the node of `/devices` with the type and the number of
   `linux.devices`, found by looking at each, and is attached without the
   right to write where `linux.resources.devices` gives none; most nodes
   have no number, and those come as binds, by their paths.
   A container's processes are the person's on the machine, and what is in
   the state folder is run outside a container (the hooks of its
   `config.json`) or obeyed (the keepers' sockets). So where a bind or the
   root filesystem holds a state folder, an empty one is attached over it.
   `/dev/tty` and `/dev/ptmx` are links into the person's `/devices`
   shown with those names alone (`attach_names`), as an open of them
   makes one anew.
7. The keeper, last, as a process can be given capabilities only before
   it runs.
8. Process 1, which `create` asks the keeper for (below), sending its
   descriptors: `resource_domain create_process`, joined to the number
   space, the user map and, with a uts namespace, the host name; then
   `exec_filter` of the compiled `linux.seccomp`, with the flag
   `no_new_privs` when `process.noNewPrivileges` is true and without it
   otherwise (the kernel has no other way to set it, so a container with
   that field and no profile gets a filter that allows every call),
   `set_credentials` from `process.user` and `process.capabilities`,
   `start_limit` for each rlimit, and `share` of the view as its root,
   its descriptors and linuxd's endpoint. It is not run. The kernel asks
   a process in a user map for neither `no_new_privs` nor CAP_SYS_ADMIN
   to take a filter (ADR 0634), so a set-ID program runs as on Linux in
   a container whose `noNewPrivileges` is false, Podman's default.

A failure stops the domain, which ends what was started, and removes the
state folder; the message names the step's call.

### The keeper

`hull keeper`, started by `create` in the person's domain, holds process
1, the view, the domain, the spaces and linuxd's endpoint and connection
for the container's life, and answers the other commands on a seqpacket
socket in the state folder, the person's alone (`socket_state`): `first`
makes process 1, from the state folder's `config.json` and the
descriptors the request carries (SCM_RIGHTS), and says its numbers, which
`create` writes to `state.json` and `--pid-file`; `start`
looks for `process.args[0]` in the view along `PATH`, as Go's
`LookPath` does, and execs it in process 1; `exec` starts a process in
the container, from the process and the descriptors (SCM_RIGHTS) the
request carries, and says its numbers and later its wait status on the
same connection; `kill` signals every process of the domain; `update`
sets the domain's limits; `stop` stops the domain and ends. It starts
linuxd again when it ends, five times a minute at most, and when process
1 ends it stops the domain, as a Linux namespace's processes end with its
init, and tells each `exec` its process's end.

A keeper that is killed would leave its container running, and no command
of Hull's may signal the container's processes: the kernel lets a process
signal those below it, and those of its person in its own session or
domain. linuxd is in the container's domain. So the keeper holds its end of
linuxd's control socket for as long as it runs, and when that end closes
linuxd ends every process of the domain but itself, and then itself: not
process 1 of the number space alone, which is another container's where
this one joined it. The containers of a pod, each in a domain of its own,
live on.

### The other commands

- `start` runs the startContainer hooks and asks the keeper; `state` and
  `list` read in `/processes` whether process 1 lives, or for a created
  container the keeper: the process of that number that was made when
  `state.json` says, as a root's state outlasts the boot and its numbers do
  not.
- `kill` signals process 1 through the keeper, whose child it is, as the
  person's session may not signal a process of another session and
  domain that is not below it, and with `--all` every process of the
  domain the same way; it ends a created container. `delete` refuses a
  created or running one without `--force`, as runtime-spec asks (runc
  ends a created one), asks the keeper to stop, and removes the folder once
  the keeper, process 1 and all in the domain have ended. A keeper that does
  not answer or end is killed, and what is left after it too, as far as the
  kernel lets the caller; where something lives on, `delete` fails and
  names it, and the folder stays, so that nothing runs that `list` does not
  show. The domain is told by the ID the kernel gives it (`domain_id` in
  radix-proc(5)), which `state.json` holds: two containers' domains may have
  one path. A process that is not proved to be of the container is neither
  signaled nor waited for.
- `exec` sends the keeper the process, `--process`'s or `config.json`'s
  with the command line's changes as runc makes them, and its
  descriptors: its standard input, output and error, or with `--tty` a
  new terminal's, and those of `--preserve-fds`. The keeper makes the
  process as process 1 was made, in the domain with linuxd's endpoint,
  joined to the number space, user map and host name, with the filter,
  credentials and limits, and execs it in the view; it answers with the
  process's numbers in the container and on the machine, and later its
  wait status. A process whose caller leaves first is killed. Without
  `--detach`, `exec` waits, passes its signals on, copies between its
  terminal and the process's with `--tty` and no console socket, and
  exits with the status, 128 and the signal's number for a signal.
  The terminal and console socket rules are runc's `checkTerminal`.
- `run` is `create`, `start`, a wait for process 1 and `delete`. It is
  the subreaper of what it starts, so that it adopts process 1 when the
  keeper ends after it, and waits for it as runc's `run` waits for init.
- Hooks run as runc runs them: by path, with the state on their standard
  input, killed at their timeout with what they started.

### What the design asked for and this does otherwise

- **No hull-init.** The design started process 1 as a small native
  program that waited on a fifo and execed the container's program. The
  kernel refuses the exec of a native program while a filter waits (ADR
  0634), and the filter must be set before the process runs, so nothing
  of Hull's runs in the container: process 1 waits unrun, and the
  keeper's `start` execs the program in it.
- **The keeper makes process 1.** In the design `create` made process 1
  and gave it to the keeper. A process ends with the process that made
  it (radix-process(2)), and `create` ends before `start`, so process 1
  ended unrun. The keeper makes it as it makes `exec`'s processes, with
  the descriptors `create` sends. The keeper's `start` makes it the
  keeper's child; the keeper never waits for it and ends after it, so
  its end passes to the nearest subreaper, as runc's init's does.
- **The keeper makes `exec`'s process.** The design had the keeper give
  `exec` the domain over its socket, which carries files and folders,
  not domains, endpoints or processes; the keeper makes the process
  itself, from what `exec` sends, so the keeper is its parent.
- **`--detach`'s pid file names a stand-in.** In the design, with
  `--detach` `exec` "writes `--pid-file` and exits, and the process
  passes to the subreaper". The keeper's child cannot pass to a
  subreaper, so `exec` forks a process that waits for the keeper's word,
  passes signals on and exits with the process's status, and the pid
  file names it: hull-monitor, conmon's place, waits for it as its own
  and reads the exec's status from it. Without `--detach`, the pid file
  has the process's own number, as runc writes it.
- **linuxd** is started by `create`, and by the keeper only again.
- **createContainer and startContainer hooks** run in the person's own
  root and numbers, which runc runs in the container's.

## Consequences

- A person runs OCI containers without root, and Podman can name Hull
  as its runtime. ob's `ct_start` and `ct_exec` rows time `hull run` and
  `hull exec`.
- The host's tests check the command line, every refusal of a
  `config.json`, the layout of a view, the kernel calls of `create` and
  `exec` in order against a fake system, the keeper's protocol, `exec`'s
  descriptors and the status it is told included, and the hooks. The
  boot tests `containers-runtime` and `containers-monitor`, and the lab
  tests `containers/run` and `containers/monitor`, run them on Dukovo.
- A program cannot make a file at the top of a container's `/` or `/dev`,
  which the view holds itself.
