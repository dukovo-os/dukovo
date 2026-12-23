dukovo-frame-clock(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-frame-clock - how a program learns when its window's frames must arrive

# DESCRIPTION

A program that draws once for each refresh of the screen, as it does
while something moves, wants each frame to arrive just in time: early
enough for the window server, *windowd*(1), to show it at the next
refresh, and late enough to show the newest input. *wp_presentation*
says when frames showed and how long a refresh is. The Wayland protocol
*dukovo_frame_clock_v1* says the rest: how long before a refresh the
window server must have a commit to show it then, which screen a window
on two screens follows, and whether that screen refreshes when a frame
is ready (ADR 1078).

Every program may bind the protocol, for its own windows.

A program built with the UI kit has nothing to do: the kit asks for
each window's clock and plans its frames with what it hears. This page
is for whoever writes a toolkit, or a program that paces its frames
itself.

# THE PROTOCOL

The protocol's file is _dukovo-frame-clock-v1.xml_ of the window
protocols. The program binds *dukovo_frame_clock_manager_v1*, version
2 where the window server offers it, and asks with
*get_frame_clock*(new_id, wl_surface) for the clock of a window whose
surface has its *xdg_toplevel*, or of a panel of the desktop's own
(*windowd*(1), *THE DESKTOP'S SHELL*). A surface of another role is the
error *role*; a second clock of the same surface while the first is
alive is the error *already*. The manager's *destroy* leaves the clocks
made with it as they are.

From version 2 the window server maps every *wl_shm* pool read-only, so
a program may seal a pool's memory file against writes
(*F_SEAL_FUTURE_WRITE*) before it gives the descriptor. A program that
bound version 1 leaves its pools unsealed.

The window server sends each event of the clock when the window first
shows on a screen, and again whenever its value changes, each batch
ending with *done*. A program applies what it heard at *done*. The
clock's *destroy* ends it; after the surface is destroyed it says
nothing more.

*output*(wl_output)
	The window's main output: the screen most of the window is on,
	whose refreshes it follows and whose zoom it is drawn at, as each
	*wl_output* the program bound for that screen names it. A program
	that bound none for it is not sent this event.

*timing*(refresh_ns, lead_ns, flags)
	The refresh of that screen in nanoseconds, or 0 while it is not
	known; the lead; and the flags. The lead is how long before a
	refresh the window server must have a commit to show it at that
	refresh: the time the screen's card needs before a refresh, and
	the time the window server plans to compose a frame in, the
	longest of its last few frames and half a millisecond. It is sent
	again only once it moved by a quarter of a millisecond or more
	since it was last sent, so that a program is not woken at each
	frame for it. Flag 1, *variable*: the screen refreshes as soon as
	a frame is ready, at the refresh from the last at the soonest;
	the refresh is then the shortest it refreshes in. A flag the
	program does not know is of a later version, and is left alone.

*screen_size*(width, height)
	Since version 2. The size in pixels of the screen the window
	follows, as the screen is turned: a window that fills it at a scale
	of 1 is of that size. Sent in the batch that *done* ends, when it is
	first known and when it changes. A program reserves the memory for a
	resize by it.

*done*
	What the program heard since the last *done* is whole.

*about_to_show*
	Since version 2. The window server will likely show the window
	soon. It is sent only while the window is suspended (the
	*suspended* state of *xdg_toplevel*), only for a show the window
	server will make, and never by holding a show back, and again each
	second while the reason for it holds: while the list of windows
	rests on the window. The program makes what its first frame after
	the show needs, such as a buffer to draw into and its views brought
	up to date, and draws nothing until *suspended* ends. A program
	that hears no hint for 2 seconds frees what it made.

*show_canceled*
	Since version 2. The show the last *about_to_show* foretold will
	not come. The program frees what it made for it.

These two events are sent when they happen, not in a batch.

# PLANNING A FRAME

A frame aimed at a refresh must be committed by that refresh less the
lead. The refresh's time comes from the presentation feedback of the
frames before it: the last one's time, and the refresh's length. A
program starts building the frame late enough to use the newest input,
and early enough that its building and drawing end before that
deadline; DukUI adds half a millisecond to its own recent times for
that. A commit that arrives later shows at the refresh after.

# SEE ALSO

*windowd*(1), *dukovo-look*(7), *dukovo-accessibility*(7)
