<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0641. Podman is built for Radix and drives Hull and hull-monitor

- Status: Accepted
- Date: 2026-12-05

## Context

Hull (ADR 0635) runs a container from a bundle, hull-monitor (ADR 0636)
watches it, and the kernel gives it layers (ADR 0637), a network (ADR
0638) and a root that takes new files (ADR 0640). Nothing yet pulls an
image, keeps it, makes the bundle from it, builds a new image, names the
containers, keeps their volumes or restarts one that fails. A person who
knows Docker or Podman expects `podman run alpine` to do all of that.

Podman (Apache-2.0, in Go) does it without a daemon and without root, and
it accepts Docker's commands and API, so most Docker scripts and compose
files keep working. It reaches each thing Dukovo supplies through an
interface of its own: the OCI runtime through runc's command line, the
monitor through conmon's, networks through netavark's command line and
aardvark-dns's files, layers through a storage driver and its database
through SQLite. Hull and hull-monitor already take the first two. A
Podman that is Dukovo's own fork would fall behind each release, so
Dukovo's code is to sit behind those interfaces and Podman is to stay
upstream's.

Go builds for Radix (ADR 0600), with cgo where a program needs C (ADR
0901). Podman 6.2.1 has 20 files for FreeBSD in `libpod` alone, and a
FreeBSD that has no cgroups, no user namespaces and no mount namespaces
of Podman's own is the nearest system to start from.

## Decision

- **Podman is a port**, `ports/podman`, of v6.2.1 at the commit its tag
  names, built with Go for Radix and with cgo for SQLite alone (Podman's
  database, which mattn/go-sqlite3 compiles into the program as in
  Ollama's port). Its bundle is `io.podman.podman` of the catalog (ADR
  0356) with the command `podman` and the alias `docker` (ADR 0644). It
  runs with the access of whoever runs it, as Go's commands do, and asks
  the person once, at its first run.
- **The patches are written so that upstream could take them.** Where a
  build constraint names `freebsd` for code that holds on any Unix without
  Linux's kernel interfaces, `radix` is added beside it. A file Radix
  needs of its own is `NAME_radix.go`, started from the Linux or FreeBSD
  file that is nearer. No file of upstream is renamed, and no `-tags linux`
  or `-tags freebsd` is used: Go matches such a tag against file names
  too. Podman's own tree is patched in `ports/podman/patches`, and the
  modules it links (containers/common, image and storage, Buildah and the
  libraries beneath them) in `ports/go-modules`, one patch for each
  module at the version Podman's `go.sum` selects (ADR 0600). A function
  that has no meaning on Radix fails with a message that says "on Dukovo".
- **Podman chooses images for Linux.** The programs a container runs are
  Linux's, so the platform of Radix is `linux/amd64` in containerd's
  platform matcher, in containers/image and in containers/common, and no
  image is ever asked for `radix`.
- **A person is rootless, and nothing re-executes in a user namespace.**
  Podman takes a user other than root as rootless, starts no pause process
  and makes no user namespace of its own, since Hull makes the container's
  user map (ADR 0632). The map is the person's id as 0 and 100000 for
  65536 ids from 1, the range `useradd` gives on Linux, which Hull shows
  and enforces nothing of; no `/etc/subuid` is read.
- **Archives unpack in Podman's own process.** containers/storage
  re-executes itself to unpack or pack an archive in a chroot, which a
  program on Radix does not have; on Radix it unpacks and packs in the
  calling process, as on macOS. Its unpacker finds each entry's folder
  with `securejoin`, which follows links as if the destination were the
  root, so a link in the archive or the folder cannot lead an entry out.
  The API's builds, `volume import` and `export` take this path. Nor does
  it re-execute a chrooted helper to map a layer's owners for a container
  whose ID maps are not the layer's (root's container with maps of its
  own, from `--uidmap`, makes such a copy of the image's top layer; a
  person's never does, as storage takes no maps from a person's
  container's specification, though a container restored from an export
  has the runtime's, `spec.dump`, with the person's maps in it): it walks
  the layer in the calling process, opening each name in its folder's
  descriptor with `O_NOFOLLOW` from a descriptor of the layer's root, and
  maps the owners each file's `user.containers.override_stat` record
  holds, which are its owners on Radix (ADR 0632), rewriting the record
  and never the real owner. A file of several links is mapped once, and a
  symbolic link, which keeps no record, is left as it is. The C library's
  `chroot` fails with ENOSYS.
- **Hull is the OCI runtime and hull-monitor is conmon.** The bundle's
  `containers.conf` names `hull` at `/system/commands/hull`,
  `/system/commands/hull-monitor` as the monitor and `/system/commands` as
  the folder of the helper programs, with the `file` events logger and the
  `k8s-file` log driver (hull-monitor refuses journald, ADR 0636).
  The specification of a container is Linux's, which Hull takes as runc's
  `config.json`. It has a `network` namespace with no path and the
  annotation `org.dukovo.hull.network` set to `none`: Hull makes the
  container's network space with no place on a segment, and after `hull
  create` Podman runs its network helper on `/proc/PID/ns/net` (ADR
  0643). Podman mounts nothing, since Hull builds each view: its
  `/dev/shm`, a bind of a tmpfs on Linux, is a `tmpfs` mount in the
  specification, sized as `--shm-size` or `containers.conf` says and left
  out with `--ipc none`, which Hull makes the IPC filesystem of the
  container's IPC namespace, so that System V shared memory and
  semaphores work, as PostgreSQL needs. Podman makes no control group of
  its own: `cgroup_manager = "cgroupfs"` is accepted and unused, Hull
  makes the container's resource domain, and `--memory`, `--pids-limit`,
  `--cpu-shares` and `--blkio-weight` reach it as `linux.resources` (ADR
  0635). `--cpus`, the CPU quota and sets, the
  swap limit and `--cgroup-parent` are refused with Hull's reason, and so
  are devices, `--network container:ID` and the SELinux and AppArmor
  labels.
- **hull-monitor runs the health checks.** Podman's health checks run on
  systemd timers on Linux, which Dukovo has not. On Radix
  (`libpod/healthcheck_radix.go`) Podman gives the container's monitor the
  command that runs one check, `podman healthcheck run --ignore-result ID`
  with its global options, and sets, starts and stops the timer through
  the `ctl` fifo where it would make, restart and stop the transient
  units, startup checks included (ADR 0636). Compose's `service_healthy`
  and `podman inspect`'s health status work as on Linux.
- **Seccomp is Podman's default profile, which Hull compiles.**
  containers/common's `pkg/seccomp` builds without libseccomp on Radix and
  turns the profile it embeds into the specification's `linux.seccomp` as
  it does on Linux; Hull compiles that into the filter the kernel runs
  (ADR 0637). The build fails if the file that refuses every container,
  `seccomp_unsupported.go`, is the one built.
- **Statistics are runc's.** `podman stats` runs `hull events --stats ID`
  and reads runc's JSON through `libpod/runtimestats`, a package that
  builds on every system so that its test runs where Podman is built.
  `podman top` runs the image's `ps` in the container, by default with
  Podman's columns less `pcpu`, which BusyBox's `ps` refuses.
- **`podman build` runs its steps through Hull.** Buildah's `RUN` makes a
  specification with the build's root as `root.path`, its mounts,
  environment, user and working folder, and runs it with `hull run`. A
  step has the person's `default` network (ADR 0638) unless the build names
  a network, and none with `--network none`. A terminal, devices, chroot
  isolation, overlay and cache mounts, the CPU period, quota and sets, the
  swap limit and the cgroup parent are refused.
- **Podman finds its settings next to its program.** The bundle ships
  `share/containers` (`containers.conf`, `storage.conf`, `registries.conf`
  with its drop-in folder and `policy.json`), and containers/storage
  finds that folder from the program's own path, since a person's bundle is
  in their own `applications` folder (ADR 0223) and no fixed path names it.
  A person's `~/.config/containers` is read before the machine's
  `/etc/containers`, which links to `/system/settings/containers` (ADR
  0113), and that before the bundle's. The machine's root keeps its
  images in `/system/state/containers/storage`.
- **Podman's pages are made at build time.** The bundle's man pages are
  Podman's, from its Markdown with go-md2man, which `build.sh` builds for
  the machine that builds; the pages of the libraries that read the
  settings come with them. `podman machine` and `podman farm`, which run
  virtual machines for other systems, are left out.
- **Extended attributes and mount calls are added to `golang.org/x/sys`**:
  the calls of Linux's `getxattr` family through mlibc's, Linux's device
  number functions, and `Mount` and `Unmount`, which fail with ENOSYS, as
  Hull mounts a container's views and no program does.

## Consequences

- A person without root pulls, runs, builds and removes containers with
  the commands they know, on Hull, and the container's user map shows
  them as root inside.
- Podman is upstream's: a new Podman release is a new tag, the patches
  applied to it, and the places they no longer apply to read again. The
  patches are long and mostly one word at a time: more than 400 build
  constraints in Podman and its modules name `radix`.
- Every Go port is built again once, since the patch to `x/sys` changes
  what they all link.
- The boot cases `containers-podman` (a person's Podman on fixture images
  loaded from OCI archives), `containers-images` (Debian, Ubuntu, nginx,
  PostgreSQL and Redis), `containers-compose` and `containers-service`
  run it.
- **Not yet:** pods, which need the Kubernetes pause image
  (`infra_image` names `registry.k8s.io/pause:3.10`), which no boot test
  pulls, so no test runs a pod; `podman machine` and `podman farm`, which
  are not built; `pause`, checkpoint and restore, which Hull refuses (ADR
  0635); CPU quotas and sets; SELinux and AppArmor labels; and a GPU or any
  device beyond the default ones. The row for pods is in `docs/deferred.md`;
  Hull's own rows hold the others.
