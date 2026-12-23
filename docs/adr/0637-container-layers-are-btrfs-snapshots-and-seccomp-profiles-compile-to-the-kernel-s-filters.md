<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0637. Container layers are Btrfs snapshots, and seccomp profiles compile to the kernel's filters

- Status: Accepted
- Date: 2026-12-01

## Context

Two things stand between an OCI image and a running container, and both
are files in a format Dukovo's kernel does not read.

An image is a stack of layers, each a tar archive of the files added,
changed or removed (by a whiteout) over the layers below it. Linux
runtimes stack them with an overlay filesystem, which Dukovo does not
have. Dukovo's native filesystem is Btrfs (ADR 0004), whose snapshots
are cheap copy-on-write copies of a folder: a layer can be the snapshot
of the layer below it with its archive unpacked over it. The files of an
image belong to many owners and have modes that a person who runs the
container cannot give real files (ADR 0632), so each file must say who it
belongs to some other way; containers/storage already has the way, the
`force_mask` option, which keeps every file the person's and writes the
owner, group, mode and type the container sees in the attribute
`user.containers.override_stat`. Podman reads that record back.

A container's `config.json` may carry a seccomp profile, in the JSON of
the runtime specification (config-linux.md). The kernel takes a classic
BPF program from a Linux program's `seccomp(2)` call, and checks and runs
it in radix-bpf (ADR 0623). Something has to turn the profile into the
program. libseccomp does it on Linux, but it is LGPL and a C library with
its own tables of call numbers, and Hull must not ship it.

## Decision

### Layers

- **`hull image unpack LAYOUT[:TAG] DIR`** reads an OCI image layout
  (`oci-layout`, `index.json`, then the manifest for the tag, or the
  only one, for `linux/amd64`, and its config, from `blobs/sha256`) and
  unpacks its layers into `DIR`. Docker v2 manifests and manifest lists
  in a layout are read the same way. Every blob read is checked against
  the digest and size its descriptor gives, and an image for another
  system or processor is refused. The layer media types read are the OCI
  and Docker v2 ones, gzip, zstd or uncompressed; any other is refused
  by name. The layer's tar must also match the diff id the image's config
  gives, and a layer that does not is removed.
- **A folder for each layer, by chain id.** `DIR/layers/<chain id>` is
  the read-only snapshot of one layer. The chain id is the image
  specification's: the first layer's diff id, and for the others the
  SHA-256 of the parent's chain id, a space and the layer's diff id, so
  that images that share their first layers share their folders. A layer
  whose folder is there is used as it is, and its blob is not read.
  Otherwise the layer is built in `DIR/layers/<chain id>.partial`, a
  snapshot of the parent's folder (an empty subvolume for the first
  layer), and snapshotted read-only to its name when its archive is
  unpacked; a failure removes the partial folder, and one found left by
  an interrupted run is removed and built again. A run holds a flock(2)
  on `DIR/layers` from its first layer to its last, so that two runs
  never fill one partial folder.
- **A container's folder.** `DIR/containers/<id>` is a writable snapshot
  of an image's top layer, which `hull create` uses as `root.path`. Its
  removal is `store.remove_subvolume`, which Btrfs fails with `EBUSY`
  while a program has the folder open, and Hull says that the container
  that runs from it must be stopped first. The names `unpack` and removal
  take are letters, digits, `-`, `_` and `.`, and never a leading dot.
- **Btrfs only.** `DIR` must be on Btrfs, else Hull refuses and says that
  its layers need a Btrfs folder and that a person's home is on Btrfs by
  default.

### How a layer is unpacked

Unpacking follows containers/storage's `ForceMask`, so that its patch for
Hull (Phase 18 PR 6) reads what Hull writes, and `idtools`' record is
written exactly:

- Every file is made with the owner of whoever runs Hull. Its real mode
  is 0700 for a directory, 0600 for a file, and 0700 for a file that had
  any execute bit. A device, a pipe or a socket is made an empty regular
  file.
- The entry's owner, group, full mode and true type go in
  `user.containers.override_stat` on regular files and directories, as
  `uid:gid:mode:type` in the form containers/storage writes. Where an
  archive has no entry for the root folder of the first layer, the root
  gets 0, 0 and 0755.
- Extended attributes are kept, from the pax `SCHILY.xattr.` records.
  `security.selinux` is not copied, as containers/storage does not copy
  it and Dukovo has no SELinux labels, and POSIX access lists are not,
  as they would change the forced mode and name the container's ids.
  The kernel keeps the `security.` and `trusted.` names from everyone
  but root (ADR 0214), so root's layers keep them,
  `security.capability` among them, which a container's exec reads (ADR
  0632), and a person's go without them: such a file has no
  capabilities, as rootless containers/storage leaves it.
- A folder that an entry's path goes through and no entry makes gets the
  record `0:0:0755:dir`.
- `.wh.NAME` removes `NAME` from the snapshot, and `.wh..wh..opq` empties
  the folder of what the layers below put in it and keeps what this layer
  makes in it. Other names that start `.wh..wh.` are the names Docker's
  tools use for their own and are ignored.
- Every path goes through one function that follows symbolic links inside
  the snapshot as the Go package `securejoin` does and refuses what would
  leave it: a `..` past the root, an absolute link used as a path, and a
  hard link to a file the layer's folder does not hold. A layer cannot
  reach the host's files.
- Each file and link gets its entry's modification time as it is made; a
  folder gets its time when the archive ends, as making what is in it
  changes the folder's own.
- The tar reader reads ustar with GNU long names and links and the pax
  extended headers (long names, big numbers, times) that Docker, Buildah
  and Podman write. Of several pax headers before an entry the last
  counts. It refuses a sparse file, GNU's or pax's, and a size past
  2^63 - 1. It goes entry by entry and
  never holds a file's bytes. The gzip reader is deflate over the
  miniz_oxide crate and the zstd reader the zstd crate; neither checks its
  own checksum, as the blob's digest and the diff id cover every byte.

### Seccomp profiles

`userspace/programs/systools/src/hull/seccomp.rs` reads an OCI
`linux.seccomp` object and compiles it to the classic BPF program that
radix-bpf accepts. It is a module the tests also build on the build
machine.

- **Input.** `defaultAction` and `defaultErrnoRet`; `architectures`
  (`SCMP_ARCH_X86_64`, and `SCMP_ARCH_X86` and `SCMP_ARCH_X32` when
  listed; the names of other architectures are ignored, as Dukovo has no
  other ABI); `flags` (`SECCOMP_FILTER_FLAG_LOG` and `SPEC_ALLOW`,
  given to `exec_filter` with the program, ADR 0634; `TSYNC` is read and
  ignored, as a Linux program here has one thread; any other is refused);
  and `syscalls`, each with `names`, `action`, `errnoRet` and `args`
  (`index`, `value`, `valueTwo` and `op`: `SCMP_CMP_NE`, `LT`, `LE`,
  `EQ`, `GE`, `GT` and `MASKED_EQ`). An entry that tests one argument
  twice is a rule for each of its tests, any of which decides: libseccomp
  compares an argument once in a rule at most (seccomp_rule_add(3)), so
  runc adds such an entry's tests one by one (`matchCall` in its
  `libcontainer/seccomp/seccomp_linux.go`), and profiles are written for
  that. A field the specification does not
  have, such as Podman's `archMap`, is ignored. A value it does not allow
  is refused with the name of the field.
- **Refused.** `listenerPath`, `listenerMetadata`, `SCMP_ACT_NOTIFY` and
  the flag `SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV` are refused by name,
  as user notification is ENOSYS in the kernel (ADR 0623).
- **The program** does four things in order:
  1. It ends the thread unless the call's arch is x86-64 or, when the
     profile lists `SCMP_ARCH_X86`, 32-bit x86, whose calls get the
     default action: Dukovo has no 32-bit ABI, so the rules for it are
     never reached.
  2. It sends every call number from `0x40000000` up, the x32 ABI's, to
     the default action when the profile lists `SCMP_ARCH_X32`, and ends
     the thread otherwise.
  3. It searches the numbers of the calls the profile names, in a binary
     search over runs of numbers that share a rule chain.
  4. It runs the call's rule chain: the profile's rules for the call in
     the profile's order, the first whose tests all hold deciding, and the
     default action when none does. Each test compares the argument's high
     word, then its low word, as libseccomp emits them for 64-bit values.
  Actions are `SECCOMP_RET_*` values with the errno in the low 16 bits.
- **Names.** The compiler looks up a call by the name of `radix_linux::nr`
  (`kernel/lib/linux/src/nr.rs`), and skips a name the table lacks, as
  libseccomp skips names its table lacks for an architecture. `_sysctl` is
  the table's `SYSCTL`, which the table spells without its underscore.
- **Size.** The program is at most 4,096 instructions (`BPF_MAXINSNS`),
  and a profile that needs more is refused with the number it needs, at
  least. Jumps past what an 8-bit offset reaches go through an
  unconditional jump.
- **`hull features`** lists the actions, operators, architectures and flags
  from the compiler's own tables (`seccomp::support`), so that what Hull
  says it accepts is what it accepts.

### How the compiler is checked

- A reference evaluator in the module's tests judges a call from the
  parsed profile, rule by rule. For every call number 0 to 467 and, for
  each call a rule tests, the combinations of the edges of its tests (each
  value, the value plus and minus 1, and the masks' bits), the program's
  answer under radix-bpf's interpreter must equal the evaluator's. The
  fuzz target `seccomp-profile` (`./ob test fuzz --target seccomp-profile`)
  runs random profiles through the same check.
- Podman's default profile (containers/common v0.64.2's `seccomp.json`,
  Apache-2.0, kept as `podman-seccomp.json` and credited), reduced to the
  rules Podman's default capabilities select, must give the answers of
  `kernel/lib/bpf/src/fixtures/podman-default.bpf`, the filter libseccomp
  compiled from that same file, for every call and edge. They differ at
  15 call numbers, each named in the test: the 14 calls libseccomp numbers
  that the Linux table does not (440, 442 to 448, 451 to 456), which our
  compiler skips and so gives the default action; and `socket`, for
  which libseccomp 2.5 refuses one of two rules that together say "not
  AF_NETLINK with NETLINK_AUDIT" once x86 is an architecture, so its
  filter gives the default action to the other domains with that
  protocol, and ours allows them as the profile says.
- libseccomp is never built or shipped. The fixture is its only trace in
  the tree.

### Where Hull's compiler differs from libseccomp

- Where the rules for one call overlap and differ in action, libseccomp
  lets a rule with no argument tests win over every rule that has some,
  whichever came first, and orders overlapping tests by its own tree. The
  compiler uses the profile's order and lets the first rule whose tests
  hold decide, as the specification reads. A profile in which no call has
  overlapping rules of different actions, as Podman's is, gets the same
  answers from both.
- A call from an architecture the profile does not name ends the thread,
  not the process: that is libseccomp's `SCMP_ACT_KILL` for a bad
  architecture, which is not `SCMP_ACT_KILL_PROCESS`.

### What the design asked for and this does otherwise

- The design had the architecture check kill the process. It kills the
  thread, as libseccomp's bad-architecture action does, and the test
  compares the two filters on that.
- The design had Podman's profile at the pin PR 6 uses, with the
  differences from v0.64.2 listed in the test. The profile in the tree is
  v0.64.2's, the version the fixture was compiled from, so there are no
  such differences; PR 6 lists them when it moves the pin.
- The design had `hull image remove`. Hull's command line has no such
  command yet; removal is the module's `remove_container`, which no
  command calls, and its row is in docs/deferred.md.

## Consequences

- An image that shares its first layers with one already unpacked
  unpacks only what is new, and a container's folder is made in the time
  of a snapshot.
- A container's files show the owners and modes the image gave them
  through a directory capability with a user map (ADR 0632), and a
  `chown` in the container writes the record, never the file's real owner.
- Hull's unpacker writes what containers/storage's patch reads, which
  Phase 18 PR 6 uses for Podman's own images.
- A Linux program's seccomp profile is in force before its first
  instruction, since the kernel installs the compiled program at the
  program's `exec` (ADR 0634). A profile that the kernel's checks would
  refuse is found by the compiler's tests, not by a failed container.
- docs/deferred.md holds the rows for `hull image remove` and for the
  differences from libseccomp's handling of overlapping rules.
