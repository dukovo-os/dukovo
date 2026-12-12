dukui-driver(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-driver - drive the desktop and its apps from outside their process, in test images

# SYNOPSIS

*dukui-driver* *windows*++
*dukui-driver* *wait* _app-id_ [_seconds_]++
*dukui-driver* *keys* _key_...++
*dukui-driver* *type* _text_...++
*dukui-driver* *pointer* _x_ _y_++
*dukui-driver* *click* [*left*|*right*|*middle*]++
*dukui-driver* *scroll* *up*|*down*|*left*|*right* [_clicks_]++
*dukui-driver* *tell* _name_ _line_...++
*dukui-driver* *--help*

# DESCRIPTION

dukui-driver is the test program of the boot tests and lab tests of test
images (ADR 1039). It connects to the desktop as any program does, binds
the test input that only a test image's window server offers
(*dukovo_test_input_v1*), does what its command line says and ends. Each
command that says anything says it in one line on the standard output,
which a test can wait for.

The input goes through the desktop as a keyboard's and a mouse's does:
the desktop's own keys, its choice of the window that has the keyboard
and its rules for the pointer apply to it as they do to a person's.

The release image has no test input. There *windowd*(1) offers no such
global, and dukui-driver says so and ends with status 1. The driver is
not in the image's programs either: a test carries it, with the test
image's window server, on a disk.

It connects to the socket that *WAYLAND_DISPLAY* names in
*XDG_RUNTIME_DIR*, as *desktop*(1) sets them for the command it starts.

# COMMANDS

*windows*
	Says a line for each window that is mapped: *\** if it has the
	keyboard and a space if not, its number, its app ID and its title,
	separated by spaces. A window with no app ID has *-* for it. The
	number is the test input's own, which the window keeps until it is
	gone and no other window is given. A desktop with no window says
	nothing.

*wait* _app-id_ [_seconds_]
	Waits until a window with the app ID _app-id_ is mapped and says its
	number. It waits for _seconds_, 10 if no time is given, and then
	says that no such window showed and ends with status 1. A window
	that is mapped already is found at once.

*keys* _key_...
	Presses each _key_ in turn: its key goes down and up. A _key_ is a
	name or a chord (*KEYS*).

*type* _text_...
	Types _text_ with the person's layout: each character's key goes
	down and up, with Shift where the layout needs it for that
	character, and with AltGr where it needs that. Words after the first
	are joined with single spaces. A character that no key of the layout
	types, a new line or a tab among them, has the window server end the
	connection, and dukui-driver says so and ends with status 1; none of
	the text is typed. Use *keys* for Enter and Tab.

*pointer* _x_ _y_
	Moves the pointer to the place _x_, _y_ of the desktop, in logical
	pixels from the top left corner of the first screen. A place off the
	screens is the nearest on them.

*click* [*left*|*right*|*middle*]
	Presses and releases a button of the pointer, the left one if none
	is named, where the pointer is.

*scroll* *up*|*down*|*left*|*right* [_clicks_]
	Turns a wheel by _clicks_ clicks, one if none is given. *up* and
	*down* turn the vertical wheel, *left* and *right* the horizontal
	one; the window with the pointer over it is told as a mouse's wheel
	tells it.

*tell* _name_ _line_...
	Writes _line_, the words after _name_ joined with single spaces, to
	the command socket of the *dukui-test*(1) window called _name_. It
	does not connect to the desktop. It fails with status 1 if no
	window of that name listens.

# KEYS

A key is named as Linux names it (*radix-input*(2)) without *KEY_* and
in lowercase, though a name is read in any case: *Enter* and *CTRL+S*
are *enter* and *ctrl+s*. The names are *a*, *7*, *enter*, *tab*,
*space*, *esc*, *backspace*, *delete*, *home*, *end*, *pageup*,
*pagedown*, *up*, *down*, *left*, *right*, *f1* to *f12*, *minus*,
*equal*, *comma*, *dot*, *slash* and so on, and *leftctrl*,
*rightctrl*, *leftshift*, *rightshift*, *leftalt*, *rightalt*,
*leftmeta* and *rightmeta*. Letters are named by the key, and Shift is
a key of its own: *keys A* presses the key *a*, with no Shift, and
*keys shift+a* is the capital.

A chord joins modifiers and a key with *+*: *ctrl+s*, *alt+shift+tab*.
The modifiers are pressed in the order written, the key goes down and
up, and the modifiers are released in the opposite order. *ctrl*,
*shift*, *alt* and *super* name the left key of each.

# EXIT STATUS

0 when the command was done; 1 when it could not be, with the reason on
the standard error: no window server, no test input, a window that did
not show in time, a character that cannot be typed, a window that does
not listen; 2 for a mistake in the command line.

# ENVIRONMENT

*WAYLAND_DISPLAY*, *XDG_RUNTIME_DIR*
	Where the desktop's socket is.

*XDG_RUNTIME_DIR*
	Where the sockets of *dukui-test*(1) windows are: the folder
	*dukui-test* in it, or in */tmp* with no such variable.

# EXAMPLES

Start a window and check it has the keyboard and hears a key:

```
dukui-test window --name one > /devices/kmsg &
dukui-driver wait org.dukovo.DukuiTest
dukui-driver windows
dukui-driver keys a
dukui-driver tell one color 2266aa
dukui-driver tell one quit
```

# SEE ALSO

*dukui-test*(1), *desktop*(1), *windowd*(1), *radix-input*(2)
