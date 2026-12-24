<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1051. DukUI draws standard windows with vello_cpu's 8-bit pipeline, and glyphs from cached coverage

- Status: Accepted; a COLR color glyph is painted into an RGBA strike the cache holds beside coverage, and its key holds the text color only where a paint uses it (amended 2026-12-21; see Decision)
- Date: 2026-12-12

## Context

DukUI draws on the CPU until Phase 29 (sections 36.2 and 36.3). Its
design named vello_cpu as the renderer, tiny-skia behind the same scene
as the alternative, and a fine stage of DukUI's own in half floats for
wide windows, and left the choice, and how standard windows blend, to a
spike before any golden image is blessed.

The renderer spike (docs/spikes/dukui-renderer.md) drew seven scenes on
the office desktop of section 44.1 under Radix with vello_cpu 0.5's 8-bit
and floating-point pipelines, tiny-skia 0.12 as Radix builds it (SSE2),
and an own fine stage on `vello_common` in half floats, and read their
sources. In brief:

- vello_cpu's 8-bit pipeline led or tied every scene: a Mail-like window
  at 3840 by 2160 in 18.5 ms on one thread and 10.3 ms on two, against
  tiny-skia's 24.2 and 20.3 ms. It picks AVX2 at run time; tiny-skia
  stays on SSE2.
- It blends premultiplied sRGB values, as standard windows need. Its
  floating-point pipeline blends the same values at 3 to 13 times the
  cost.
- Glyphs painted from cached coverage a run at a time took 1,233 ns a
  glyph at 3840 by 2160 and scale 2, against 3,383 ns for vello_cpu's own
  outlines and 1,855 ns for its experimental atlas. vello_cpu 0.5 has no
  call that paints a run of cached coverage in its fine stage; ending its
  pass before each run instead cost as much as it saved where runs are
  short (the Mail window: 22.8 ms against 18.5).
- vello_cpu's multithreaded mode builds a rayon pool of its own. Bands of
  single-threaded contexts drew 1.8 times as fast on two threads, with
  pixels that differed from one pass by 1, since a band's translated
  geometry rounds differently.
- vello_cpu has no half-float or linear-light target. The own stage drew
  the Mail window in 42.4 ms, 2.3 times the 8-bit pipeline, as a scalar
  first cut.
- The scalar level and SSE2 drew bit for bit alike; AVX2 and AVX-512
  differed by 1 in about 10 bytes of a 4K frame, from the fused
  `mul_add` in `vello_common`'s flattening of cubic curves. kurbo's
  `hypot`, which its flattening of quadratic curves reaches, is already
  the square root of a plain sum of squares.

## Decision

- **Standard windows are drawn by vello_cpu's 8-bit pipeline**, blending
  premultiplied sRGB values, as every other desktop toolkit does. The
  floating-point pipeline is not used. tiny-skia is not kept as a second
  backend.
- **Wide and HDR windows are drawn by DukUI's own fine stage** on
  `vello_common`'s strips, in linear light in half floats (section 36.3),
  written on fearless_simd before Phase 30 needs it.
- **Glyphs are rasterized once to coverage**, in gray and in LCD text,
  kept in the shared cache of section 36.2, and painted a run at a time
  in the run's color inside vello_cpu's fine stage, in the scene's order.
  DukUI sends upstream the call that paints a run of cached coverage
  there before PR 2b opens; until a vello_cpu release has it, PR 2b
  carries the call in a patched copy of vello_cpu, never a pass ended
  before each run. The mask stage is written on fearless_simd. Color
  glyphs are drawn by vello_cpu (COLR) or decoded by DukUI's picture
  decoders (bitmap strikes), and cached as images.
- **A frame's large damage is drawn in tiles of one grid**, anchored at
  the layer's origin, each tile drawn by a single-threaded vello_cpu
  context with the same transform whichever thread draws it, on the CPU
  pool (ADR 1028). The render thread alone draws the same tiles. So the
  pixels are the same on one core or sixty-four (section 38.4), and a
  golden image does not depend on how many workers drew it. Of a tile
  that damage touches only the damaged part is drawn, rounded out to
  vello_cpu's own tiles of four pixels, by the same context at the same
  place, and so its pixels are those of the tile drawn whole. A layer's
  picture that lies on whole pixels over all else in a tile, as a
  scrolling list's does, is laid over the finished tile by DukUI's own
  loop with vello_cpu's arithmetic, within 1 in a channel of it at the
  picture's sides (amended 2026-12-23).
- **An outline of one width is filled as a band.** The outline of a
  rectangle, a rounded rectangle or a circle is the space between two of
  the same shape, one larger and one smaller, filled by the even-odd
  rule. The stroker's outline of the same ring counts coverage twice
  where it closes, which shows as a heavier spot, and makes the path anew
  at each frame. Dashed and other lines go through the stroker, and an
  icon keeps the outlines the stroker made of its lines (amended
  2026-12-23).
- **The level.** `dukui-render` passes `Level::new()` to vello_cpu, and
  `Level::fallback()` in tests, so golden images are the scalar path's.
  The change sent upstream for identical pixels across levels is the
  cubic flattening's `mul_add`, made the same on every level; until a
  release has it, a golden image taken at a SIMD level allows 1 in a
  channel. Section 36.3's upstream list loses the `hypot` change and
  keeps the feature by which `libm` wins in kurbo and color (amended
  2026-12-12 by ADR 1029: the flattening change makes only the lines a
  curve flattens into the same on every level, since other `mul_add`
  calls remain in `vello_common` and `vello_cpu`; only the scalar path is
  the same on every processor, and the SIMD paths stay within 1 in a
  channel).

## Alternatives

- **tiny-skia.** As fast on one thread at 1080p, but 1.3 times as slow at
  4K on one thread and twice as slow on two, fixed at SSE2 on every
  machine, with no text, no blurred rectangles and no color glyphs.
- **vello_cpu's floating-point pipeline.** It blends the same sRGB values
  as the 8-bit one, so it buys no linear light, at 3 to 13 times the
  cost.
- **vello_cpu's own glyph path or its atlas.** 2.7 and 1.5 times the cost
  of cached coverage on a wall of text, and the atlas has no LCD text.
- **vello_cpu's multithreaded mode.** Its rayon pool cannot take DukUI's
  priorities or its CPU set.

## Consequences

- PR 2b builds on vello_cpu 0.5 with the glyph-run call and the cubic
  flattening's `mul_add` sent upstream; the golden-image harness draws in
  the fixed tile grid at one, two and eight workers.
- A full window of text at 3840 by 2160 costs about 25 ms on one office
  desktop thread with a scalar mask stage; the SIMD stage and the tiles
  on the CPU pool bring a resize's redraw within its budget.
- The speed gate's sweep (ADR 1050) tried other sizes on an office desktop
  with four CPUs and on a server with 44 cores, and the chosen ones stay.
  One thread draws up to 4 tiles alone: with 8, a window drawn whole was no
  longer shared out and took 1.22 ms, not 0.71, and 3.73, not 1.05, on the
  server. 8 MiB of letters are kept at scale 1: with 1 to 16 MiB,
  typing and a change of the theme differed no more than two runs with the
  same size.
- A vello_cpu release that gains a half-float linear target may take the
  own fine stage's place (fact 2 of section 49).
- Glyph coverage is cached as dense bitmaps, 1 byte a pixel in gray and 3
  in LCD text, and each tile gathers a run's coverage into one mask and
  fills it as strips through the patched `fill_strips` (amended
  2026-12-12: the cache does not hold coverage in `vello_common`'s strip
  form, and the mask stage is plain Rust, with vello_cpu's fine stage
  painting on fearless_simd).
- Color glyphs come with bitmap strikes in PR 4b (amended 2026-12-12: PR
  2b draws a COLR glyph's outline, if it has one, and no emoji font ships
  until then). Amended 2026-12-21: a COLR glyph, version 0
  or 1, is painted through skrifa's `ColorPainter` on the same vello_cpu
  pipeline into an RGBA strike at its size and quarter-pixel phase, and
  the cache holds it as premultiplied pixels beside the coverage of other
  glyphs, counted in the same budget at four bytes a pixel and evicted in
  the same order. The text's color is part of the key of a color glyph whose
  paint uses it (palette entry 0xFFFF), and of no other, which is cached
  once. A strike is at most 512 pixels a side, or the glyph is not
  drawn, and its fills and layers cover at most 16 million pixels in all,
  each clipped to the glyph's own clips, or the glyph is drawn from its
  outline. The tile painter composes a strike untinted, after the
  run's mask. A glyph with no color table is cached and drawn as before.
