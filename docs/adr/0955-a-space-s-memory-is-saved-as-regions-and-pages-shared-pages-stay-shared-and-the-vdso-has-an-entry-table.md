<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0955. A space's memory is saved as regions and pages, shared pages stay shared, and the vDSO has an entry table

- Status: Accepted; shared mappings of files on disks since
  [1423](1423-a-checkpoint-keeps-where-a-shared-mapping-s-file-is.md)
- Date: 2026-12-12

## Context

A checkpoint writes a process's mappings and the pages that make them up,
and a restore makes them again before the process runs. Pages that
processes share after `fork` must stay one copy, so that a restored
container fits the memory limit it fit before. A program also keeps
pointers into the vDSO it started with, which land in other code if the
restore is on a machine with another build. Swap and migration (ADRs 0152
and 0942) move pages, and Linux's pre-dump tracks the pages written since
the last dump with soft-dirty bits that Radix does not have.

## Decision

- **Regions.** `regions` (radix-address-space(2) version 6, method 15)
  writes a `RegionRecord` for each mapping from the one that holds or
  follows `from`: range, rights, flags, kind (private anonymous, private
  file, shared anonymous, memory file, segment, the vDSO, the clock pages,
  or other), the file's path in the view and offset, the token of shared
  pages, and a name: the vDSO's build ID, or the one
  `PR_SET_VMA_ANON_NAME` gives an anonymous mapping, which the kernel
  does not keep yet (docs/deferred.md). A mapping of frames,
  a ring or a device is refused with its range and kind.
- **Pages.** `save_pages` (16) writes a mapping's own pages in address
  order to a file, and reports runs of pages written, the same pages as
  another space of the domain wrote since the settle (so a page a parent
  and its children share is written once, from a set of shared frames the
  domain keeps from the first save of a settle to the thaw), or not
  written since the last save. Pages never touched, pages of zeros of
  anonymous memory and the program pages that every process mapping the
  file shares (ADR 0563) are left out. A page swapped out is read back
  first. It pins each batch of frames as `lend` does, with a walk that
  skips untouched pages so that it faults none in: swap takes only anonymous
  frames with no pins, and migration leaves pinned and shared pages.
- **A private file mapping** keeps every touched page as an anonymous copy,
  so the kernel cannot tell a page only read from one written. `save_pages`
  writes every touched page of one except the unchangeable program pages;
  restore maps the file again and lays the saved pages over it.
- **Loading.** `load_pages` (17) fills pages of a space whose process has
  never run, as a program's segments are filled, counted against the
  domain's memory limit. `share_pages` (18) makes pages of a private mapping
  copy-on-write sharers of another space's pages of the same domain, as
  `fork` leaves them. `map_shared_like` (19) maps the same shared pages
  another space maps. Each needs the control right on both spaces and a
  process that has never run. That process's memory may still change under
  a call: whoever holds the right maps and unmaps it, a file's server
  answers a read when it likes, and migration moves pages. So no call
  keeps what it saw of a region past the space's regions lock.
  `load_pages` reads a few pages of the file into the kernel's own memory
  first, then, with the regions locked, looks at the region again, makes
  the pages and copies into them. `share_pages` looks at both sides'
  regions in every batch, and takes no frame that is not anonymous
  memory's own. A private region that is writable and
  executable is mapped so by the keeper when the restored process has
  memory.jit, as Hull gives it before the restore: `map_anonymous` and
  `protect` ask the process whose space it is, not the caller (amending
  ADR 0624, which asked the caller of its own space alone).
- **Pre-dump.** `track_writes` (21) notes which private pages are written
  from now on, and `save_pages` with `written_only` writes those alone,
  listing the rest as `unchanged`. There is no soft-dirty bit; bit 11 of
  a user page entry was free (9 is HELD, 10 is SWAPPED in
  `kernel/arch/x86_64/src/space.rs`) and is now WRITTEN, which a write
  fault sets and `swap_entry`, `migrate_page` and `fork_into` carry. A page
  that `remap` moves is marked too, written or not: the earlier image has
  it at the address it left. It
  costs one fault for each page after each save. Marks are cleared when
  tracking starts, so it starts on a frozen, settled space whose programs
  write nothing meanwhile: a pre-dump starts it after its save and before
  the thaw. `hull checkpoint --pre-dump` writes all pages and starts
  tracking with the container running; each later dump, with
  `--parent-path` naming the earlier image, writes only pages written
  since. The later image names its parent in `hull.json` and lists the runs
  taken from it. A run that the kernel says is unchanged and that no
  mapping of the same kind in the parent image covers is written whole all
  the same. So is every page when the marks do not count from the image
  `--parent-path` names: a save with `written_only` clears the marks of
  what it writes, so the keeper keeps which pre-dump they count from, and
  forgets it at the next checkpoint with a parent and at one that fails.
  So is every page of a process that made itself a new space with an exec
  since, which has no marks. Restore reads runs through the chain, and
  refuses one whose parent is missing or whose container ID differs.
- **The vDSO entry table.** The vDSO's image has, at a fixed offset of
  0x800 (`TABLE_OFFSET`, in its own section with an `ASSERT` that the
  symbol and hash tables and notes fit below it), a table of 16-byte entries
  (`ENTRY_SIZE`), one for each export in export order, each a jump to the
  code; the exported symbols are the entries, and the names without
  `__vdso_` are weak aliases of the same address. New exports go at the
  end. A build ID note and a note with the table's version and entry count
  are added. The image is DUKOVO_2.
- **`map_vdso`** (20) maps the vDSO, the clock page and the clock offsets
  page (ADR 0956) at the address a record gives, on a space that has
  never run, and answers whether this kernel's vDSO is the same build. For
  the same build, nothing else is checked. For another build, the table
  must hold at least as many entries as the old one, and every old entry
  then leads to the same function; otherwise it is `not_supported`. A
  thread whose `rip` or restart address is in the old vDSO but outside the
  table is refused by name (ADR 0954). A thread that took a signal while
  inside the vDSO and has not returned from its handler is caught by a
  count, kept for each thread, of the signal frames pushed with `rip` in the
  vDSO, which `sigreturn` decrements. An over-count only refuses a move to
  another build; it never refuses a restore on the same one.

## Linux, and where Dukovo differs

Dukovo matches what `/proc/PID/maps` and `smaps` show, the sharing of
pages after `fork`, shared memory staying shared, and pre-dump's
iterative dumps. It differs in these ways:

- **The vDSO is not patched.** CRIU patches the old vDSO's entries with
  jumps to the new one; a table that never moves needs no patching.
- **The written-since mark is Radix's own** and applies to private pages
  only; shared memory's pages are written whole.
- **`mlock` and `MADV_DONTDUMP` and `MADV_DONTFORK`** are carried as
  flags, and flags and names the kernel does not keep are 0 and none.

## Consequences

- A restored container's memory fits the limit the checkpointed one did,
  with parents' and children's shared pages as one copy.
- `save_pages` writes more than needed for a data segment of a private
  file mapping; data segments are small.
- The vDSO's exports must be added at the end of the table, and the
  linker script fails the build if the tables below it grow past it.
- The row for the vDSO's signal frames in `docs/deferred.md` records the
  count's over-count and the move to another build.
