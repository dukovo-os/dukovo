<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0635. Hull runs OCI containers from a bundle, as runc's command line does

- Status: Accepted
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
  container yet". `--root` defaults to `/system/state/hull/<uid>`, 0700.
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
   ID cut to 23 bytes, with the weight from `cpu.shares`, the memory
   limit, `set_threads` from `pids.limit` and `set_io` from `blockIO`.
3. `make_number_space`, `make_user_map` of `uidMappings` and
   `gidMappings`, and `make_host_name`.
4. The person's root without control, and through `map_owners` for the
   files the container sees; `memory_filesystem` for its IPC; an
   endpoint, and `serve_fuse` on a `/devices/fuse` connection.
5. linuxd (`linuxd serve --container`, linuxd(8)), in the domain, with
   the domain's `/processes` in its root.
6. The view: `make_view`, and `attach` of each place the layout gives:
   the root filesystem entry by entry, `mounts` in order, the devices,
   `maskedPaths` and `readonlyPaths`. A view attaches nothing at its root
   or beneath a place, so a folder with places beneath it is split into
   its entries and takes no new files. `/dev/tty` and `/dev/ptmx` are
   links into the person's `/devices` shown with those names alone
   (`attach_names`), as an open of them makes one anew.
7. Process 1, `resource_domain create_process`, joined to the number
   space, the user map and, with a uts namespace, the host name; then
   `exec_filter` of the compiled `linux.seccomp`, with the flag
   `no_new_privs` when `process.noNewPrivileges` is true and without it
   otherwise, `set_credentials` from `process.user` and
   `process.capabilities`, `start_limit` for each rlimit, and `share` of
   the view as its root, its descriptors and linuxd's endpoint. It is
   not run. The kernel asks a process in a user map for neither
   `no_new_privs` nor CAP_SYS_ADMIN to take a filter (ADR 0634), so a
   set-ID program runs as on Linux in a container whose
   `noNewPrivileges` is false, Podman's default.
8. The keeper, last, as a process can be given capabilities only before
   it runs.

A failure stops the domain, which ends what was started, and removes the
state folder; the message names the step's call.

### The keeper

`hull keeper`, started by `create` in the person's domain, holds process
1, the view, the domain, the spaces and linuxd's endpoint and connection
for the container's life, and answers the other commands on a seqpacket
socket in the state folder, the person's alone (`socket_state`): `start`
looks for `process.args[0]` in the view along `PATH`, as Go's
`LookPath` does, and execs it in process 1; `view` sends the view;
`kill` signals every process of the domain; `update` sets the domain's
limits; `stop` stops the domain and ends. It starts linuxd again when it
ends, five times a minute at most, and when process 1 ends it stops the
domain, as a Linux namespace's processes end with its init.

### The other commands

- `start` runs the startContainer hooks and asks the keeper; `state` and
  `list` ask the kernel whether process 1 lives (`process_file`), or for
  a created container the keeper.
- `kill` signals process 1's machine number, `--all` through the keeper,
  and ends a created container. `delete` refuses a running one without
  `--force`, asks the keeper to stop and removes the folder.
- `exec` takes the view from the keeper and the spaces from
  `namespace_of` process 1, and makes, joins and sets up its process as
  process 1's; without `--detach` it waits and passes its signals on.
- `run` is `create`, `start`, a wait for process 1 and `delete`.
- Hooks run as runc runs them: by path, with the state on their standard
  input, killed at their timeout with what they started.

### What the design asked for and this does otherwise

- **No hull-init.** The design started process 1 as a small native
  program that waited on a fifo and execed the container's program. The
  kernel refuses the exec of a native program while a filter waits (ADR
  0634), and the filter must be set before the process runs, so nothing
  of Hull's runs in the container: process 1 waits unrun, and the
  keeper's `start` execs the program in it.
- **`exec`'s process is the caller's.** A socket carries files and
  folders, not domains, endpoints or processes, so the keeper can give
  `exec` the view but not the domain or linuxd's endpoint. The process
  runs in the domain of whoever runs `exec`, and the calls linuxd would
  answer fail in it with ENOSYS, as without linuxd.
- **linuxd** is started by `create`, and by the keeper only again.
- **createContainer and startContainer hooks** run in the person's own
  root and numbers, which runc runs in the container's.

## Consequences

- A person runs OCI containers without root, and Podman can name Hull
  as its runtime. ob's `ct_start` and `ct_exec` rows time `hull run` and
  `hull exec`.
- The host's tests check the command line, every refusal of a
  `config.json`, the layout of a view, the kernel calls of `create` and
  `exec` in order against a fake system, the keeper's protocol and the
  hooks. The boot tests `containers-runtime` and `containers-monitor`,
  and the lab tests `containers/run` and `containers/monitor`, run them
  on Dukovo.
- A program cannot make a file at the top of a container's `/` or `/dev`,
  which the view holds itself.
