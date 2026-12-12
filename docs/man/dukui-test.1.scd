dukui-test(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-test - a DukUI window for the tests of test images

# SYNOPSIS

*dukui-test* *window* [*--name* _name_]

# DESCRIPTION

dukui-test opens one window through DukUI's platform, which speaks to
*windowd*(1) (ADR 1021), draws it in one color and says what it hears.
It is the app *dukui-driver*(1) drives in the boot tests of DukUI
(ADR 1039). Like the driver, it is carried by a test and is not in an
image's programs.

The window is titled _DukUI test name_ and has the app ID
*org.dukovo.DukuiTest*. _name_ is *test* if none is given, and is the
name of a file: it has no */* in it. Each line the program says on its
standard output starts with a word and has the name after it:

*shown* _name_ _width_*x*_height_
	The first frame of the window was presented on a screen, with that
	many pixels.

*key* _name_ _key_
	A key was pressed with the window having the keyboard, where _key_ is
	the character it types, or its name in lowercase if it types none:
	*enter*, *tab*, *f5*, *shift*. A key that is held down says it once,
	and so does no release.

*color* _name_ _rrggbb_
	The frame in the color that was asked for was presented.

*closed* _name_
	The window is closed, by the window server's request or by *quit*,
	and the program ends.

# THE SOCKET

The program listens on a Unix socket, *dukui-test/*_name_ in the folder
*XDG_RUNTIME_DIR* names, or */tmp/dukui-test/*_name_ if the environment
names none. A program that starts while a window of the same name
listens ends with status 1. A line written to the socket asks for one
thing; *dukui-driver*(1) writes it with *tell*:

*color* _rrggbb_
	Draws the window in the color _rrggbb_, six hexadecimal digits of
	red, green and blue, and says *color* once the frame is presented.

*quit*
	Closes the window and ends.

A line that is neither is said on the standard error and does nothing.
The program waits for the window server and the socket together, in
the event loop of DukUI's platform. It starts no thread, sleeps no time
and polls no timer.

# EXIT STATUS

0 when the window was closed; 1 when it could not open, the window
server went away, or the command line is wrong, in which case the usage
is said on the standard error.

# ENVIRONMENT

*WAYLAND_DISPLAY*, *XDG_RUNTIME_DIR*
	Where the desktop's socket is, and the folder of the program's own.

# SEE ALSO

*dukui-driver*(1), *desktop*(1), *windowd*(1)
