dukovo-font-index(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-font-index - the index of the system's fonts

# SYNOPSIS

_/system/resources/fonts/index_

# DESCRIPTION

The font index lists the faces of the fonts in _/system/resources/fonts_:
for each face its family, style, weight and width, the scripts it can
draw, the file it is in and its number in that file, and whether every
glyph takes one width. A DukUI program reads the index when it starts
instead of opening every font file, and reads a face's file only when
text first needs the face (ADR 1025).

The image build writes the index after the font ports (*noto-sans* and
*jetbrains-mono*) install, from the font files the image holds and no
others. The writer
and the reader are the *font-index* crate. The same fonts always give
the same bytes.

# FORMAT

Every number is little-endian. The file has three parts, one after the
other with nothing between and nothing after: a header of 24 bytes, one
record of 36 bytes for each face, and the strings.

*Header*

[[ *Offset*
:[ *Size*
:< *Field*
|  0
:  8
:  The magic, *DKFONTIX* in ASCII.
|  8
:  4
:  The version of the format, 1. A reader refuses any other.
|  12
:  4
:  How many faces follow.
|  16
:  4
:  How many bytes the strings take.
|  20
:  4
:  The CRC-32 (IEEE 802.3, as zlib computes it) of every byte after the
   header.

*Face*

The faces are sorted by family, then style, weight, width, file and
number. A string is two 4-byte numbers: where it starts in the strings,
and how many bytes it takes.

[[ *Offset*
:[ *Size*
:< *Field*
|  0
:  8
:  The family, a string: the typographic family (ID 16) of the font's
   *name* table, or its family (ID 1) where it has none.
|  8
:  8
:  The file, a string: the path of the font file relative to the fonts
   folder, its parts joined by */*. No part is empty, *.* or *..*.
|  16
:  8
:  The scripts, a string of ISO 15924 tags of four letters each, such as
   *ArabLatn*, sorted. A face covers a script when its *cmap* maps a
   code point of the script and more than half of a small set of letters
   common in it.
|  24
:  4
:  The face's number in its file: 0 in a *.ttf* or *.otf*, its place in a
   *.ttc*.
|  28
:  2
:  The weight, *OS/2*'s *usWeightClass*: 400 is regular and 700 bold.
|  30
:  2
:  The width, *OS/2*'s *usWidthClass*: 5 is normal.
|  32
:  1
:  The style: 0 upright, 1 italic, 2 oblique.
|  33
:  1
:  Flags. Bit 0 is set for a monospaced face (*post*'s *isFixedPitch*);
   the other bits are 0.
|  34
:  2
:  0.

*Strings*

The strings follow the faces. They are UTF-8, and each is stored once,
however many faces name it.

# READING

A reader trusts no field before it has checked it. It refuses a file
with another magic or version; a length that is not the one its counts
give; a checksum that does not match; a string outside the strings or
that is not UTF-8; an empty family; a file path that leaves the fonts
folder; a script that is not four ASCII letters, or scripts out of order
or listed twice; a style above 2; a flag or a reserved byte that is
set; or faces out of order or listed twice. A file of another version
is refused with the number of its version, and the index is written
again by the system's own *font-index*.

A scan of a fonts folder lists every *.ttf*, *.otf* and *.ttc* file
below it, links to folders not followed. A face with no character map is
left out, since no text can be set in it.

A DukUI program whose index is missing or refused scans the fonts folder
in its place, and writes one line to its log that says why. When the
scan fails too, the program has no fonts and draws no text, and the line
says that as well.

# FILES

_/system/resources/fonts/index_
	The index.

_/system/resources/fonts/_
	The fonts it lists, with the paths it names relative to this folder.

# NOTES

When text shows in the wrong font, list the faces of the index and
compare them with the fonts folder: a face installed after the index
was written is missing from it, and a face whose file cannot be read is
skipped.

Fonts that an app carries in its own bundle are not in the index.

# SEE ALSO

*dukui*(1)
