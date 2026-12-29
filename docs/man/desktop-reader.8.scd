desktop-reader(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

desktop-reader - the desktop's screen reader

# SYNOPSIS

*desktop-reader* _descriptor_++
*desktop-reader* *--help* | *--version*

# DESCRIPTION

desktop-reader reads the desktop to a person who does not see the
screen: which window has the keyboard, what in it the keyboard is on,
what a terminal's programs write, and the desktop's own lists, menus
and notifications (ADRs 0881, 0883). It speaks in the voice of
*readerd*(8) and shows its text on a braille display, both through
*consoled*(8).

Nobody starts it by hand. The window server, *windowd*(1), starts it
when the screen reader is on (*reader*(1)) or a braille display is
connected (*braille*(1)), and ends it when neither is. It is started
with one end of a pair of sockets, open as the descriptor of the number
_descriptor_, which is its connection to the desktop. The window server
offers the reader's protocol, *dukovo_reader_v1*, on that connection
and on no other: a program that connects to the desktop's socket is not
offered it, and one that asks for it by a guessed number is
disconnected. Started without such a descriptor, desktop-reader says
so and ends.

It runs as the person whose desktop it reads, with no right beyond
theirs. It is told what every window holds as the windows' programs
say it (*dukovo-accessibility*(7)), an administrator's window too, and
keeps it to itself. It is never told what a person types: of a key
that goes to a program it learns only whether to stop speaking and
whether the text cursor may have moved along its line or to another.

A reader that ends on its own is started again, three times in a
minute at the most, and the desktop says *The screen reader started
again*, in words and as a notification.

# WHAT IT SAYS

A window as it takes the keyboard, over what was being said: its
title, the last part of its program's name unless the title has it
(_Screen check_ has _screen-check_: the letters and the numbers are
compared), *window*, and *Administrator* for a program run with
*elevate*(8).
Then the thing in it that has the keyboard: *Save, button*. With no
window, *Desktop*.

What the keyboard moves to within the window, and what changes of the
thing it is on. What programs write to a terminal, by the consoles'
rules: each line as it ends, a burst cut short, a typed character as
the shell echoes it, and what a key moved the cursor onto when nothing
was written.

The row that the list of windows chooses while *Alt+Tab* is held, the
window menu and its rows, a notification as it shows, and a word for
what the window manager did to the window: *maximized*, *restored*,
*minimized*, *full screen*, the name of the part of the screen it was
snapped to, *screen 2*, *desktop 3*, *closed*.

A thing its program marks protected, as a field for a password, is
named and never read. Windows that do not have the keyboard are not
spoken for, and nothing is said while a console is in front.

A program that describes its window in version 2 of the protocol says
more of each thing: a heading's level, a list's size, a slider's value
in its range, a row's place in a long list as *37 of 1,000,000*, a
description after the value, and a reason after *unavailable*
(*dukovo-accessibility*(7), *WHAT IS SAID*). A thing marked as read as
one is said with the words of what is within it, which Tab steps over.
A program's update that comes in pieces is read when its last piece
comes. The reader keeps at most 16 MiB of the pieces of a window's
update that is unfinished, and 64 MiB of those of all the windows; an
update that would take it over, or of which a piece cannot be read, is
dropped whole.

# KEYS

The reader key is *Caps Lock* or *Insert*. Keys pressed while it is
held are the reader's, and no program receives them. The keys that
review text, change the rate and stop the speech are the consoles'
(*reader*(1), *KEYS*): they walk the rows of a terminal or a text, or
of what is said of the thing the reader is on and the things in it. The
desktop adds:

*Tab*, *Shift+Tab*
	The next thing in the window, or the one before, without moving
	the keyboard: *top* and *bottom* at the ends.

*Enter*
	Press the thing the reader is on.

*F*
	What has the keyboard; the reader is on it again.

*T*
	Which window this is.

*N*
	The notifications that show, or *No notifications*.

*M*
	The mark on or off.

*H*
	The reader's keys.

The keys below ask the program of the window the reader is on to do
something with the thing the reader is on, through *dukovo_accessibility_v1*
of version 2 (*dukovo-accessibility*(7), *WHAT THE READER ASKS*). They
work on a window whose program describes it in version 2, and on a thing
whose *actions* list the action. Otherwise they say *Not available*, as
they do when the reader is on none of a window's things or on one of the
window server's own.

*C*, *Shift+C*
	Choose the next, or the one before, of the commands the thing
	offers, and say it as *Pin, command, 1 of 3*. After the last comes
	the first. *Enter* then runs the chosen command through the program
	instead of pressing the thing. The choice is forgotten when the
	reader moves to another thing, and a command the program no longer
	offers is not run.

*Equal*, *Minus*
	Raise or lower the thing's value a step, as a slider or a spin
	button takes it. The program sends the thing again, and the reader
	says the new value when the thing has the keyboard.

*E*
	Expand the thing, or fold it away if it shows what is within it.

*Menu*
	Open the thing's context menu.

# THE MARK

The window server draws a box around the thing the reader is on, for a
person who sees some of the screen: two pixels in the theme's
*reading-mark-color* (*windowd-theme*(5)) with a dark line outside.
*reader.mark* of *windowd.json*(5) says whether it shows; the reader's
*M* turns it off and on until the reader next starts.
What covers a window covers the box in it.

# BRAILLE

A braille display shows the rows the review keys walk, with the cursor
where the program has it, or on the thing the keyboard is on. What its
keys type goes to the window with the keyboard, and its key for a
console shows that console (*consoled*(8), *BRAILLE DISPLAYS*).

# EXIT STATUS

0 when the window server ended the connection or is gone, which is how
a reader's work ends; 1 when the reader could not start; 2 for a
mistake in the command line.

# TROUBLE

With the kernel flag *reader-log*, readerd logs each thing it is given
to say (*readerd*(8)). The desktop logs *the screen reader ended* and
*the screen reader could not be started* with the reason.

# SEE ALSO

*reader*(1), *braille*(1), *readerd*(8), *consoled*(8), *windowd*(1),
*windowd.json*(5), *dukovo-accessibility*(7)
