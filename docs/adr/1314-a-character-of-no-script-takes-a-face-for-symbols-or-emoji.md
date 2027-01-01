<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1314. A character of no script takes a face for symbols or for emoji, and Noto Color Emoji is in the image

- Status: Accepted
- Date: 2026-12-28

## Context

Text takes a fallback face by script (ADR 1025). Arrows, signs of mathematics,
shapes and emoji are of no script, so they took the face of the letters around
them, and were boxes where that lacks them: Noto Sans has no arrow and no emoji.
People write emoji in the names of files, in messages and in their own names, and
DukUI's picker offered 1,900 of them as boxes.

An emoji is often several characters that are one picture, and some characters
are a letter in one place and a picture in another. Unicode says which in
`emoji-data` and in the grammar of UTS 51.

## Decision

- **The index says which faces these are**, by the tags that ISO 15924 has for
  them: `Zsym` for symbols and `Zsye` for emoji (dukovo-font-index(5)). What
  makes a face one is decided by its tables as the index is made, and never by its
  name. Only a face that paints emoji in colors is one for emoji.
- **DukUI asks for each sign by itself.** What the faces of the letters have, they
  draw. For what they lack, up to eight families for symbols are looked
  through, and then up to eight for emoji, the earliest folder's first (ADR 1313), and
  the first that has the sign draws it. So a file is read only when a text has a
  sign that all before it lack.
- **An emoji is drawn in colors where Unicode says so**: by its
  `Emoji_Presentation`, or by U+FE0F, a joiner, a skin's color, a key's frame or
  a flag's letters in it. It is a letter with U+FE0E. A letter that only the font
  of emoji has is drawn from that, as colors are better than a box.
- **What no face has is a box of the text's own face**, one for each character that
  is not known, and never nothing.
- **Noto Color Emoji is in the image**, in its form with outlines and colors (COLR,
  version 1): 4.8 MB, sharp at every size, and drawn by the code that draws
  letters. DukUI draws no bitmaps of glyphs.
- **Noto Sans Math, Noto Sans Symbols and Noto Sans Symbols 2 are in the image**:
  1.9 MB, for the arrows, the signs of mathematics, the shapes and the other
  symbols that Noto Sans and JetBrains Mono lack. A text's own family is asked
  first, as before.
- **Letters that a face for symbols has are for formulas.** Noto Sans Math has Arabic
  ones that never join. A script that only such a face writes counts as one the
  image lacks: a bundle's font for it is read and comes first, in DukUI as in
  titles, the terminal and the sign-in screens.
- **Colors stay in high contrast and under a selection**, and are dim where the
  control is.
- **Titles, cards, the terminal and the sign-in screens show a box for an emoji**,
  as they draw letters by code that paints no color layers of version 1. Such a
  glyph has no outline to fall back on, so with the font in hand an emoji would be
  a gap, and a card would say Ada for Ada with a crown. They leave out the files
  that the index lists for emoji alone.

## Alternatives

- **A list of the ranges of Unicode that are symbols, with a font for each.** It is
  out of date with the next version of Unicode, and knows nothing of what a font has.
- **Emoji as pictures of their own, outside the text.** The caret, a line's end,
  copying and a screen reader would each have to know them.
- **The font with bitmaps.** 10.6 MB, soft on a screen of high density, and a second
  way to draw a glyph.
- **The font of emoji in one color.** Small, and hard to tell apart in small text:
  most of a flag or a heart is its color.
- **The font in a bundle beside the scripts'.** Notifications and the picker need it on
  every computer with a desktop.

## Consequences

- An app's first emoji costs it one read of 4.8 MB, and that memory until
  programs share the pages of a font (ADR 1025).
- An emoji of a newer Unicode is a box, or its parts beside each other, until the
  font is updated.
- A text has at most 512 stretches in which an emoji goes before letters of the same
  character, such as a digit on a key; one after them is drawn by the first face
  that has it. It keeps a hostile text from costing more than its length.
