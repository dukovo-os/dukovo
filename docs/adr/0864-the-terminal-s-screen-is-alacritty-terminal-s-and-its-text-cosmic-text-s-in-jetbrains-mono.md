<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0864. The terminal's screen is alacritty_terminal's, and its text cosmic-text's, in JetBrains Mono

- Status: Accepted
- Date: 2026-11-29

## Context

A terminal emulator is three hard things that are none of them
Dukovo's to invent: what the control sequences of forty years of
terminals mean, how a line of text in any script becomes glyphs, and
how a glyph's outline becomes pixels. Programs are written against
xterm's behaviour; a screen that differs from it in a corner is a
program that draws wrongly.

The system's console (consoled) has a screen of its own, for a fixed
bitmap font on the kernel's framebuffer. It knows the sequences a
console needs and no more, and draws no outline font.

## Decision

- **The screen is `alacritty_terminal`'s** (Apache-2.0): the grid,
  the lines kept, the parser of control sequences, the selection and
  the modes, as the Alacritty terminal uses them. The terminal gives
  it the bytes a tab's program wrote and reads the grid to draw. It
  uses none of that crate's own threads or its pseudo-terminal code:
  the tab's terminal is opened by `sysapi`, and one thread reads
  every tab in `poll`.
- **Text is shaped and laid out by `cosmic-text`** (MIT OR
  Apache-2.0), with the fonts it is given and no system font
  database, and **rasterized by `swash`** (MIT OR Apache-2.0),
  which it brings. A glyph is drawn once at a size and kept.
- **The typeface is JetBrains Mono** (OFL-1.1), which comes with the
  image at `/system/resources/fonts/jetbrains-mono/`, as a port of
  its own: regular, bold, italic and bold italic. A character it
  lacks is taken from another font beside it, and shows as an empty
  box otherwise.
- **Lines and blocks are drawn by the terminal** (U+2500 to U+259F),
  from the cell's own size, so that a box's lines meet from cell to
  cell at any size, which a font's glyphs do not promise.
- **The cells are whole pixels, and text is shaped a cell at a
  time**: a character and what combines with it. A cell's width is
  the font's advance at the text's size, rounded, so columns line up
  whatever stands beside a letter, and the typeface's ligatures are
  not made.
- **The terminal's pixels are drawn on the processor** into memory
  files the window server maps (ADR 0851). Only the rows that changed
  are drawn and sent.
- **The keyboard's layout is read with libxkbcommon**, the library
  the window server makes the layout with.

## Alternatives

- **consoled's screen.** It would have to learn the alternate screen
  with scrollback rules, wide and combining characters, the mouse
  modes, bracketed paste and OSC sequences: a second
  `alacritty_terminal`, with fewer programs tested against it.
- **`vte` alone**, the parser, with a grid of Dukovo's own. The
  parser is the small part; the grid's reflow on resize and its
  selection are where terminals differ and break.
- **A terminal ported whole** (Alacritty, foot, WezTerm). Each brings
  its own window code and drawing, for OpenGL or for a toolkit Dukovo
  does not have, and none draws tabs in a title bar it shares.
- **FreeType and HarfBuzz**, in C. Two more libraries to port and
  link, where the Rust crates build for Radix as they are.
- **A font of the image's console** (Spleen, a bitmap). A desktop's
  text is scaled with its screen; a bitmap is one size.

## Consequences

- The terminal behaves as Alacritty does toward a program, and a fix
  there comes with the crate.
- The bundle carries the crates' code; their licenses and notices are
  in its SBOM, and their projects are in `credits/`.
- The image grows by the four font files, about 1 MB, which the UI
  kit will use for fixed-width text too.
- Colour emoji are not drawn in colour: the terminal draws each
  cell's glyph in the cell's colour.
- Drawing on the processor is fast enough for a terminal's rows; a
  whole window of text is redrawn only on a resize or a scroll.
