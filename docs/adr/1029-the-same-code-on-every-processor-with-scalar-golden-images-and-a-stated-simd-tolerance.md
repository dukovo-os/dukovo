<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1029. The same code on every processor: no processor-specific code, scalar golden images with a stated SIMD tolerance, no fused arithmetic, and the same results on any number of cores

- Status: Accepted
- Date: 2026-12-12

## Context

Dukovo runs on x86-64 today, and its roadmap adds AArch64 (Phase 48) and
RISC-V (Phase 49). DukUI is written so that each port is a build of the
same code, with no change to the API in any language (section 40.2).

Three things differ between processors in a renderer. SIMD levels differ:
`fearless_simd` picks SSE4.2, AVX2, AVX-512 or NEON when the app starts,
and some of its operations give results that depend on the hardware.
Fused multiply-add differs: a processor with FMA fuses `a * b + c` in the
crates that call `mul_add`, and one without it does not. And the math
library differs: the C library's `pow`, `exp` and `sin` give different
last bits by processor and by the SDK's host.

The renderer spike and PR 2b measured how far these reach. Rust's own
`f32` and `f64` methods are inherent, so when `std` is linked anywhere in
a program's graph, `powf`, `exp`, `hypot` and `sin` shadow the `libm`
trait methods inside kurbo, peniko and vello, whatever their features
say. The programs' workspace builds kurbo with `std` already (SVG
decoding uses it), so the renderer's crates are built with `std` too, and
their features cannot keep them on `libm`. Other `mul_add` calls remain
in `vello_common` (strip coverage, tiles, encode) and in `vello_cpu`
(high-precision paths, images); they fuse on AVX2, AVX-512 and NEON and
not on the scalar level or SSE4.2.

## Decision

- **No processor-specific code in DukUI.** Its own crates have no
  assembly, no SIMD intrinsics and no `cfg(target_arch)`. SIMD lives in
  the crates beneath, chiefly vello_cpu through `fearless_simd`, which
  picks the best level at start and always has a scalar path.
  `dukui-render` passes `Level::new()` to vello_cpu, and
  `Level::fallback()` in tests.
- **Only the scalar path is the same everywhere.** Golden images are
  taken at the scalar level, so they are identical on every processor and
  every CI machine. The SIMD paths stay within 1 in a channel of the
  scalar path, and a test draws the golden images' scenes on the best
  level the machine has and checks that; CI's machines bring AVX2, and
  NEON under QEMU. The patch to the cubic flattening's `mul_add`
  makes the lines a curve flattens into the same on every level; the
  other `mul_add` calls remain.
- **Golden images on four hosts are the check.** The same scenes are
  drawn and compared bit for bit on Linux, macOS, Windows and AArch64
  Linux under QEMU. A build of a test app that adds kurbo and peniko with
  their defaults would prove nothing these do not, and is not made.
- **Plain arithmetic and `libm`.** Layout, motion and what `dukui-render`
  computes (color conversion, tone mapping, the dither) use plain IEEE
  arithmetic, which Rust never fuses, and take powers, roots, `exp`,
  `sin`, springs and transfer curves from the pure-Rust `libm` crate.
  Square root, floor, ceiling and rounding are exactly rounded on every
  processor and are taken from `std`.
- **No kurbo or vello function that reaches a transcendental one.**
  `dukui-render` hands vello_cpu fills only. It expands strokes with its
  own stroker, builds each gradient's sRGB ramp itself, and does its own
  blurs and shadows, so none of the crates' `pow`, `exp`, `hypot`, `atan2`
  or `sin` is called.
- **The crates build with `std`, `libm` on.** Building them without
  `std` would keep them on `libm` only in a graph without `std`, which no
  program has, so no lint checks their features; what keeps the pixels
  the same is the rule above, and the golden images check it.
- **The same results on any number of cores.** Parallel work is cut into
  pieces by its size alone and joined in a fixed order, so the number of
  cores changes the time a frame takes, never its pixels (sections 38.4
  and 38.5).
- **C and C++ apps** build with `-ffp-contract=off`, since their
  compilers may fuse on AArch64 and RISC-V. Go may fuse on any processor,
  so a canvas drawn in Go is compared within the SIMD tolerance.

## Alternatives

- **Golden images at each processor's own level.** Each image would
  differ in its lowest bits, so a test could compare nothing but within a
  tolerance, and a regression of 1 in a channel would go unseen.
- **Replacing the fused calls in vello's crates with a fork.** A fork of
  two large crates for last-bit equality of a path no golden image uses.
  The flattening patch is written to be sent upstream, where every user
  gains it.
- **A test app with the crates' default features.** It would show the
  shadowing by `std` that is already known, and would not show the pixels
  of `dukui-render`, which the golden images do.

## Consequences

- A layout and a drawing of `dukui-render` are the same to the bit on
  every processor, and a pixel an app shows through a SIMD level is
  within 1 in a channel of it.
- CI's x86-64 machines test AVX2 and not SSE4.2 or AVX-512 on their own,
  and its AArch64 runs under QEMU test NEON. The lab covers AVX-512 on
  each release, on a machine that has it. RISC-V runs the scalar path
  until `fearless_simd` has a vector one.
- Image decoders may differ by processor (the JPEG inverse transform), so
  golden images use PNG images only, and each decoder has its own tests
  with a tolerance.
- `dukui-render` carries about 1,000 lines of stroker and the gradient
  ramps. Section 36.3's upstream list keeps the feature by which `libm`
  wins in kurbo and color; with the finding above it needs every float
  call in those crates made explicit, which is a design change upstream.
- When a port lands, CI runs DukUI's unit tests, golden images and
  conformance suite on that processor under QEMU, and the lab adds a
  machine of it to the speed table.
