<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0959. Podman checkpoints and restores a container on Dukovo through Hull, with the network made after the runtime

- Status: Accepted
- Date: 2026-12-12

## Context

Podman checkpoints through its runtime and CRIU: `podman container
checkpoint` runs `runc checkpoint`, which runs CRIU, and `podman container
restore` runs `runc restore`. Podman checks that CRIU is installed and new
enough, refuses a person without root, reads CRIU's statistics image for
`--print-stats`, and, on restore, sets up the container's network before it
calls the runtime and then calls `completeNetworkSetup`. Hull (ADR 0635)
is the runtime on Dukovo and takes runc's command line, and
`hull-monitor(8)` already builds `restore --bundle B --pid-file P --detach
--image-path CHECKPOINT --work-path B [RUNTIME-OPT...] ID` from
`--restore` and `--runtime-opt`, as conmon does.

## Decision

- **Hull's command line is runc's** for `checkpoint` and `restore` (hull(1)).
  Accepted and without effect: `--manage-cgroups-mode` (Hull has no
  cgroups), `--auto-dedup` (pages are written once already),
  `--tcp-skip-in-flight` (half-open connections are dropped anyway),
  `--no-subreaper`, `--no-pivot`, `--lsm-profile` and `--lsm-mount-context`
  (Dukovo has no security labels). Refused, each with a sentence naming
  why: `--ext-unix-sk`, `--shell-job`, `--lazy-pages`, `--page-server`,
  `--status-fd` and `--empty-ns`. `hull checkpoint --help` exits 0, which is
  how Podman asks whether the runtime can checkpoint.
- **`--frozen` is Hull's own.** `hull restore --frozen` leaves the restored
  container frozen and its network space quiet, with its inet sockets not
  yet made. `hull resume`, which thaws a paused container, then also makes the
  sockets and unquiets the space. `restore`
  writes `--pid-file` as `create` does, with process 1's number as the
  machine sees it, and process 1's parent is the keeper, so that hull-monitor
  reaps its exit as it reaps a created container's.
- **The patch `ports/podman/patches/0006-checkpoint-for-radix.patch`:**
  - `pkg/criu/criu_radix.go`: `CheckForCriu` has nothing to check, as Hull is
    the checkpointer; `GetCriuVersion` answers the CRIU version Hull
    declares equivalent, at least `MinCriuVersion`; and `MemTrack` is true,
    so that `--pre-checkpoint` and `--with-previous` work (ADR 0955).
  - A person may checkpoint and restore on Dukovo; the rootless refusal
    stays for other systems.
  - On Dukovo, `restore()` passes `--frozen` to the runtime as a runtime
    option, sets the network up as `start` does after `create` (with the
    static IP and MAC from `network.status`, unless `--ignore-static-ip`
    and `--ignore-static-mac` say not), calls `completeNetworkSetup`, and
    then resumes the container. Upstream calls `completeNetworkSetup` before
    the runtime and notes in `libpod/container_internal_common.go` that this
    does not work with `PostConfigureNetNS`; Hull makes its network after
    the container, so the order is reversed. On a bridge network the MAC
    from `network.status` is the one hull-network made from the container's
    IPv4 address, which it takes with the same IPv4 address and refuses
    with another (hull-network(8)).
  - An import forgets the places of the store that its archive came from,
    which a file made elsewhere may name as it likes: the mounts of the
    container's own files and of its volumes, and the paths of its process
    ID files. Podman makes them anew (ADR 1156).
- **`stats-dump` and `stats-restore`** are CRIU's `StatsEntry` protobuf behind
  CRIU's image magic (`0x55105940` and `0x57093306`, then the payload's
  size), with the dump's freezing, frozen, memory dump and write times and
  its pages scanned, skipped and written, so that go-criu's `stats`
  reader and Podman's `--print-stats` read them. Hull writes the few
  fields by hand from CRIU's field numbers.
- **Podman's flags** `--export`, `--import`, `--leave-running`, `--keep`,
  `--tcp-established`, `--file-locks`, `--print-stats`,
  `--ignore-rootfs`, `--ignore-volumes`, `--ignore-static-ip`,
  `--ignore-static-mac`, `--name` and `--create-image` work through the
  runtime and Podman's own code; the export is Podman's tar of the image.
  Hull refuses a restore with `--tcp-close` (docs/deferred.md).
- **Pods are not restored.** Podman asks Hull for `restore
  --lsm-mount-context` to learn whether a runtime can restore into a pod's
  network, and Hull does not answer that probe, so Podman refuses a pod
  restore itself. Pods have no boot test on Dukovo either (the pause image
  is not fetched).
- **The network is made again by Podman and not carried**: addresses and
  routes a container's own programs added are lost, as with Podman and CRIU
  on Linux. The sysctls a container's programs wrote (linuxd maps them to
  the network space's settings) are read by Hull at checkpoint and set at
  restore.

## Linux, and where Dukovo differs

Podman's commands and flags are the same. It differs in these ways:

- **Hull is the checkpointer,** so no CRIU is installed and the image is
  Hull's (ADR 0952). `podman container checkpoint` made on Linux cannot be
  restored on Dukovo, nor the reverse.
- **A person may checkpoint**, as a container's keeper holds the control
  right of its own domain.
- **Restore makes the network after the runtime** (above).
- **No LSM labels,** so `--lsm-profile` and `--lsm-mount-context` do nothing.

## Consequences

- `podman container checkpoint` and `restore` work for a person's containers
  and root's, on the same machine, after a reboot and on another Dukovo
  machine with a compatible CPU, with `--pre-checkpoint` and
  `--with-previous` for a short final stop.
- The hull-monitor test of a restored container checks that its exit reaches
  the monitor as a created one's does, and that `--runtime-opt --frozen`
  comes before the ID. A Go test reads Hull's `stats-dump` with go-criu.
- The bench rows `ct_checkpoint` and `ct_restore` time Hull's checkpoint
  and restore against runc with CRIU, both through Podman. Ubuntu 24.04 has
  no `criu` package, so the bench job installs it from a PPA; if that fails
  on the runner the rows wait, as a row of `docs/deferred.md`.
- Rows in `docs/deferred.md` record pods and a restore into a pod's network.
