<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1263. A mount whose disk is gone leaves the tree though programs hold files on it

- Status: Accepted
- Date: 2026-12-24

## Context

volumed(8) unmounts the volumes of a disk that is pulled out, and the kernel
lets it though what they held can no longer be written (ADR 0163). An
unmount still failed while any program had a file or a folder on the volume
open. volumed looks once, within a second of the pull, and that is when a
copy to the stick is still at work: the mount stayed for good, dead, with
`/volumes/HOLIDAY` taken. A stick that came back got another place, and the
copy that waited for it (ADR 1224) could not go on.

On Linux, udisks unmounts a drive that is gone with `MNT_DETACH`: it leaves
the tree at once, and goes when the last file on it is closed.

## Decision

- **`unmount` of a mount whose disk is gone ignores handles.** The mount
  leaves the table, so its place is free for the next. The last handle to go
  frees it, as it frees any mount that has left the tree.
- **It still fails while something is mounted on it.** What is mounted there
  has a disk of its own, and comes off first.
- **No new flag.** The kernel knows which disks are gone, and there is
  nothing to keep: no program can reach more of the volume than memory has.
  A mount whose disk is there is refused as before, so nobody loses work
  because a disk was taken out of the tree under them.

## Consequences

- A stick that comes back is at the place it had, whoever still looks into
  the old one, and a copy goes on.
- Files that are open on the old mount stay so. Reads that memory can answer
  are answered, and the others fail with an input/output error, as they did.

## Alternatives

- **volumed trying again** until the last program lets go. A terminal in a
  folder of the stick would keep the place taken as long as it runs.
- **A lazy unmount for any mount**, as Linux has. A volume that is there
  would then vanish from the tree with files still being written to it,
  which is what `in_use` protects.
