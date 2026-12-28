dukovo-look(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-look - how a program learns the person's look: the scheme, the colors, the sizes, the language and the units

# DESCRIPTION

A person chooses how the desktop looks and speaks: dark, light or high
contrast, a window color, how large the text is, whether anything
moves or lets the desktop show through, which language and which units.
A program that follows those choices reads them from the window
server, *windowd*(1), with the Wayland protocol *dukovo_look_v1*, and
from nothing else. It reads no settings file, no environment variable
and no theme file, so a choice reaches a program the moment the
person makes it, and a program that is not allowed to read the
person's files has the same look as any other (ADR 1024).

Every program may bind the protocol. What it carries is the person's
own look and nothing about other programs or their windows.

A program built with the UI kit has nothing to do: the kit binds the
protocol and draws with what it hears. This page is for whoever
writes a toolkit, or a program that draws its window itself.

# THE PROTOCOL

The protocol's file, with every event, is _dukovo-look-v1.xml_ of the
window protocols. The program binds *dukovo_look_v1*, version 1 to 4. The
window server sends every event below when the program binds, and
again whenever its value changes, each batch ending with *done*. A
program applies what it heard at *done* and not before, so one change
of the person's, which may alter several events, shows at once. A
change reaches every program that has bound the protocol together.
The request *destroy* ends the program's part.

*tokens*(fd, size)
	The tokens of the look, in a memory file the program reads and
	closes: the first *size* bytes are the table in the compact form
	(*COMPACT FORM*). Each program is sent a file of its own.

*scheme*(uint)
	0, dark; 1, light; 2, high contrast. A program that draws
	with the table has nothing to do with this event, which is for one
	that draws its own colors or wants to know.

*window_color*(string, uint, uint)
	The window color: its name, or the color's *"#RRGGBB"* for one that
	has none; its value as 0xRRGGBB; and its intensity, 15 to 85.

*text_size*(uint)
	How large the person wants text, in percent: 100, 133 or 167.

*reduce*(uint)
	Bits: 1, no motion; 2, no transparency. A program that animates or
	draws something that lets what is behind show through does neither
	while its bit is set.

*renderer*(uint)
	0, the desktop draws frames of glass; 1, basic frames.

*desktop_style*(string)
	The name of the desktop's style: *horizon*, *zenith*, *quadrant*
	or *meridian*.

*languages*(string)
	BCP 47 tags, separated by spaces, in the order the person prefers
	them. The language the person chose for the program itself, if
	they chose one, is the first.

*formats*(string)
	The BCP 47 tag whose way of writing dates, times and numbers the
	person has, with what they have of the clock and the week as the
	extensions Unicode gives a locale (UTS 35): *hc*, *h12* or *h23*, and
	*fw*, the first three letters of the week's first day, as in
	_en-US-u-hc-h12-fw-sun_. An order of dates in digits that is not the
	locale's own follows for private use, as Unicode has no key for it:
	_-x-mdy_, _-x-dmy_ or _-x-ymd_ (*windowd.json*(5), *TIME AND DATES*).
	So does _kib_, the last of all, for a person whose sizes count in steps
	of 1,024 (_units_ in *files.json*(5)): _-x-mdy-kib_, or _-x-kib_ alone.

*units*(uint, uint)
	The measurement: 0, metric; 1, US customary; 2, UK. The
	temperature: 0, Celsius; 1, Fahrenheit.

*done*
	The end of a batch.

*subpixel*(object, uint)
	Version 2. How the pixels of one output are striped, for the
	*wl_output* the program bound for it: 0, not striped or not
	known; 1, horizontal RGB; 2, horizontal BGR; 3, vertical RGB; 4,
	vertical BGR. They are the values of *wl_output.subpixel*. A
	program draws text in gray where the order is 0. The event comes
	after the bind for each output and again when an output's order
	changes, and a program that binds version 1 never hears it. The
	firmware's framebuffer has no known order.

*reading_time*(uint)
	Version 3. The percent of its usual time that what goes away by
	itself, such as a short message, is to stay: 100, or 300 where the
	person asked for more time (*windowd.json*(5), _look.time_).

*cursor_movement*(uint)
	Version 3. How Left and Right move the text cursor in text that
	reads in both directions: 0 the way the arrow points, 1 through
	the text's order (_look.cursor_). A program that binds an earlier
	version hears neither event.

*app_keys*(fd, size)
	Version 4, and sent to the programs of an app alone: the keys the
	person gave to the commands of that app (_keys.apps_ in
	*windowd.json*(5)), in a memory file of at most 65536 bytes. Each
	line is a command's ID and then each of its keys after a tab, and a
	command with none after it has no key. A command without a line
	has the keys it is built with. Each event replaces the one before.
	No key of the desktop's is in it.

The window server sends no event a program has not bound the protocol
to hear, and a program that sends *destroy* hears nothing more.

# COMPACT FORM

The table of tokens is text in UTF-8, at most 65536 bytes. The first
line is *dukovo-tokens 1*. Each line after it is a token's name, a
space, and its value; the names come in a fixed order, so two tables
of one look are the same bytes.

A value has one of these forms:

*#RRGGBBAA*
	A color: red, green, blue and alpha, each two hexadecimal digits.

*Npx*
	A length in logical pixels, 0 to 4096.

*Nms*
	A duration in milliseconds, 0 to 10000.

*ease(x1 y1 x2 y2)*
	A cubic Bézier curve for motion.

*shadow(across down blur spread #RRGGBBAA; ...)*
	At most eight layers of a shadow. *shadow()* has none.

*"name, name"*
	A font's names, in the order they are tried: at most eight of at
	most 64 bytes each.

A program reads the table and trusts nothing in it. A file of more than
65536 bytes, a first line that is not *dukovo-tokens 1*, a value of a
form that is not one of these and a value out of its range are
refused, and the program draws with the values it has built in. A
name a program does not know is of a later version and is kept; a
token the table lacks has its built-in value.

# TOKENS

The names are the ones the theme file has in its *[app]* table
(*windowd-theme*(5), *APP TOKENS*): the colors of the text and the
grounds, the colors a button, a list's items, a field, a tooltip, the
command bar and a progress bar draw with, the shadow of a dialog, the
spacing, the corners, the sizes of the controls, the motion and the
three families of text. The window server sends the table of the scheme
the person chose.

# SEE ALSO

*windowd*(1), *windowd-theme*(5), *windowd.json*(5),
*dukovo-accessibility*(7)
