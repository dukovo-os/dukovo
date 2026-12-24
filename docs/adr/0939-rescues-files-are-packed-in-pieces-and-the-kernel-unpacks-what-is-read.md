<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0939. Rescue's files are packed in pieces, and the kernel unpacks what is read

- Status: Accepted; amends [0049](0049-boot-archive.md), [0460](0460-rescue-is-the-release-kept-on-the-efi-partition-and-starts-after-three-unfinished-starts.md) and [0543](0543-rescue-follows-each-release-that-proves-itself-and-reinstalls-from-the-update-server.md)
- Date: 2026-12-23

## Context

Rescue is a whole release on the EFI system partition (ADR 0460): its
startup folder, and every other file in one boot archive, stored as it is.
That took 230 MiB when Rescue was made. With containers, their tools and
the desktop's first parts in the system, it takes 469 MiB. The guided
layout's partition has 512 MiB, and with the two slots' startup folders on
it 455 are free: an installed system could no longer write Rescue again
after an update (UPD-102), and stayed on the Rescue of the release before.
The next few additions would have kept the installer from writing it at all.

The partition of a machine that is installed cannot grow, since the root
begins right after it. So the files have to become smaller.

## Decision

- **A boot archive may hold packed files.** Such a file is cut into pieces
  of 128 KiB, and each is a zstd frame of its own, or stays as it is where
  zstd saves under 512 bytes. The entry is a ustar entry like every other,
  with the type `Z`, one of the letters POSIX leaves to each
  implementation; its size field has the bytes it takes in the archive, so
  that a reader that does not know the type steps over it, and the file's
  own size stands in the 12 bytes ustar leaves unused at the header's end.
  Its data begins with a table of where each piece ends. The check of the
  whole archive before its first use (ADR 0049) covers the tables too.
- **The kernel unpacks a piece when it is read,** with the zstd decoder
  that Btrfs uses, and keeps the 32 pieces it read last, 4 MiB. Nothing is
  unpacked ahead, so a machine that starts Rescue needs memory for the
  packed archive, not for the files. A piece that does not unpack to its
  size fails the read with an I/O error.
- **Only Rescue's archive is packed.** The one `ob build` makes, for the
  install image and the boot tests, has room enough and is made at every
  build. In Rescue's, `/system/commands/spark` is never packed: the kernel
  starts it before it has a file system.
- **Everyone packs alike.** The startup image that starts Rescue names the
  archive by its hash (ADR 0961) and is signed when the release is made,
  while each machine writes the archive itself, from the files it runs. So
  the bytes must come out the same on both: zstd at level 11, whose choices
  depend neither on the machine nor on how many threads pack, and one
  version of the library, which `system-release`, the crate that packs,
  pins for everyone who builds it (`zstd-sys = "=2.1.2"`). A test holds the hash of an archive packed from given files,
  so that a change of the library shows there and not on an installed
  machine.
- **The room is asked before the partition is touched.** The writer makes
  the archive once without keeping it, which gives its exact size, reads
  every file back out of it against the signed list, and compares its hash
  with the one the startup image names. Only then does it write.
- **`ob` refuses a release whose Rescue passes 400 MiB,** and says at every
  build of an image how much it takes. So the change that would fill the
  partition fails its own build, not an update months later.

## Alternatives

- **One compressed stream, as Linux's initramfs is.** It packs a little
  smaller, but the whole must be unpacked at the start: the memory for
  every file, beside the stream, on a machine that may have little, and
  the time to unpack all of it for the few programs Rescue starts.
  Read-only file systems that are made to be read in place, such as
  SquashFS and EROFS, pack in pieces for the same reason.
- **SquashFS or EROFS itself.** A second file system in the kernel, with a
  writer that has to run on the build host and in the system, for one file
  that has a format, a reader and a writer already.
- **A larger partition.** It helps new installs alone. The guided layout
  can still grow later, when a release needs it.
- **Fewer files in Rescue.** Its reinstall puts the whole release back, on
  a machine that may have no network and no stick.

## Consequences

- Rescue's archive takes about a third of what its files do, and Rescue as
  a whole some 180 MiB. The partition holds two, so an update writes the
  new one beside the old again, and a power cut leaves a whole Rescue in
  every case.
- Packing takes time: today's release some 15 seconds of one processor,
  shared by up to eight threads, twice for each write. After an update that
  is done at idle priority.
- A Rescue written before this one starts and is read as before. A kernel
  from before cannot read a packed archive, and never meets one: Rescue
  starts with the kernel of its own release.
- `tar tvf` lists a packed archive and takes each file out as it is stored,
  not unpacked.
- A new version of zstd comes to the four lock files that hold it in one
  change, with the test's new hash.
