<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# DukUI spike: the renderer, its blending and its copies

The renderer spike of DukUI's design (section 45.1, row S; sections 35.3,
35.4, 36.2 and 36.3; facts 2 and 48 of section 49) drew seven scenes with
four candidate renderers, measured the copies between a window's picture
and its buffers, and read the candidates' sources for what DukUI relies
on. Its choices are ADR 1051 (the renderer and its blending) and ADR 1079
(the copy). The spike's code was thrown away after it ran; its sources,
raw output and text samples are kept with the design's working files
(`plan/dukui/spikes/render/`, `plan/dukui/spikes/text-samples/`).

## How it was measured

- **The office desktop** of section 44.1, OptiPlex 2 in the lab: a Core
  i5-6500 (four cores, no SMT, AVX2), two channels of DDR4-2133, Dukovo
  at main 708ba238 with the spike programs added, the `benchmark` tuning
  profile, lab run 20261212-050720-db3a. Its firmware drove the screen at
  1920 by 1080, so every 4K scene was drawn into memory and none was
  shown. The reference laptop's half waits for its own run.
- **A second desktop**, Lenovo 1 in the lab: a Ryzen 5 PRO 5650GE (six
  cores with SMT, twelve CPUs, AVX2, 16 MiB of last-level cache), the
  same build and profile, lab run 20261212-054226-e5b0, with a 4K
  dummy plug on its HDMI port.
- **No screen was shown at 4K.** Radix shows both machines' screens
  through the framebuffer their firmware set up, which it cannot change
  (`kind=firmware`, `sets_modes=0`), and both firmwares chose 1920 by
  1080, Lenovo 1's with the 4K plug in. The on-screen 4K rows wait for a
  display driver that sets modes on these GPUs.
- **A Linux host** (a 4-CPU cloud machine with a 260 MiB cache, which
  flatters every copy) for the color-glyph check and the source reading.
- **The candidates:** vello_cpu 0.5's 8-bit pipeline (`vello-u8`) and its
  floating-point pipeline (`vello-f32`); tiny-skia 0.12 built for
  baseline x86-64, as Radix builds it (SSE2); and a fine stage of DukUI's
  own on `vello_common`'s strips that blends in linear light in half
  floats (`own-f16`), the stage wide windows need.
- **Glyphs** were drawn two ways: by vello_cpu's own glyph path, which
  rasterizes each glyph's outline every frame (`outlines`), and from
  coverage rasterized once and cached, painted a run at a time in the
  run's color by the spike's own mask stage (`masks`), plain scalar Rust.
  vello_cpu 0.5 has no call that paints a run of cached coverage through
  its fine stage, so the `masks` path ends vello's pass before each run
  to keep the scene's order.
- Each row is the median and 99th percentile of 90 to 400 frames after
  a warm-up; the office desktop's runs varied by under 1 percent.

## Results on the office desktop

Milliseconds, median / 99th percentile, one thread unless stated.

| Scene | vello-u8 outlines | vello-u8 masks | vello-f32 masks | tiny-skia masks | own-f16 masks |
| --- | --- | --- | --- | --- | --- |
| A window of text at 1920 by 1080 (6,657 glyphs), full redraw | 15.1 / 17.8 | **3.15 / 3.17** | 13.2 / 13.2 | 3.30 / 3.33 | 10.2 / 10.3 |
| The same, one line redrawn (typing) | 0.31 / 0.31 | **0.08 / 0.08** | 0.30 / 0.31 | 0.08 / 0.08 | 0.21 / 0.21 |
| Scrolling at 1920 by 1080: 30 new rows a frame, the view composited from the ring | 0.97 / 1.16 | 0.91 / 1.02 | 1.20 / 1.44 | 0.91 / 1.18 | 1.10 / 1.24 |
| Scrolling at 3840 by 2160, scale 2: 60 new rows a frame | 4.41 / 4.77 | 4.35 / 4.70 | 5.56 / 6.40 | 4.46 / 5.42 | 5.10 / 5.52 |
| A Mail-like window at 3840 by 2160 (4,095 glyphs), full redraw | **18.5 / 18.5** | 22.8 / 22.9 | 249 / 250 | 24.2 / 24.3 | 42.4 / 42.5 |
| The same on two threads, a band each | **10.3 / 10.4** | 14.3 / 14.4 | 135 / 135 | 20.3 / 20.4 | 24.0 / 24.1 |
| A page push at 3840 by 2160: the new page into a pooled layer, the slide composited | **9.64 / 9.69** | 11.2 / 11.2 | 92.9 / 93.0 | 14.2 / 14.3 | 34.9 / 35.0 |
| A resize drag at 3840 by 2160, 30 steps, each a new buffer and a full redraw, two threads | 17.9 / 28.9 | 19.6 / 32.5 | 88.1 / 152 | 24.7 / 37.9 | 25.8 / 41.4 |

20,000 glyphs at 3840 by 2160 and scale 2, a window of text drawn whole:

| Path | Frame | A glyph |
| --- | --- | --- |
| vello-u8, its own outlines | 67.7 ms | 3,383 ns |
| vello-u8, its own outlines, hinted | 64.8 ms | 3,242 ns |
| vello-u8, its experimental atlas (images of glyphs, gray only) | 37.1 ms | 1,855 ns |
| **vello-u8, cached coverage, gray** | **24.7 ms** | **1,233 ns** |
| vello-u8, cached coverage, LCD | 41.7 ms | 2,084 ns |
| tiny-skia, cached coverage, gray / LCD | 26.7 / 43.9 ms | 1,337 / 2,193 ns |
| own-f16, cached coverage, gray / LCD | 50.7 / 52.2 ms | 2,536 / 2,611 ns |
| vello-f32, its own outlines | 108 ms | 5,397 ns |

The cache held 100 glyphs: 25 KB in gray, 75 KB in LCD text.

Copies, at 1920 by 1080 and 3840 by 2160:

| Copy | 1080 | 4K |
| --- | --- | --- |
| The whole picture into the buffer's memory file with `write_at` (the fallback of section 35.3) | 1.07 ms, 7.8 GB/s | 4.30 ms, 7.7 GB/s |
| Every row into the mapped buffer, ordinary stores | 0.87 ms | 4.24 ms |
| Every row into the mapped buffer, non-temporal stores | **0.58 ms** | **2.79 ms** |
| The view composited from a scroll ring, ordinary / non-temporal stores | 0.83 / 0.57 ms | 4.18 / 2.83 ms |
| A page push's slide frame, ordinary / non-temporal stores | | 4.51 / 3.01 ms |
| The first touch of a new buffer's pages | 4.0 ms | 16.0 ms (504 µs a MiB) |

A copy of 256 MB, bytes read and written each second (section 44.1's
measure of copy bandwidth): 22.8 GB/s on four threads, 23.4 on two and
19.7 on one with non-temporal stores; 14.8 GB/s on four or two threads
with ordinary stores. The office desktop passes the 20 GB/s line on every
CPU and on the two threads a frame fans out to, with the row write and
only with it.

Ten windows at 3840 by 2160, three visible: a visible window holds
120 MB (two buffers, a list's ring layer with its bands, and one pooled
layer), a hidden one 33 MB, 593 MB in all; the resident memory grew by
the same 593 MB.

## Results on a second desktop

Lenovo 1, the same scenes; milliseconds, median / 99th percentile, one
thread unless stated. The order of the candidates is the office
desktop's in every scene.

| Scene | vello-u8 outlines | vello-u8 masks | vello-f32 | tiny-skia | own-f16 |
| --- | --- | --- | --- | --- | --- |
| A Mail-like window at 4K redrawn whole, one thread | **14.2 / 14.5** | 17.0 / 17.1 | 145 / 146 | 20.2 / 20.3 | 28.6 / 28.7 |
| The same, two threads in bands | **9.13 / 9.28** | 14.0 / 14.2 | 78.8 / 78.9 | 19.6 / 19.9 | 17.3 / 17.6 |
| Scrolling at 4K, new rows drawn and the view composited | 4.56 / 4.73 | 4.51 / 4.68 | 5.13 / 5.57 | 4.72 / 5.53 | 5.02 / 5.31 |
| A page push at 4K, first frame | **9.40 / 9.55** | 10.3 / 10.4 | 54.6 / 54.6 | 13.8 / 14.0 | 25.7 / 25.8 |
| A resize drag at 4K, a new buffer each step, two threads | 11.3 / 18.9 | 10.9 / 24.9 | 51.2 / 87.4 | 17.2 / 30.5 | 16.4 / 26.7 |

20,000 glyphs at 4K and scale 2, a nanosecond count a glyph: 2,474 for
vello_cpu's outlines, 1,518 for its atlas, **810 from cached coverage in
gray** and 1,349 in LCD text. The scalar level and SSE2 drew bit for bit
alike; AVX2 differed by 1 in 10 bytes, as on the office desktop. Ten
windows took 593 MB, as computed.

| Copy | 1080 | 4K |
| --- | --- | --- |
| The whole picture with `write_at` | 0.45 ms | 5.60 ms |
| Every row into the mapped buffer, ordinary stores | **0.20 ms** | 4.49 ms |
| Every row into the mapped buffer, non-temporal stores | 0.35 ms | **2.87 ms** |
| The first touch of a new buffer's pages | 1.7 ms | 7.3 ms (232 µs a MiB) |

Copy bandwidth with non-temporal stores: 20.8 GB/s on one thread, 21.3
on two and 18.4 on twelve; with ordinary stores, 12.4 at most. **A 1080
frame fits in this machine's 16 MiB cache, and there ordinary stores
were 1.75 times as fast as non-temporal ones**, which skip the cache;
on the office desktop, whose cache is 6 MiB, the 1080 frame does not fit
and non-temporal stores won at both sizes.

## What the sources say (fact 2)

Paths are in each crate's published source: vello_cpu and vello_common
0.5.0, fearless_simd 1.3.0, kurbo 0.13.1, color 0.3.3, glifo 0.6.0,
tiny-skia 0.12.0.

- **Blending.** vello_cpu's 8-bit pipeline blends premultiplied sRGB
  values, as standard windows need (`src/fine/lowp/mod.rs:481-500`). Its
  floating-point pipeline blends the same encoded values in floats, so it
  buys precision, not linear light, at 3 to 13 times the cost above.
- **No half-float or linear target.** vello_cpu draws into premultiplied
  RGBA at 8 bits (`vello_common` `src/pixmap.rs:18-26`), so wide windows
  keep DukUI's own fine stage.
- **No call paints a run of cached coverage.** The public calls are fills,
  strokes, `glyph_run`, layers and masks (`src/render.rs:274-995`); a mask
  is the size of the whole context (`src/render.rs:725-731`), and
  `glyph_run` rasterizes outlines every frame or, with its experimental
  atlas, paints each glyph as a tinted image, in gray only
  (`src/text.rs:214-254`, `438-443`).
- **Its threads are its own.** The multithreaded mode builds a rayon pool
  of its own (`src/dispatch/multi_threaded.rs:115-119`) and takes no
  outside pool; bands of single-threaded contexts drew the Mail window
  1.8 times as fast on two threads.
- **SIMD.** `Level::new()` needs fearless_simd's `std`
  (`src/lib.rs:452-470`) and picked AVX2 on the office desktop; without
  it the level falls back to SSE2 (`vello_cpu` `src/render.rs:170-173`).
  The scalar level and SSE2 drew the Mail window bit for bit alike; AVX2
  differed from them in 10 bytes of 33 million, by 1, and AVX-512 the
  same. The difference is `mul_add`, fused on AVX2, AVX-512 and NEON and
  rounded twice on SSE2 and the scalar path, in `vello_common`'s
  flattening of cubic curves (`src/flatten_simd.rs:515-533`).
- **`hypot` is already exact.** The flattening of quadratic curves calls
  kurbo's `Vec2::hypot`, which is the square root of a plain sum of
  squares (`kurbo` `src/vec2.rs:61-63`, `91-93`, `116-118`); no library
  `hypot` is reached. So the change sent upstream is the cubic
  flattening's `mul_add`, made `mul_add_precise` (fused on every level,
  fearless_simd `src/math.rs:114`) or a separate multiply and add.
- **What reaches a transcendental function** in `vello_common`: every
  stroke through kurbo's stroker (`src/flatten.rs:250-256`), blurred
  rounded rectangles through `f32::hypot` and `exp`
  (`src/encode.rs:965-966`, `43`), the Gaussian blur through `powf`
  (`src/filter/gaussian_blur.rs:243`), and gradients in a space other
  than sRGB through color's conversions (`src/encode.rs:386-417`). kurbo
  and color use `libm` only with their `std` off, and `std` wins
  (`vello_common` `src/lib.rs:23`). A build of all five without `std` and
  with `libm`, beside fearless_simd with `std`, compiles.
- **Color glyphs.** vello_cpu draws COLR glyphs and bitmap (CBDT) glyphs
  in color through glifo (`src/colr.rs:47-106`, `src/glyph.rs:36`); the
  bitmaps need its `png` feature, which needs `std`. The lab image holds
  no color font, so this was checked on the Linux host only.
- **tiny-skia** chooses its SIMD when compiled (`src/wide/u32x4_t.rs:9-16`),
  so built for baseline x86-64 it runs SSE2 everywhere.

## What it settles

- **The renderer** is vello_cpu's 8-bit pipeline (ADR 1051). It led or
  tied every scene, drew the Mail window 1.3 times as fast as tiny-skia on
  one thread and twice as fast on two, and brings strokes, gradients,
  blurred rectangles and color glyphs that tiny-skia lacks.
- **Glyphs** are painted from cached coverage a run at a time: 2.7 times
  as fast as vello_cpu's own outlines on a wall of text. Ending vello's
  pass before each run costs as much as it saves where runs are short
  and many (the Mail window: 22.8 ms against 18.5 with outlines), so the
  call that paints a run inside the fine stage is needed before PR 2b,
  and the mask stage is written on fearless_simd, not as the spike's
  scalar loop: at 1.2 µs a glyph, a full window of text at 4K is still
  more than a frame on one thread.
- **Pixels across threads.** Two bands gave pixels that differed from one
  pass by 1 in the lower band, since the band's geometry is translated
  and rounds differently in `f32` (tiny-skia differed by up to 14 at the
  seam). DukUI therefore draws every layer in one grid of tiles anchored
  at the layer's origin, with each tile's transform the same whichever
  thread draws it, and the render thread alone draws the same tiles: so
  the pixels are the same on one core or sixty-four, as section 38.4
  requires.
- **The copy** (ADR 1079): drawing into the mapped buffer with the
  non-temporal row write takes a full 4K frame's copy from 4.30 ms to
  2.79 ms (5.60 to 2.87 ms on Lenovo 1) and drops the picture's 33 MB
  and its pass. A pass that fits in the last-level cache is written with
  ordinary stores, which were faster there and leave the rows in the
  cache for windowd's read. Radix gives no such
  mapping to a file whose descriptor goes to windowd today, but its seals
  allow one (ADR 0614's `future_write`), once windowd maps `wl_shm` pools
  read-only: Smithay 0.7 maps them with write access
  (`src/wayland/shm/pool.rs:262-273`), which the seal refuses.
- **Memory files have base pages only and no hole punch.** A new 4K
  buffer costs 16 ms of page faults on first touch, which is why each
  step of the resize drag above missed its budget: with buffers made at
  the output's size once and reused (section 35.5's reserve), a step at
  full size is the redraw's 10.4 ms on two threads.

## Budgets on the office desktop

| Row of section 44.1 | Budget | Measured, or the parts it is made of |
| --- | --- | --- |
| Scrolling at 4K | 12 ms at the 99th percentile | 4.7 ms drawing and compositing; the copy to windowd (2.8 ms mapped, 4.3 ms with `write_at`) comes on top. Holds |
| A page push at 4K | First frame 12 ms at the 99th percentile | 9.7 ms on one thread. Holds |
| Resizing at 4K | 16 ms at the 99th percentile | 10.4 ms with reused buffers on two threads; 28.9 ms when each step makes a buffer. Holds only with the reserve |
| Typing | 4 ms median | Drawing a line costs 0.08 ms. Not decided by drawing |
| Copy bandwidth | 20 GB/s | 22.8 on four threads, 23.4 on two. The 4K full-window rows are budgets on this machine |
