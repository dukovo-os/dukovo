<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1030. Colors carry their space; standard windows are 8-bit sRGB and blend in sRGB values; wide windows are half floats in linear light; HDR is tone-mapped to the display

- Status: Accepted
- Date: 2026-12-12

## Context

Every system DukUI is compared with draws a standard-range window in sRGB
values at 8 bits a channel, and a wide-color or HDR window in linear light
in half floats: Core Animation with extended-range surfaces, Windows with
scRGB swap chains, Android with its half-float windows. Translucent
tokens in the design spec are drawn in sRGB values, so a renderer that
blended them in linear light would not match the spec.

vello_cpu's 8-bit pipeline blends premultiplied sRGB values, and its
floating-point pipeline blends the same values at 3 to 13 times the cost
(ADR 1051). vello_cpu has no half-float or linear-light target.

## Decision

- **Two kinds of window.** A standard window is every window until windowd
  manages color (Phase 30), and after that every window that shows
  nothing wider than sRGB or brighter than white. A wide window shows
  wide-color or HDR content on a display that can show it. A window
  becomes wide when such content first shows on such a display, and
  standard again a few seconds after the last of it is gone. The change is
  a resize: layers are drawn again in the new format.
- **What each stores.** A standard window keeps its picture and each layer
  as premultiplied sRGB at 8 bits a channel, 4 bytes a pixel, and gives
  windowd `ARGB8888`. A wide window keeps premultiplied extended linear
  sRGB in half floats, 8 bytes a pixel, and gives windowd `XRGB2101010`
  where nothing is see-through or HDR, and `ABGR16161616F` otherwise.
- **Standard windows blend in sRGB values.** vello_cpu's 8-bit pipeline
  paints and blends, and the floating-point pipeline is not used.
- **Wide windows are drawn by DukUI's own fine stage** in linear light in
  half floats, in Phase 30. Until then no window is wide.
- **Colors carry their space.** A `Color` names sRGB, Display P3 or
  extended linear sRGB, and tokens are sRGB. A display list converts each
  color once into the window's format. In a standard window, a color wider
  than sRGB is brought inside it keeping its hue and lightness, as CSS
  Color 4's gamut mapping does, never by clipping each channel, and a
  color brighter than white is tone-mapped.
- **Gradients** build their ramp in the gradient's own space (Oklab unless
  the app names another), in floats, and store it in the window's format.
- **Pictures keep their profile.** Decoders read an embedded ICC profile or
  CICP tags. An sRGB picture needs no conversion in a standard window;
  any other is converted as it is drawn. A picture with no profile is
  sRGB.
- **Output.** HDR content brighter than the display can show is tone-mapped
  to the headroom windowd reports, or to standard range where there is
  none, so SDR content never changes.
- **Dither.** Where floats are stored at 8 bits (a gradient's ramp, a
  converted picture, a blur, a shadow), the renderer adds a fixed ordered
  dither keyed to the pixel's place in its layer, so scrolled rows keep
  their pattern.

## Alternatives

- **Linear light for every window.** Twice the memory and work for the
  windows nearly everyone sees, and translucent tokens would look
  different from the design spec.
- **One format with a profile tag for every window.** Leaves the blend in
  whatever space the window is tagged with, and every blend would need
  the conversion.
- **Clipping out-of-gamut colors per channel.** Shifts hue; gamut mapping
  keeps it.

## Consequences

- Memory and work stay at 4 bytes a pixel for standard windows. At 1920
  by 1080 a standard picture is 8.3 MB and a wide one 16.6 MB.
- Color conversion, tone mapping and the dither use plain IEEE arithmetic
  and `libm` (ADR 1029), so the same colors come out on every processor.
- PR 2b builds the sRGB ramps and the color conversion on `libm`,
  reads ICC profiles with moxcms for parsing only, and does the
  conversion in `dukui-render`. A profile with lookup tables (`mAB`,
  `mBA`, `lut8`, `lut16`) and a CICP code point it does not know are drawn
  as sRGB. The 8-bit gradient lookup table of vello_cpu is not dithered
  yet, so dark gradients can band.
- Wide windows, windowd's color management and the half-float fine stage
  come in Phase 30.
