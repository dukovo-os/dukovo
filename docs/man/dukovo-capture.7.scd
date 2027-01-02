dukovo-capture(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-capture - how an app is given pictures of a screen or a window

# DESCRIPTION

An app that shares the screen in a call, records it or takes a picture of it
asks the window server, *windowd*(1), for a capture. The person picks a
screen, a window or an area in a picker that windowd draws, and the app is
given one picture, or a frame each time what they picked changes. The Wayland
protocol *dukovo_capture_v1* is how it asks and gets them (ADR 1274).

This page is for whoever writes a toolkit, and for the person who wants to
know what an app that captures sees.

# WHO CAPTURES

An app gets a picker only if all of this is so:

- It is allowed *screen.capture*, for which it asks with
  *dukovo-permissions*(7). It keeps its object of that protocol for as long
  as it captures.
- The person pressed a key or a button in one of its windows in the last
  second, or did something in it through their screen reader, or allowed it
  *screen.capture* in the last five seconds. Each counts for one capture.
- The session is not locked, and the desktop is in front.
- The person is not picking for another capture. An app has four at the
  most, and all apps have sixteen.

# THE PICKER

windowd asks the person with a card in front of every window. It says which
app asks, with its ID, and has a live picture of each screen and each window
with its name and the app that it is of, by its name, and by its ID too where
two names could be taken for one. Windows that are never in a frame are
not there. Nothing is picked at first, and *Share it* is off until something
is. A part of a screen is marked afterwards, on the screen as it stands, by a
drag or with the arrow keys, Shift and Enter.

The card is answered as every card of windowd's is: by the person's own mouse,
or by the keyboard once they sent it there with Super+A, and by no program. The
screen reader reads it. With no answer it goes after a minute, or after three
for a person who set that things stay longer. The app is not told what there
was to pick, nor that there was nothing.

# A COLOR

An app that has the person pick a color, as a drawing app does, asks for one
color of the screen (*pick_color*). It needs no permission for that: the person
points at the color themselves, and the app is told its red, green and blue and
nothing else. It is not told where the pointer is meanwhile, nor where the color
was.

It needs the person's press as a capture does, for a window of the app that
shows. Each press counts for one color or one capture. A program that is no app
may ask too.

The screens stand still. A box beside the pointer shows the pixels around it
large, with the code of the one in the middle and its name. A box on top says
which app wants the color and what for, in the app's words. The person clicks
the color, or goes there with the arrow keys, a pixel each, or ten with Shift,
and presses Enter or the space bar. An arrow key that is held goes on, after the
delay and as often as the person set for a held key. The screen reader says the
color's name after each step, and once a held key comes up. A press in the first
0.3 seconds gives nothing, so that nobody gives a color with the second press of
a double click. Neither does a program that drives the desktop.

The color is the one that the screen shows without what is for the person's eyes
alone: the night tint, the color filters and the magnifier. With the night tint
on it looks warmer to the person, in the box as well, than the code that the app
gets.

What is never in a frame has no color: a plate stands there, and the box says
"Hidden". It ends with Escape, with the app's window or the app's request, and
as the session is locked.

# THE SIGN

While an app streams, each screen has a sign at its bottom that says what the
app sees, as _Meeting sees "Atlas"_, with a button *Stop*, and a window that is
streamed has a line around it. The sign is in front of every window, one that
fills the screen too. Super+A, while no card asks, opens a list with a row for
each app that streams, which stops it. The screen reader says it as an app
begins and when the last one ends, and finds the sign and its button among the
desktop's own things.

The desktop has a mark for it in the notification area too, a screen with a dot
in it. A press on it lists the apps and what each of them sees, with *Stop*. The
mark itself names none of them, as an app that captures the screen has the
taskbar in its frames.

*Stop* ends all that the app streams and forgets what the person picked for it,
so it has to ask with the picker again. Neither the sign nor the line is in what
an app is given. One picture has no sign: it is there and gone.

# WHAT IS NEVER IN A FRAME

Windows of administrators' programs, windows that hide what they show or that
the person keeps out of recordings and sharing, the questions the system asks,
notifications, the center that lists them, the list of what was copied before,
and the keys of a keyboard on the screen while a password is typed. Nor is a
Terminal in the app's own window, which the app shows and cannot read. In place
of each stands a plate that says "Not shown". See *windowd*(1).

# WHAT A FRAME SHOWS

A window is captured by itself, with its title bar and without what covers
it, wherever it is: as it is moved and resized, on another desktop and while it
is minimized. Its frames are clear outside its round corners. A menu that it
opens is a surface of its own and is not in them. A screen is captured as it
is, without what the magnifier, the color filters and the night tint make of
it. An area is a part of a screen.

A frame comes only when something in it changed. The pointer is in the frames
of a window only while it is over what shows of that window, and in no picture
of an area.

# THE PROTOCOL

The protocol's file is _dukovo-capture-v1.xml_ of the window protocols. The
program binds *dukovo_capture_v1*, version 1. An argument that the protocol
does not name ends the program's connection.

*pick*(id, sources, how, pointer, max_rate, serial)
	Has the person pick. _sources_ is *screen* (1), *window* (2) and *area*
	(4), added up; _how_ is *picture* or *stream*. An area is for a picture
	alone. The pointer is *drawn* in the frames, *hidden*, or *beside*
	them, told as numbers. _max_rate_ is how many frames a second the
	program wants at the most, up to 240, or 0 for as many as the screen
	shows. _serial_ is that of the key or button event, or 0 after an act
	that reached the program as neither and after the person's yes.

*restore*(id, token, pointer, max_rate, serial)
	Streams what the person picked before, without the picker. It needs a
	press as *pick* does. A token counts once.

*pick_color*(id, surface, reason, serial)
	Has the person point at one color, for the window that _surface_ is of.
	_reason_ says what for, in the person's language, in 400 bytes at the
	most, or is empty. _serial_ is as for *pick*. It makes a
	*dukovo_capture_color_v1*, which hears *color*(rgb), as 0xRRGGBB in
	sRGB, or *ended*(reason), once. It is not a capture, and windowd
	shares no memory for it.

The others each make a *dukovo_capture_stream_v1*, which hears:

*chosen*(source, token)
	What kind the person picked. _token_ has the same streamed again.
	windowd keeps an app's last eight, until the person signs out or takes
	the permission back. The program is not told what the window is called.

*memory*(memory, size)
	The memory that the frames are in from now on. The program maps it to
	read; nobody but windowd can write it.

*changed*(x, y, width, height)
	An area that the next frame has changed, in its pixels. A frame before
	which none comes has the pointer elsewhere, and nothing else.

*pointer*(x, y, shown)
	Where the pointer is in the next frame, when it is *beside*.

*frame*(number, offset, width, height, stride, time_hi, time_lo, color)
	A frame, _offset_ bytes into the memory: rows of blue, green, red and
	cover, a byte each, in sRGB. The time is that of the monotonic clock in
	nanoseconds. The program gives the frame back with *release*(number)
	once it has read it. It has two at the most: none is drawn while it has
	both.

*ended*(reason)
	There are no more frames.

The reasons are:

*done*
	The one picture was sent.
*canceled*
	The person picked nothing.
*not_now*
	The person was not asked. The app may ask again when they next do what
	needs it.
*not_allowed*
	The app may not use *screen.capture*.
*stopped*
	The person pressed Stop. The app's tokens stand for nothing from then on.
*gone*
	The window or the screen is gone, or the token stands for nothing.
*taken_back*
	The app may use *screen.capture* no more, or *bundled*(8) is away.
*away*
	The session was locked, or something else came in front of the desktop.
*failed*
	windowd could not make the frames, or they take more memory than the
	captures of an app may: 253 MiB, which is two frames of 7680 by 4320
	pixels.

A capture that ended does not start again by itself.

# TROUBLESHOOTING

*No picker and no eyedropper shows.* windowd's log says why, once for each reason: look for
lines that begin with *capture:* in *log desktop windowd*.

*The frames stop, and no* ended *comes.* Nothing changes in what is captured,
or the program has not given its frames back.

# SEE ALSO

*dukovo-permissions*(7), *manifest.json*(5), *bundled*(8), *windowd*(1)
