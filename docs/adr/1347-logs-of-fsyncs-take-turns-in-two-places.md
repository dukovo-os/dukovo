<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1347. Logs of fsyncs take turns in two places

- Status: Accepted
- Date: 2026-12-28

## Context

The bench row `posix_btrfs_fsync` (4 KiB written over a file and made
durable) has no room left on CI's Intel Xeon 6975P-C runners: Radix takes
0.95 to 1.02 times as long as Linux there (299 µs against 292 in the run
that failed), and 0.72 to 0.78 times on the other runners. Its disk is
fast: a 4 KiB write takes about 20 µs, so what the processor does between
the writes counts.

A test with a disk that is memory showed what an `fsync` of the row costs
without the disk: 50 µs, 35 of them between the write of the data and the
write of the log. They went into:

- **New places.** Each log (ADR 0154) took new blocks from the free space,
  which hands out places onward through the disk. The disk's cache had
  none of their pages, so every `fsync` made 16 pages, filled them with
  zeros and then with the log, and the cache grew by 64 KiB each time.
- **Zeros, a byte at a time.** `radix_btrfs::zeroed` pushed each byte with
  a check for room, which the compiler does not turn into a fill. Every
  log block is made with it, and so is every new tree block. ext4, NTFS,
  ISO 9660 and UDF had the same function.
- **Lookups and copies.** The checksums of each extent were looked up on
  their own, 16 times for the row's 16 blocks, though their data is side
  by side on the disk, and each item was copied twice on its way to its
  leaf.

## Decision

- **The blocks of the log before the one the disk names are kept for the
  next log.** So the logs of a transaction take turns in two places,
  whose pages the disk's cache has. The log the superblock names is never
  written over: the next goes where the one before it was, and the
  superblock names that only once it is durable.
- **A commit gives those kept back before anything else**, since it may
  need their room, and those of the log the disk names once the
  superblock names none, as before. A log smaller than the last two gives
  back what it leaves.
- **`radix_block::mem::zeroed` makes zeros in every filesystem**: one
  allocation and one fill. The five functions like it are gone.
- **Checksums are looked up a run at a time**, the runs of the file's
  extents that meet joined, and a log's items are copied once, into their
  leaf. A run whose checksums alone would pass the log's limit is not
  looked up at all: the `fsync` commits.

## Alternatives

- **Having the data and the log in flight at once**, as Linux does: it
  writes the log while the data is on its way, and waits for both. That
  would save one write's wait, about 20 µs on those runners. But the
  file's pages count as written once their write returns, and may leave
  memory then: with the write still on its way, a read could bring back
  what the disk had there before. It needs pages that stay until the
  log's writes return, on every copy and with every disk's failure
  counted. The row has room without it.
- **Taking the first free place rather than the next one on**, for the
  log alone: it finds the place just given back, but searches the free
  space of every block group from the start for it, and the two places
  would move whenever something nearer the start is freed.

## Consequences

- In that test an `fsync` takes 16 µs, from 50: 11 µs between the data's
  write and the log's, from 35.
- From a transaction's second `fsync` until its commit the blocks of two
  logs are kept, not one's: for the row, two blocks more. An `fsync`
  needed that room before too, while it wrote.
- A host test holds the logs of a transaction to two places, and the
  commit to giving back all their room. The test of a power cut at every
  write of a run of `fsync`s (ADR 0154) covers the logs that take a
  former log's place.
