screen-check(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

screen-check - show each screen plain pictures and ask a person what they saw

# SYNOPSIS

*screen-check* [_screen_...]++
*screen-check* *--list*++
*screen-check* *--help* | *--version*

# DESCRIPTION

Some faults of a screen only a person sees: a dot that stays dark or
lit, a line down the picture, a corner that is dimmer than the rest, a
picture that reaches past the glass. screen-check shows each screen of
the desktop the pictures that bring such faults out, one after the
other over the whole screen, and then asks whether every one was whole
and even. It gives a line for each screen with the answer.

*hardware check screens* (*hardware*(8)) starts it and makes a check of
each answer, with an ID and what to do. Run by itself, it changes and
keeps nothing.

It is a program of the desktop (*desktop*(1)): it is started in a
terminal there, and its window fills one screen at a time. With no
_screen_ it checks every screen, in the window server's order; with
names, those screens, in the order named. *--list* prints each screen's
name and its size in pixels, and checks nothing.

A picture is one pixel of the program's for each pixel of the screen,
whatever scale the screen is set to (*windowd.json*(5), *screens*), and
the pointer does not show over it. A color filter or the magnifier
changes what the screen shows, a picture too: turn them off for the
check (*Super+Ctrl+C* and *Super+Esc*, *desktop*(1)).

# THE PICTURES

The first page names the screen and the keys. Then, in turn:

[[ *Picture*
:[ *What the screen should show*
:[ *What it brings out*
|  Red, green, blue
:  One color to the last pixel
:  A dot that stays dark, or lit in another color
|  White
:  White to the last pixel
:  A dark dot; a patch that is tinted or dimmer
|  Black
:  Black to the last pixel
:  A lit dot; light that leaks in at an edge
|  Gray ramp
:  32 steps of gray, black at the left to white at the right
:  Steps that run together at either end; bands
|  Grid
:  Thin gray lines every 32 pixels on black; a white line at every edge
   of the screen, and a red line just inside it
:  A picture that is cut off: red shows at an edge and white does not.
   Lines that are blurred or doubled: the screen is not at its own size
|  Color bars
:  White, yellow, cyan, green, magenta, red, blue and black
:  Colors that are swapped or missing

# KEYS

*Space*, *Enter*
	The next picture, and after the last one the question.

*Backspace*
	The picture before, or from the question back to the last picture.

*Esc*
	Ends the check. The screen it was at, and those it did not come to,
	are given as *left*.

At the question, _Was every picture whole and even?_:

*Y*
	Yes. The screen is given as *whole*.

*N*
	No. The next page asks what was seen: *1* dots that stay dark or
	lit, *2* lines or bands, *3* uneven color or brightness, *4* a
	picture cut off at an edge. Each number marks its line or takes
	the mark away, and *Enter* gives the screen as *flawed* with what is
	marked. With nothing marked, Enter asks for a mark.

*S*
	Skips the screen, which is given as *skipped*.

The letters and the numbers are the keys that type them in the
keyboard's layout (*keymap*(5)); a number that takes Shift in the
layout is its key alone, and the number pad's 1 to 4 are numbers too.

# THE SCREEN READER

With the screen reader on (*reader*(1)), each page is read and each
picture is said by its name and what the screen should show, as _Red.
The whole screen should be red._ What a number marked is said as it is
marked. A person who does not see the screen can so run the check for
someone who does, and a person who sees part of it knows which picture
shows. The program says what its window holds as any program does
(*dukovo-accessibility*(7)).

# OUTPUT

One line for each screen, when its check ends:

```
screen DP-1 1920x1080 whole
screen HDMI-A-1 3840x2160 flawed dots,cut
screen DP-2 2560x1440 skipped
screen DP-3 1920x1200 left
```

The name is the screen's, with a hyphen for each blank; the size is the
picture's, in pixels as a person looks at the screen, so a screen on
its side is higher than wide. After *flawed* come the things marked,
with commas between: *dots*, *lines*, *uneven*, *cut*.

# EXIT STATUS

0 when every screen has its line, whatever the answers; 1 when there is
no desktop, a screen named is not there, or the window server went away;
2 for a mistake in the command line.

# EXAMPLES

Check every screen, as a part of the hardware check, and keep the
result:

	elevate hardware check screens

Look at one screen's pictures:

	screen-check HDMI-A-1

# SEE ALSO

*hardware*(8), *desktop*(1), *windowd*(1), *windowd.json*(5),
*reader*(1), *dukovo-accessibility*(7), *keymap*(5)
