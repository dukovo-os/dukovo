<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0873. The desktop's words are set in Noto Sans, and in the consoles' letters without it

- Status: Accepted
- Date: 2026-11-29

## Context

windowd wrote every word of its own, a window's title, a menu's
lines, a notification, in the consoles' letters: one bitmap font,
eight pixels wide and sixteen high (ADR 0719). That was right for a
first frame and wrong for a desktop: one size, one weight, no letters
beyond the font's few hundred, and a title that looks like a terminal.

The terminal already draws text with cosmic-text and swash, in
JetBrains Mono (ADR 0864). The boot tests draw the frame on the build
machine and compare bytes, so the desktop's words have to come out the
same there.

## Decision

- **The desktop's own words are set in Noto Sans**: the titles of
  windows, the menus and lists, the banners and the tips. The theme
  names the family and the families tried after it (`[fonts]`), and
  gives each kind of words its size, and the two heavier kinds their
  weight (`[text]`, ADR 0870).
- **The port `noto-sans` installs four faces**, regular, italic,
  semibold and bold, as the Noto project publishes them, under
  `/system/resources/fonts`. They are the hinted TrueType files:
  their instructions set a letter's strokes on whole rows of pixels,
  which keeps small words sharp on a screen of ordinary density. The
  licence is the SIL Open Font License 1.1.
- **cosmic-text finds and shapes, swash draws**, the versions the
  terminal uses. A glyph is drawn once at each size and kept. It
  stands at a quarter of a pixel across and at a whole pixel down, so
  words are evenly spaced and their lines are sharp. There is no
  subpixel colour: grey cover only, which is right on every kind of
  panel and the same in every comparison.
- **A letter the family lacks comes from the theme's fallbacks, then
  from any installed font** that has it, by script. A title in another
  script is laid out in its own direction and stays after the icon.
- **A title too wide for its bar ends in an ellipsis.** A banner's
  body is cut into lines by the widths of its words.
- **Without the theme's family the desktop writes in the consoles'
  letters**, at the sizes it would have asked for, and says so once in
  its log. A minimal image without the fonts has a desktop all the
  same. Tests that compare bytes without an image write in them too.
- **The host draws what windowd draws.** The boot tests read the fonts
  from the image they boot, and a unit test holds the tool's lock file
  and the programs' to the same versions of every crate that finds,
  shapes or draws a glyph.

## Alternatives

- **Inter.** A fine face for screens, with fewer scripts: Noto Sans
  with its sister families covers nearly every script there is, in
  one design, which is what an operating system's own words need.
- **Keep the bitmap font and add sizes.** Each size is a font to draw
  by hand, and none has more letters.
- **FreeType and HarfBuzz as C ports.** Two more C libraries in every
  program that writes a word, where the Rust crates are already in the
  terminal.
- **Subpixel rendering.** Sharper on a panel whose layout is known
  and coloured fringes on every other, and the layout would enter
  every comparison of a screen.

## Consequences

- The image grows by the four faces, about 2.4 MB.
- windowd reads the fonts once, when it starts or when a theme names
  another family, and keeps each glyph it has drawn.
- A change of version of cosmic-text or swash is made in both lock
  files at once, or a test fails before any boot test does.
- The UI kit (1.4) will set programs' words the same way, from the
  same files.
