<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1079. DukUI draws into the buffer it maps, and seals it against other writers

- Status: Accepted; built with non-temporal row writes on x86-64 only, ordinary stores on other processors until their row writes come (docs/deferred.md); a frame drawn into the buffer, motion and the spare at the hint run on the render thread of [1077](1077-motion-runs-on-the-render-thread-sampled-at-each-frame-s-presentation-time.md)
- Date: 2026-12-12

## Context

DukUI's plan is to draw a window's frame straight into the `wl_shm`
buffer windowd shows, not into a picture of its own copied into the
buffer with `write_at` (section 35.3). Fact 48 of section 49 asked
whether sysapi can lend that memory as a safe type, which page sizes a
memory file takes, whether sysapi gives a row write that does not read
each cache line first, and whether it can release a range of a memory
file. The renderer spike (docs/spikes/dukui-renderer.md) read the tree
and measured the copy on the office desktop of section 44.1 under Radix:

- **The safe type.** `MemoryFile::map` lends a `SharedMapping` (a
  `&mut [u8]`) only while the file's descriptor has gone to no one;
  `map_and_give` gives the descriptor away and lends `SharedCells`, cells
  a renderer cannot draw into. A plain slice would be unsound once
  another process may write the same pages. Radix's seals (ADR 0614)
  answer that: after `future_write`, every new shared writable mapping
  of the file is refused and a read-only one can never be made writable,
  while a writable mapping made before the seal stays writable
  (`kernel/radix/src/user/memory/anon.rs:744-756` and `:818-822`). Only
  `write` needs no writable mapping to exist (`fs/shm/mod.rs:697-706`).
- **windowd maps pools writable.** Smithay 0.7's `wl_shm` pool maps the
  file with read and write access (`src/wayland/shm/pool.rs:262-273`),
  so a pool of a sealed file would be refused, though windowd and its
  pixman renderer only read a program's buffers.
- **The copy.** Every row of a 4K frame into the mapped buffer took
  4.24 ms with ordinary stores and 2.79 ms with non-temporal ones
  (`MOVNTDQ`, then `SFENCE`), against 4.30 ms for the whole picture with
  `write_at`. At 1080p: 0.87, 0.58 and 1.07 ms. A copy of 256 MB moved
  22.8 GB/s on four threads with non-temporal stores and 14.8 GB/s with
  ordinary ones. A second desktop, a twelve-CPU Ryzen with 16 MiB of
  last-level cache, took 2.87 ms with non-temporal stores, 4.49 ms with
  ordinary ones and 5.60 ms with `write_at` at 4K; at 1080, whose frame
  fits in its cache, ordinary stores took 0.20 ms and non-temporal ones
  0.35 ms.
- **Page sizes.** A memory file takes base pages only: Radix's memfd
  refuses `MFD_HUGETLB` (`kernel/lib/linux/src/memfd.rs:21-22` and
  `:43-44`). The first touch of a new 4K buffer cost 16.0 ms in page
  faults (504 µs a MiB), and each step of a resize that made new buffers
  missed its 16 ms budget for it.
- **No hole punch.** `fallocate` takes only mode 0 and `KEEP_SIZE`
  (`kernel/radix/src/user/linux/files.rs:688-707`).

## Decision

- **sysapi gains a mapped buffer for a file it gives away.** It maps the
  memory file writable, seals it with `future_write`, `shrink`, `grow`
  and `seal`, and only then gives the descriptor out; it lends the
  mapping as `&mut [u8]` for as long as it lives. No other process can
  then write the pages or shrink the file under the slice, so the type is
  sound without trusting the receiver. Its row write stores whole cache
  lines without reading them: non-temporal stores and `SFENCE` after the
  pass on x86-64, `DC ZVA` on AArch64 where `DCZID_EL0` allows it, and
  `cbo.zero` on RISC-V where it is enabled for user mode, with ordinary
  stores where none is available. A pass that fits in half the
  last-level cache uses ordinary stores instead, which leave its rows in
  the cache for windowd's read: a 1080 frame's rows took 0.20 ms with
  ordinary stores and 0.35 ms with non-temporal ones on a desktop with
  16 MiB of cache. The speed gate's sweep (ADR 1050) tried thresholds from
  0 to 32 MiB on another office desktop, and a scroll's frame took
  the same time at each. The unsafe code is sysapi's.
- **windowd maps `wl_shm` pools read-only.** windowd carries the change
  to Smithay's pool mapping, and sends it upstream; a test proves a
  sealed pool is shown and a writable mapping of it is refused.
- **DukUI draws into the mapped buffer** (section 35.3): damage, layers
  composited and a scroll ring's view, each written with the row write.
  sysapi's type and windowd's change are built in PR 2f.
- **The picture and `write_at` stay as the fallback**, for a system
  whose windowd refuses a sealed pool and for the SDK hosts, whose
  compositors map pools writable (libwayland's `wl_shm` does).
- **Each buffer is its own memory file and pool**, since no range of a
  file can be released: freeing a spare buffer destroys its pool, and
  the resize reserve is one file a buffer at the output's size.
- **Buffers take base pages.** Every buffer DukUI can make ahead is made
  ahead: the resize reserve when a resize starts, and the spare buffer of
  a hidden window at windowd's `about_to_show` hint (section 35.4), so no
  frame on the clock pays 16 ms of first touch at 4K.

## Alternatives

- **Draw into a picture and copy it with `write_at`.** 1.5 times the
  row write's time at 4K, plus 33 MB a window and a pass over it.
- **Lend `SharedCells` and draw through them.** The renderers draw into
  slices, and a cell per byte would cost more than the copy it saves.
- **Map the buffer after giving the descriptor, unsealed, as
  `&mut [u8]`.** Unsound: windowd, or any process windowd passed the
  file to, could write the pages while DukUI holds the slice.

## Consequences

- The 4K full-window rows of section 44.1 are budgets on the office
  desktop, whose copy bandwidth measured 22.8 GB/s; they reach 20 GB/s
  there only with the row write.
- The 4K rows count base-page faults until Radix gives memory files
  large pages (section 45.4); a buffer's first touch costs 504 µs a MiB.
- Section 45.4 lists for Radix: large pages, and mixed sizes in one file,
  for memory files; a hole punch for memory files; and Smithay's
  read-only pool mapping upstream.
- PR 2f's tests prove that the seal refuses another writable mapping and
  a writable `mprotect` of a read-only one, and that the row write's
  pixels equal the ordinary stores'.
- No 4K screen has been shown yet: Radix drives both desktops through
  their firmware's framebuffer, which cannot change mode, and both
  firmwares chose 1920 by 1080. The on-screen 4K rows wait for a display
  driver that sets modes there, and the laptop half of the renderer spike
  for its own run.
