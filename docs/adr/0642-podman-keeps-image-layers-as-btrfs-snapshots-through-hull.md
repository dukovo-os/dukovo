<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0642. Podman keeps image layers as Btrfs snapshots through Hull

- Status: Accepted
- Date: 2026-12-05

## Context

Podman keeps its images and containers in containers/storage, which
stacks the layers of an image with a storage driver: Linux's overlay
driver, its Btrfs driver, FreeBSD's ZFS driver, or `vfs`, which copies a
whole layer for each one. Dukovo has no overlay file system, and `vfs`
costs a full copy of an image for each container. Hull (ADR 0637) already
makes an image's layers as Btrfs snapshots, each the snapshot of the one
below it with its tar unpacked over it, and keeps the owners and modes
that a person cannot give real files in the attribute
`user.containers.override_stat` (ADR 0632), which is what containers/storage
writes when it keeps every file the person's.

Linux's Btrfs driver cannot be used as it is: it is C through cgo, over
btrfs-progs' headers and the ioctls that make and remove subvolumes, and
it finds the file system by its magic number. Podman also pulls a layer from
a registry as a tar on its own timetable and applies it to a layer it made
empty, where `hull image unpack` reads a whole image from a layout on disk.

## Decision

- **Podman's driver for Radix is `btrfs`**, a file in containers/storage's
  own tree (`drivers/btrfs/btrfs_radix.go`), written as the FreeBSD ZFS
  driver is: it names Hull's commands where that one names `zfs`. The
  storage settings give `driver_priority = ["btrfs", "vfs"]`, so the driver
  that is not supported where the graph root is not on Btrfs falls back to
  `vfs`, and a driver a person names is never replaced.
- **`hull layer` is Hull's side of it.** Three commands, which the driver
  runs as `/system/commands/hull`, each with the image module's code that
  `hull image unpack` uses:
  - `hull layer create [--parent PARENT] DIR` makes the subvolume `DIR`,
    empty, or a writable snapshot of the subvolume `PARENT`. It fails
    for a folder that is not on Btrfs with the words `image unpack` uses,
    and for a `DIR` that exists.
  - `hull layer apply DIR` unpacks the tar on its standard input, plain or
    compressed with gzip or zstd, into the layer, with the rules of an
    image's layers: owners, modes and types go in `override_stat`,
    whiteouts and opaque folders take away what the layer below has, hard
    links are kept, and an entry that would leave `DIR` fails. It writes the
    sum of the sizes of the archive's entries, which is the size
    containers/storage counts for the layer. A layer that fails midway is
    left as it is: storage removes a layer whose diff failed.
  - `hull layer remove DIR` removes the subvolume, and fails while a
    program has the folder open.
  Each exits 1 with one line on the standard error on failure, which the
  driver quotes.
- **Layers stay writable.** Storage makes a layer, applies its diff once
  and never marks it done, as it does for Linux's Btrfs driver, so no
  layer is made read-only. A container's root is a snapshot of its top
  layer that Podman asks the driver for, and `root.path` of its
  `config.json` is the folder `Get` returns, which Hull's `create --bundle`
  takes as it is (ADR 0640).
- **The driver finds Btrfs from the mount table.** `Init` reads
  `/processes/mounts` through containers/storage's mount package, takes the
  mount whose path is the longest prefix of the graph root, and answers
  `graphdriver.ErrNotSupported` if it is not `btrfs`, with no folder made
  and no probe subvolume: two Podman processes that start together do not
  meet, and a crash leaves nothing.
- **Diffs are the naive driver's.** `Diff`, `Changes` and `DiffSize` compare
  a layer with its parent's folder, in Go, as containers/storage's naive
  diff driver does. A layer's id is one name, and one that is a path is refused.
  `Remove` of a layer that is not there returns the error that says so, as
  Linux's driver does. `Get` gives the folder, `Put` does nothing, and
  `Status` says `Build Version` Dukovo and `Library Version` hull.
- **Quotas, an additional image store and mount options are refused** at
  `Init` with the reason, as plain errors that name the option: wrapped in
  `graphdriver.ErrNotSupported` they would read as "try the next driver"
  and a store that asks for a quota would silently get vfs. Mounting is not
  done by Podman: Hull builds each view of a layer (ADR 0641). `Metadata`
  gives the layer's folder as `Dir`, which `podman image inspect` shows.
- **A container's statistics come from Hull too.** `podman stats` runs
  `hull events --stats ID`, which writes runc's line of JSON from the
  container's resource domain and what its keeper knows: `cpu.usage`
  (`total`, `user` and `kernel`, in nanoseconds of the container's
  processes that are alive when it is read, linuxd's not counted, so the
  total falls when a process ends), `memory.usage` (the
  bytes charged, the most charged at once and the limit, which is the
  largest number when there is none), `pids` (the threads and their limit,
  0 when there is none) and `blkio.ioServiceBytesRecursive` (the bytes read
  and written). There is no `network_interfaces`, since a network space
  keeps no counters, and Podman shows 0. `--interval` is read and ignored,
  and `events` without `--stats` fails, as `pause` does (ADR 0635).
- **The folder of a layer is what `hull image flaws` reads** (ADR 0647): the
  image's `GraphDriver.Data.Dir` is its top layer's folder, which holds the
  whole image since each layer is the snapshot of its parent.

## Consequences

- A second container from the same image costs the files it changes.
  An image that shares layers with another shares their folders, and a
  layer pulled twice is stored once.
- A person's images are in `~/.local/share/containers/storage`, which is
  on Btrfs by default (ADR 0004); a graph root on another file system gets
  `vfs`, which is slow and large and works.
- Every file of a layer belongs to the person, whoever owns it inside the
  container, so removing an image or a container needs no root.
- The host tests of `hull layer` use the image module's fake store: create
  with and without a parent and where the folder is not Btrfs, an apply of
  each compression with a whiteout, an opaque folder, a hard link, a
  device and a pipe, a diff that leaves the layer or is cut short, and a
  remove of a layer in use. The Go side has no test that runs on Radix but
  the boot case `containers-podman`, which loads, runs, commits, saves and
  removes images through the driver.
- **Not yet:** read-only image layers, and quotas.
