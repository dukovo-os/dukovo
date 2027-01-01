file-worker(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

file-worker - read what is inside one file

# SYNOPSIS

*file-worker* [*unpack*]

# DESCRIPTION

file-worker reads the inside of a file for programs that may reach others too
(ADR 1229). *docd*(8) asks it for small pictures and previews, *findd*(8) for the
words in a document, and *file-job*(8) for what is in an archive. DukUI, in an
app that shows a picture from the web, asks it to decode what *web-picture*(8)
fetched: a PNG, JPEG, GIF or WebP file, at most 8 MiB. It is not
started by hand: its standard input is a socket, on which the question comes
with the open file beside it, and the answer goes back the same way.

Before the file comes it lets go of all it could reach others by. What is left to
it is its own memory and the socket. It can open no file, start no program and
use no network, whatever is in the file it reads. After its one answer it ends,
and the next file gets another.

It may use 384 MiB of memory, and 4 seconds of a processor. A file that needs
more ends it, and has no preview. With *unpack* it says what is in an archive, one thing after
another, and then no time is set, since a large one takes long.

# WHAT IT READS

*Pictures*
	PNG, JPEG, GIF, WebP, BMP, ICO, TIFF, QOI, SVG and JPEG XL, up to 64
	million pixels.

*Documents*
	Office Open XML (DOCX, XLSX, PPTX), OpenDocument, EPUB and RTF.

*Archives*
	ZIP, 7Z, TAR, RAR, ISO, CAB, CPIO, AR, DEB and RPM, and what is packed with
	gzip, bzip2, XZ, LZMA, Zstandard or LZ4. A ZIP file is read with up to
	1,000,000 members whose names are up to 160 MiB together.

*Songs*
	Their tags, their length and the picture in them.

*Fonts*
	TrueType and OpenType, as a few lines set in them.

*Texts*
	Their first lines, with the colors of their language.

# EXIT STATUS

2 when it was started without a socket or could not let go of what it had, with
the reason on standard error. Otherwise whoever asked ends it.

# SEE ALSO

*docd*(8), *findd*(8), *file-job*(8), *atlas*(1)
