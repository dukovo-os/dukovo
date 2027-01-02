windowd(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

windowd - the window server

# SYNOPSIS

*windowd* [_command_ [_argument_...]]

*windowd* *--serve* _socket_,_runners_,_up_ [*--again*]

*windowd* *--keep-screen*

*windowd* *--serve* *--screen* _holder_,_link_,_socket_,_runners_ [*--again*]

# DESCRIPTION

windowd is the desktop: it shows the windows of programs on the
screens, and gives the keyboard and the pointer to the window the person
works in (ADR 0712). People start it by its other name, *desktop*(1),
which this page's first synopsis, keys, environment and exit status
are those of. This page says what a program in the desktop is given,
and how windowd knows which program it is (*PROGRAMS*).

The program is two things (ADR 0847). Started as *desktop* is, it
keeps a desktop's session: it makes the sockets, starts the window
server and the person's command, and draws nothing. Started with
*--serve*, as desktop starts it, it is the window server this page
describes (*THE WINDOW SERVER'S START*).

A program speaks Wayland to windowd, on a socket (*FILES*). windowd is
a compositor built from Smithay, and draws with pixman on the
processor, straight into the pictures the display layer shows
(*radix-display*(2)): a frame is copied nowhere on its way to a screen.

The window server is one process, which draws and answers every program on
one thread, runs as the person and holds no right of its own. It has the screens by a loan of
*consoled*(8), and the keyboards and pointers by descriptors *inputd*(8)
hands it, which read only while the desktop is in front. It goes on
without either, and without *notifyd*(8), and asks each again when it
is away (*SERVICES THAT GO AWAY*). What the person chooses by a key or in a
window's menu is written to their settings file by a thread of its own, so
the desktop does not stand still while another program changes the file.

# PROTOCOLS

windowd offers these Wayland globals:

[[ *Global*
:[ *What a program has of it*
|  *wl_compositor*, *wl_subcompositor*
:  Surfaces, their regions and their subsurfaces.
|  *wl_shm*
:  Pixels in memory the program shares, in the formats ARGB8888 and
   XRGB8888.
|  *xdg_wm_base*
:  Windows (toplevels) and popups.
|  *xdg_wm_dialog_v1*
:  A window that is a modal dialog of its parent (*DIALOGS*).
|  *wl_seat*
:  One seat, *seat0*, with every keyboard and every pointer of the
   machine.
|  *wl_output*, *zxdg_output_manager_v1*
:  A global for each screen in use: its mode, its scale as the whole
   number at or above it, its turn, its place on the desktop and its
   name, which is the display layer's, as _virtio0/0_.
|  *wp_fractional_scale_manager_v1*, *wp_viewporter*
:  The exact scale of the screen a surface is on, and a surface of
   one size drawn from a buffer of another (*SCREENS AND FRAMES*).
|  *wp_single_pixel_buffer_manager_v1*
:  A buffer of one color, which *wp_viewporter* shows at any size.
|  *wp_presentation*
:  When a frame of the program's showed (*SCREENS AND FRAMES*).
|  *wp_tearing_control_manager_v1*
:  A full-screen window's frames shown at once, not at the screen's
   next beat (*FULL SCREEN*).
|  *zwp_pointer_constraints_v1*, *zwp_relative_pointer_manager_v1*
:  The pointer held to a window, and a mouse's own motion (*KEYBOARD
   AND POINTER*).
|  *wp_cursor_shape_manager_v1*
:  A pointer by the name of its shape, drawn by windowd (*KEYBOARD AND
   POINTER*).
|  *dukovo_session_manager_v1*
:  A name for a window, by which it is shown again where it was
   (*WINDOWS' PLACES*). At version 2 also a session object for a
   program to hear of locking and sign-out and to confirm the person
   (*THE SESSION OBJECT*).
|  *zxdg_decoration_manager_v1*
:  Who draws a window's frame: windowd always answers that it does.
|  *dukovo_screens_v1*
:  A screen's number, shown on it for a moment, as Settings asks for
   (*SCREENS AND FRAMES*). A program in a sandbox is not offered it.
|  *dukovo_power_v1*
:  That the machine is about to sleep or woke, and what powers it
   (*dukovo-power*(7)).
|  *dukovo_title_bar_manager_v1*
:  A part of the window's title bar for the program to draw (*TITLE
   BARS*).
|  *dukovo_tabs_manager_v1*
:  Which windows of the program go together as tabs of one frame
   (*TABS*).
|  *dukovo_taskbar_v1*
:  What a window's button on the taskbar says beside its icon: how far
   something is, how much waits, and that the window wants the person.
|  *zwp_input_timestamps_manager_v1*
:  The time of each key and pointer event to the nanosecond (*KEYBOARD
   AND POINTER*).
|  *wl_data_device_manager*
:  The clipboard, for the program whose window has the keyboard
   (*CLIPBOARD*).
|  *ext_data_control_manager_v1*
:  The clipboard at any time, for a program that may watch it
   (*CLIPBOARD*). It is the one global of these that not every
   program is offered.
|  *zwp_primary_selection_device_manager_v1*
:  What the person selected, for a middle click to paste, while the
   person has that on (*PRIMARY SELECTION*).
|  *zwp_text_input_manager_v3*
:  The text a field takes, and the text an input method composes for
   it (*TEXT INPUT*).
|  *dukovo_accessibility_manager_v1*
:  What a window holds, said for the screen reader (*SCREEN READER*,
   *dukovo-accessibility*(7)).
|  *dukovo_look_v1*
:  The person's look, for every program: the scheme, the tokens, the
   window color, the text size, the language and the units
   (*dukovo-look*(7)).
|  *dukovo_global_shortcuts_v1*
:  Keys that run an app's command while another program is in front,
   which the person allowed (*GLOBAL SHORTCUTS*,
   *dukovo-global-shortcuts*(7)).
|  *dukovo_launchers_v1*
:  Launchers that an app adds to the menus, each of which the person
   agrees to on a card (*CARDS*, *dukovo-launchers*(7)).
|  *dukovo_permissions_v1*
:  What an app asks the person for while it runs, such as their screen
   (*PERMISSIONS*, *dukovo-permissions*(7)).
|  *dukovo_terminal_panes_v1*
:  The system's Terminal in a place of an app's window, offered to apps
   alone (*A TERMINAL IN AN APP'S WINDOW*, *dukovo-terminal-pane*(7)).
|  *dukovo_pane_terminal_v1*
:  What windowd and the Terminal in such a place say to each other,
   offered to the one process that windowd had started for it.
|  *zwp_keyboard_shortcuts_inhibit_manager_v1*
:  Every key pressed at the program's own window, the desktop's with
   them, offered to programs outside a sandbox alone (*A PROGRAM THAT
   TAKES EVERY KEY*).
|  *dukovo_typed_v1*
:  A terminal's word that an Enter the person pressed went to one of
   its tabs, offered to the session's terminals alone (*THE PERSON'S
   TYPING*).
|  *dukovo_find_window_v1*
:  The window that the process of another program shows itself in,
   offered to the person's own programs, and neither to an app in its
   sandbox nor to root's (*THE WINDOW OF A PROCESS*).
|  *dukovo_consent_v1*
:  The cards that ask the person for an AI client, and the marks that
   show where one acts, offered to the *actionsd* windowd started and
   to nothing else (*CARDS*, *AI CLIENTS*).
|  *dukovo_shell_manager_v1*
:  The desktop's panels, the pictures behind the windows, the list of the
   windows and the desktop's own keys, offered to the *desktopd* windowd
   started and to nothing else (*THE DESKTOP'S SHELL*).

A window shows when its program has drawn it for the first time, at
the size the program drew, in a frame windowd draws around it
(*desktop*(1), *WINDOWS*). The window's own surface is what is inside
the frame: a program draws no title bar and no shadow, and one that
asks to (*zxdg_decoration_manager_v1*) is answered that the frame is
windowd's.

windowd asks a program for a size when the window is maximized,
snapped, restored or resized, and the frame changes when the program
has drawn what was asked. A snapped window is told which of its sides
lie against others (the tiled states of *xdg_toplevel*). A size of 0
by 0 leaves the size to the program: the one its window had before. While a window is resized, one size is asked for at a
time: the next is the newest the pointer wants once the program has
drawn the one before, so a slow program draws fewer sizes and is never
behind. A window is never made smaller or larger than its program says
it may be, nor narrower than the title bar's own parts.

windowd tells the program of a window when nobody can see the window,
and again when somebody can (the _suspended_ state of *xdg_toplevel*,
which programs of version 6 of *xdg_wm_base* are told). Nobody can
while the window is minimized, is on a desktop no screen shows, is
hidden on every screen it is on by the windows in front of it, alone
or together, or the desktop is not in front of the consoles, unless a
view of the desktop's shows it all the same (*THE DESKTOP'S SHELL*). A
window hides what is under it where it is not see-through: its frame, and
its surface where the program gave an opaque region or drew pixels
with no alpha channel. A program draws nothing for a window nobody can
see, which saves the machine the work of frames no one looks at. A window
that clearing the desk took to the edge of its screen counts as one, but
for one more picture when the desk gets another look.

A program that bound version 2 of *dukovo_frame_clock_v1*
(*dukovo-frame-clock*(7)) is also told when a window that is suspended
will likely be shown soon, so that it can make what its first frame
needs while the person is still choosing, and told again when the show
will not come. windowd hints only for a show it will make, and never
holds a show back for a hint. The list of windows hints the window its
selection is on: the first selection when the list opens, which is the
window a quick switch goes to, and each later selection once it has
rested there for 150 milliseconds; the hint is sent again each second
while the selection rests. A window the selection leaves, and each
window hinted when the list closes on another or on none, is told the
show will not come. The press of a frame's minimize or close button
hints each suspended window the click would uncover, and a release
beside the button tells each that the show will not come. A window that
is not suspended is never hinted.

A program may ask for what the frame does: to be maximized, restored
or minimized, and, with a button it was told of still held, to be moved
or resized by the pointer or shown its menu, and to fill a whole
screen (*FULL SCREEN*).

A popup shows where its program asked, on the screen most of its
window is on: one that would reach past that screen's edge is flipped
to the other side of what it is anchored to, slid along the edge, or
made smaller, as far as its positioner lets it
(*xdg_positioner.set_constraint_adjustment*), the same when the program
asks for it to be placed again (*xdg_popup.reposition*). One that asks
for the keys and the pointer, as a menu does, has them until a button
is pressed outside its program's windows, another window is given the
keyboard, or a key of the desktop's own is pressed; the press that
ended it then does what it would have done.

# DIALOGS

A window whose program names another of its windows its parent
(*xdg_toplevel.set_parent*) is a dialog of that window. It first shows
over the middle of its parent, moved as far as it takes to be all on
the parent's screen, and stays in front of it: it comes forward with
the parent, moves as far as the parent when the person moves the
parent, and is minimized and shown again with it. A dialog shows on its
parent's desktop. A dialog whose parent goes is a dialog of the window
its parent was a dialog of.

A dialog that its program says is modal (*xdg_dialog_v1.set_modal*)
and that has a parent is attached to the parent. It has no frame of
windowd's: it lies under the parent's title bar, in the middle of the
parent's width, as much of it on the parent's screen as fits, and goes
where the parent does. It is not maximized, made full screen, snapped
or resized by the desktop; a request to move it moves the parent, and
the keys that move, snap, maximize or send a window to another desktop
or screen act on the parent when the dialog has the keys. While
it shows, the parent's content is dimmed, or hatched in black and
white stripes in high contrast, and hears neither the pointer nor the
keys: a press on the parent brings the dialog forward with the keys,
and the parent's frame moves, minimizes and closes it as before. The
parent has the keys again when the dialog goes. A modal dialog may
have a modal dialog of its own, which holds both. windowd's own keys,
the secure key and every other window, the same program's too, work as
ever. A modal dialog that loses its parent is a window with a frame.

The dialog may be another program's (*xdg_foreign*, version 2): a program has its
window exported, passes the name it is given to the other, and that one makes
its own window a dialog of it by the name. So Atlas's chooser is a dialog of the
app that asks for a file (ADR 1226). Every program but an elevated one can
export a window; only the person's own programs can put one of theirs on it,
never an app in a sandbox. A dialog on a window that the person is not working
in takes no keys: it waits there until they come to it.

A program that breaks a protocol's rule is disconnected, as the
protocol says. One that makes the memory of a picture it gave shorter
than the picture is disconnected when windowd reads past its end, and
the frame is drawn again without it (ADR 0717). At most 256 programs
are connected; one more is turned away.

# PROGRAMS

When a program connects, windowd asks the kernel who is at the other
end: the account the program runs as, and its process (ADR 0840).
With the socket the program came through, that makes it one of three
kinds for as long as it is connected:

[[ *Kind*
:[ *Which programs*
|  the person's own
:  A program of the account windowd runs as, through windowd's own
   socket.
|  an app
:  A program of that account through the socket a bundle's runner
   brought (*APPS' SOCKETS*): that bundle's, with the grants the
   runner named.
|  elevated
:  Root's, in a desktop that is not root's, through whichever socket.

A connection of any other account is closed at once. The folder the
sockets are in keeps such a program out already; windowd does not rest
on the folder's mode alone. Nothing a program says of itself changes
its kind: an app's application, for the choice of title bar and for
its named windows' places, is its bundle's ID, whatever application id
it sets.

An elevated program's windows are drawn in a frame of their own, in
the theme's elevated tones with a shield and the word *Administrator*
(*desktop*(1), *ELEVATED WINDOWS*, ADR 0843). A program that asks for
the bar of such a window is answered that the bar is full, whatever
the settings say, and the window's menu does not offer the choice.

The windows of an app that runs from its developer's folder, whose ID ends
in _.dev_ (*bundle*(1), DEVELOPING, ADR 1244), have a wrench in the place of
the icon, and *(developing)* behind the title that the program gives them,
in the frame and wherever the desktop shows the title. Those of a package
that somebody else made, whose ID ends in _.dev-package_, have *(package)*
there. A title too long for
its place is cut before that word.

# APPS' SOCKETS

A bundle's program runs in a sandbox that holds no path to windowd's
socket. windowd listens at a second socket beside its own,
_wayland-N.apps_, for the runners of bundles' programs (*bundle*(1),
ADR 0841). A runner connects there and writes one line with a listening
socket of its own as a descriptor (SCM_RIGHTS):

```
app org.example.notes
app org.example.notes clipboard.read
```

The first word after *app* is the bundle's ID; *clipboard.read* says
that the person gave the app that permission. windowd answers with a
line, *ok* or *refused* and why, and from *ok* on takes in each program
that connects to the runner's socket as that app. A line is at most
512 bytes, and a runner says one.

In a screen session windowd takes apps from root's connections alone.
*authd*(8) makes one for each runner it started, and writes which app the
runner is of before it hands the connection over (ADR 1098):

```
noted org.example.notes
```

windowd refuses a runner that then names another app.

The runner keeps its connection for as long as its program runs. When
the connection ends, windowd stops listening at that socket; the
programs that came through it stay until they end. In a desktop that
*desktop* started, a runner is a program that could connect to windowd
itself: the person's own, or root's. At most 64 runners are connected, and one more is refused.

# CLIPBOARD

windowd keeps what was last copied as the source its program made and
the kind of that program (ADR 0844). It speaks *wl_data_device_manager*
(version 3) and *ext_data_control_manager_v1* itself, over one
clipboard:

- A *wl_data_device.set_selection* is taken from the program whose
  window has the keyboard; another program's source is canceled.
- The data devices of the program with the keyboard are sent the
  selection when it gets the keyboard, and at each change while it has
  it.
- Every *ext_data_control_device_v1* is sent each change, and its
  program may set the selection at any time. The global shows to the
  person's own programs, to elevated ones, and to an app whose runner
  named *clipboard.read*.
- A program is sent a selection only if it may read it: every program
  may read what a program that is not elevated copied, and elevated
  programs alone what an elevated one did. A device whose program may
  not is sent an empty selection.
- A paste (*receive*) hands the descriptor to the source that is the
  clipboard's at that moment, if it offered that type. windowd reads
  and keeps none of the data.
- A program that is not elevated pastes and copies only as the
  person's own input asks it to. A paste is served when the program's
  window has the keyboard and was sent a key press or a pointer button
  press in the last second; otherwise the descriptor is closed with
  nothing written. A *wl_data_device.set_selection* is taken only after
  a key press or a pointer button press in the last second, with the
  serial of a key or button event windowd sent that program in that
  second, and is otherwise canceled. Each refusal is one line
  in the log that names the program and the reason. Programs that
  watch the clipboard and elevated programs are not held to this.

When the source is destroyed or its program ends, the clipboard is
empty and the devices are told. Of a source's types the first 128 are
kept, and none longer than 255 bytes. A control device is told that no
primary selection is held, and cancels the primary selection it sets.

A drag (*wl_data_device.start_drag*) starts only from a pointer button press
of the program's that is still held, with that press's serial and from one of
its windows; otherwise, or while another drag runs, its source is canceled at
once and the log says why. The drag then holds the pointer: every window hears
the pointer leave, and a window that the pointer comes over is entered with an
offer of the source's types and actions. Let go over a window whose offer
accepted a type and an action, the drag is dropped there (*drop*, then
*dnd_drop_performed* and, once the offer is finished, *dnd_finished*); let go
anywhere else, at Escape, which reaches no window, at a lock, or when the
window it started from, its source or its program goes, the source is
canceled. The keyboard stays where it is. A drag's offer is never the
clipboard's, and the program reads it from its own source. While a drag runs
no window has the pointer to set its shape, so windowd does, by what a drop
would do: the shape of a move over a window that takes one, that of a copy over
one that copies or asks, and that of no drop anywhere else (the shapes a
program asks for by the names *move*, *copy* and *not-allowed*; a copy has no
drawing of its own and shows as the arrow). A drag with no source is the
program's own, which it follows by the pointer's events.

Over the windows of another program (ADR 1227) that program is told the types
alone. It can read the data only after the person let go there: before, a read
gets nothing. The type *application/x-dukovo-drag* is for the source's own
windows and is not told, and a drag with no other type goes over no
other program's window. The type *application/x-dukovo-files* is for files:
what is read is a ticket of *docd*(8). While the person holds Alt as they let
go, the source is asked for *application/x-dukovo-files;change* in its place.
Elevated programs take part in no drag with others. The picture that the source
gave for the drag is drawn at the pointer over every window but its own, no
farther from the pointer than 480 points. A program that binds *dukovo_drag_v1*
is told which modifiers are held while a drag is over its window, and where
the picture lies.

A drag that is held at the left or right edge of a screen for 600 ms, while a
ring beside the pointer fills, brings the desktop beside the one that shows.

# PRIMARY SELECTION

What the person selected last is kept apart from the clipboard, for a
middle click to paste where the pointer is (ADR 1092). windowd offers
*zwp_primary_selection_device_manager_v1* and serves it only while the
person has turned *pointer.middle_click_paste* on (*windowd.json*(5)).
The global is always offered. While the setting is off every device is
sent an empty selection, a source a program sets is canceled and a paste
is closed with nothing written, so that the setting takes effect, in
both directions, with no restart. Turning it off drops the selection
that is held.

While it is on the rule is the clipboard's (*CLIPBOARD*), and holds
for a program that is not elevated:

- Only the devices of the program whose window has the keyboard are
  sent the selection, when it gets the keyboard and at each change
  while it has it.
- A *zwp_primary_selection_device_v1.set_selection* is taken only from
  the program whose window has the keyboard, with the serial of a key
  or button event, a press or a release, windowd sent that program in
  the last second: a selection made by a drag or by a key held down is
  set as the button or the key comes up, however long ago it went down.
  It is otherwise canceled, and what was selected stays selected.
- A paste (*receive*) is served only when the program's window has the
  keyboard and was sent a key press or a pointer button press in the
  last second; otherwise the descriptor is closed with nothing written.
  Each refusal is one line in the log that names the program and the
  reason.
- What an elevated program selected is sent to elevated programs only.
  Elevated programs are not held to the person's input.

When the source is destroyed or its program ends, nothing is selected
and the devices are told. windowd reads and keeps none of the data.

# TEXT INPUT

A program tells windowd which of its fields takes text through
*zwp_text_input_manager_v3* (ADR 1034). windowd is the input method's
side: no program of the person's is one, and what an input method
sends comes from windowd itself.

Text goes to the program whose window has the keyboard, and to no
other:

- A program's text input objects are sent *enter* with the window that
  gets the keyboard, and *leave* when the window loses it, including
  when the keyboard goes to another window of the same program. A
  text input object made while another program's window has the
  keyboard is sent nothing until its program's window gets it.
- A text input is enabled only by a *commit* that came while its
  program's window had the keyboard. What a program asks of one while
  none of its windows has the keyboard is dropped as it comes, and a
  *commit* still counts for the serial of *done*.
- One text input of a program is enabled at a time: an *enable* of
  another while one is enabled is ignored.
- A text input is disabled, with all it held, when its program loses
  or gets the keyboard: the program enables it again for the field the
  person is in.
- Each *preedit_string*, *commit_string* and *delete_surrounding_text*
  windowd sends goes to the text input that the program with the
  keyboard enabled, ends in *done*, and carries the number of commits
  windowd had from that object, so that a program that has committed
  since ignores it.

A *set_surrounding_text* of more than 4000 bytes, the protocol's limit,
is dropped. The text around the cursor is kept only by a window server
built for tests, for *text_input_state*, and never of a field whose
content hints include *hidden_text* or *sensitive_data*. The cursor's
rectangle and the cause of a change of text are read and not kept. A window server of a release image sends no text of its own
until an on-screen keyboard or an input method is there to send it; the
test input (*TEST INPUT*) plays one in a test image.

# TITLE BARS

A program that has something better to put in its title bar than its
title, as tabs, asks for the bar (*dukovo_title_bar_v1*, ADR 0720). If
the person's settings allow it (*windowd.json*(5)), windowd answers
that the bar is shared, how high it is, and how many columns at its
left and right ends stay windowd's: the icon's, and the buttons' with
a strip to move the window by. The program then draws its window the
bar's rows higher and names the rectangle of the bar it draws. That
rectangle shows the program's pixels and hears the pointer as the rest
of the window does; everywhere else the bar is windowd's, and holds the
window's title no more. A program that is answered that the bar is
full draws as any other.

Under the rectangle windowd draws the bar itself, as it is beside the
rectangle (ADR 0862). A pixel the program leaves see-through there, or
covers in part, shows the bar and never what is behind the window: a
program draws its tabs, and the bar around them is the window's own,
of the window worked in or not. *terminal*(1) draws its tabs so.

From version 2 of the protocol a program is also told the bar's tone
(ADR 0876): the scheme of the desktop's look, dark, light or high
contrast (*LOOKS*), and two colors, the bar's in the middle of its
rows and the title's, of the window the person works in. windowd has
seen to it that the second reads on the first. The tone comes before
the first answer about the bar, and again whenever the person chooses
another scheme, theme or window color; a program draws its own words
and edges in the bar by it, from its next configure on. A program of
version 1 hears nothing of it and draws as for the dark scheme.

From version 3 a program also says what windowd is to keep of its
window (*KEPT ABOVE, SHAPE AND HINTS*). One that draws no part of the
bar says so (_keep_full_) and keeps the full title bar.

From version 4 (ADR 1238) a program that said so can ask for the bar
again (_share_), as when it has something to put there. And it can have
the window's frame go on below the bar (_set_glass_): under as many of its
window's first rows as it names, windowd draws the frame as it draws the
bar, from one side of the window to the other, and the line around the
content begins below them. A header drawn see-through there is one piece with
the bar and the sides, whether the bar is shared or not. A window that fills
its screen has no frame, and nothing lies under it.

# WHAT THE KEYBOARD ON THE SCREEN COVERS

While a keyboard on the screen shows, windowd tells the window that the
person works in which part of it the keyboard lies over (the _covered_ event
of _dukovo_title_bar_v1_ version 6), in the window's own coordinates, and that
nothing covers it once the keyboard leaves or another window is worked in. No
other window is told of anything: what it covered would tell a program where
its window is. No program can say what is covered. DukUI lays its window out
in the room that is left and scrolls what the person types into above the
keyboard. A popup that the window opens meanwhile lies clear of the keyboard,
as its program lets it be moved, and a dialog that is fastened to a window
goes above it and comes back. Both stay where they are when the keyboard leaves
fewer than 96 rows. No program of the system draws a keyboard yet.

# TABS

Several windows of a program can share a frame (*dukovo_tabs_v1*, ADR
1357). One of them shows, and the title bar has a tab for each: its icon,
a dot while it has changes not saved, its title and a cross. A program
says of each window how it goes with others: never, always, or as the
person has it, which is never until they can say otherwise; a name for
its group; whether the bar shows for one tab too; and whether the bar has
a plus, for which windowd asks the program for another tab.

Only windows of the same connection, the same application ID, the same
group and the same privacy share a frame, and none that is elevated or
another's dialog. A window that ceases to go with the others gets a frame
of its own. A frame has at most 100 tabs.

What is done to the frame is done to all its windows: moving, sizing,
snapping, maximizing, minimizing, putting on another desktop and keeping
on top. Those behind are asked for the same size, and are told that they
cannot be seen once they have drawn it. The frame's close button, *Alt+F4*
and *Close* in the window's menu ask every window of the frame to close,
those behind first; the dot on the button shows while any has changes not
saved. When the window that shows closes, the one after it shows, or the
one before if it was the last.

A press turns to a tab, and the middle button or the cross asks its
window to close. The tabs narrow as there are more, and then two arrows
and the wheel scroll the bar. The right button opens the tab's menu:
*Move to a new window*, *Close* and, where there are any, *Close the
others*. A tab held and moved goes along its bar to where a line shows. Off
the bar it is a small label, with the outline of the window it makes where
it is let go, or, over the bar of another frame it may go into, a line at
its place there. *Esc* leaves it where it was. The only tab of a frame moves
the window, and goes in among the tabs of another frame it is let go on.

A program may ask to turn its frame, to have a window move out and to
gather its windows. windowd does so once for each settle of the desktop,
whatever it was asked, and moves the keyboard only in the frame the person
works in. No window comes up over that one for it.

# LOOKS

What windowd draws itself, the frames, the menus and lists, the
banners and the tips, it draws from a theme: a file of sizes, colors
and fonts (*windowd-theme*(5), ADR 0870). The theme *dukovo* is built
in. A person's settings name a theme, one of its three schemes, a
window color and an intensity (*windowd.json*(5), *LOOK*); a theme
file of that name, the person's before the system's, is laid over the
built-in one key by key.

The schemes are dark, light and high contrast (ADR 0871). The window
color turns the colors of every ordinary frame by one rule, which
keeps the design's highlights and shades in the new color and the
title readable on its bar (ADR 0872). The high contrast scheme takes no
window color. The frame of an elevated program's window never takes
it, and has other colors of its own while the window color is near
its usual ones (ADR 0875); in the list of windows such a
window has the shield in its icon's place and the word ADMINISTRATOR at
its row's end, and its tile after a snap has the shield and the word
under the picture's place.

A person may have all of it larger (*look.size*, ADR 0888): windowd
takes every length of the theme and the size of every text in it a
third or two thirds larger, each to a whole point, and draws from that
theme as from any other. A window's content keeps its size, and its
frame takes more room around it.

A person may have the frames of glass (*look.frame*, ADR 0879). The
frame of an ordinary window is then a tint in the window color over
what lies beneath it on its screen, the desktop and the windows
behind, blurred until nothing of it can be read. The window a person
works in has a warm ring and a warm light around it, and the deeper
of two soft shadows; a button under the pointer glows. windowd looks
at what lies beneath a frame only when something there changed, and
draws that frame anew: a desktop at rest draws nothing, with glass as
without. A window that lies over two screens has beneath its frame
what the screen most of it is on has there. The menus, the lists, the
banners and the tips stay solid and cast a soft shadow. An elevated
program's frame lets nothing show through, and the high contrast
scheme has no glass.

The words are set in the theme's fonts, the files under
_/system/resources/fonts_: Noto Sans for the built-in theme, with any
other font there for a letter it lacks (ADR 0873). For a script that none
of them writes, windowd reads the font of an installed bundle that brings
one, when a title first needs it (*dukovo-font-index*(5), FOLDERS). A
title too wide for its bar ends in an ellipsis. Without the theme's family
windowd writes in the consoles' letters and says so once.

A button of a frame under the pointer changes its fill over 96
milliseconds, or at once if the settings ask for reduced motion. A
pointer that rests on Minimize or Close for half a second is shown
the button's name in a tip under it; under Maximize the picker of
layouts shows, with the button's name at its head (ADR 0874). A tip
takes nothing: the keys and the pointer go where they went. It goes
when the pointer leaves the button, with a press or a key, and when
the window moves; after a key none comes until the pointer has left
the button and come back.

The look is read when windowd starts and again when the settings files
change or at SIGUSR1; a change of a theme's own file is read at SIGUSR1.
Everything that shows is then drawn anew, and each program
that draws in its title bar is told the bar's new tone (*TITLE BARS*).
Where the new look's frame is of other sizes, a taller bar or a wider
edge, every window's frame is laid out again with its corner where it
was, and the program of a window that is maximized or snapped is asked
to draw it at the size that fits.
What is wrong in the settings or in a theme's file is said on the
standard error and never keeps windowd from starting.

# SCREENS AND FRAMES

The desktop is on every screen that has a monitor, each in the mode the
monitor prefers, side by side from left to right in the display layer's
order, unless the person's settings say otherwise: a screen's mode, its
scale, its turn, whether it is used, and where the screens of a set lie
(*windowd.json*(5), ADR 0725). When a monitor is plugged in or pulled
out, or the settings are read again, the screens are laid out anew.
Where no window is, the desktop is the picture *desktopd* gave, or one
dark color.

A screen's area of the desktop is its mode's size, turned, divided by
its scale. When *Ctrl+Alt+Plus* or *Ctrl+Alt+Minus* changes the scale,
the screens stand to each other as they did: the others move up to the
edges of the one that changed. A program is told the scale of the
screen its surface is mostly on, as a whole number
(*wl_surface.preferred_buffer_scale*) and exactly
(*wp_fractional_scale_v1*), and the turn. One that draws at that scale is
sharp; what is drawn smaller is magnified by windowd: pixel for pixel at
a whole scale, smoothed at any other.

windowd's own drawings are made for the pixels of the screen they show
on (ADR 0878): a frame, the window menu, the list of windows, the
picker of layouts, a notice and a tip. Every size of the theme is taken
times the screen's scale to the nearest pixel, so a line is whole
pixels wide wherever it lies, at 1.25 as at 2, and the words are shaped
at the size they show at. A window that lies over two screens of
different scale has its frame drawn for the one most of it is on, and
shows on the other as much larger or smaller. The letters of the
consoles, which stand in where the desktop's font is not installed,
have one size at every scale.

A window is on the screen most of it is on. When its screen goes, it
is carried to the nearest screen that is left, as far across and down
it as it was, and goes back when its screen is there again, unless the
person has moved it since. Each screen has desktops of its own
(*desktop*(1), *DESKTOPS*), and a window shows when its desktop does.

windowd draws a screen's frame only when what the screen shows changed,
only the parts that changed, and at most once for each beat of the
screen (ADR 0714). It draws as late as the beat allows, so that a
program has nearly the whole time between two beats to draw its own
frame and see it in windowd's next. A program is told that a frame
showed (*wl_surface.frame*) when the display layer says it did. A
desktop on which nothing changes draws nothing and is woken by nothing.

A program that asks when a commit of its showed (*wp_presentation*) is
told the time of the screen's beat it showed at, the time from one beat
to the next, the beat's number, that it showed at a beat (*vsync*) and
whether the screen showed the program's own memory (*zero_copy*). A
commit that never showed, as one that the next took the place of, is
told as discarded.

*The screens' numbers.* A program, as Settings is, can have a screen
show a number from 1 to 99 (_dukovo-screens-v1.xml_ of the window
protocols): large digits on a solid plate at the bottom left of what
is left for the windows, or at the bottom right where the desktop is
read from right to left, for three seconds. Each screen shows one
number at most, over windows and panels, and the pointer goes through
it. No number shows while the session is locked or not in front, and
the numbers go when the screens are arranged anew.

# THE WINDOW'S MENU

The menu of a window is one and the same wherever it is opened from: the
right button on the title bar, *Alt+Space*, the window's own program
(*xdg_toplevel.show_window_menu*), and *desktopd*(8) for a button of the
taskbar, which names the place on the screen and an input of the
person's. It shows whole on the screen, over the taskbar if its place is
there, solid in every look, and has the keyboard. *desktop*(1) says what
its lines do. A line that cannot be done now is dimmed:

- *Restore* for a window that is neither minimized nor fills anything.
- *Move* and *Size* for a window that fills a zone or its screen, and for
  one that does not show; *Size* also for one of a fixed size.
- *Minimize* and *Maximize* for a minimized one, *Maximize* also for one
  that is maximized or full screen.
- *Put it in a layout* for one that is full screen or does not show.
- *Move to desktop* for one that is on all desktops, and there the line
  of the desktop it is on, which has a dot.
- *Hide contents in previews* for one whose program hides it itself, where
  it is also checked, and for one with no application ID.
- *Keep out of recordings and sharing* for one that hides its contents, where
  it is also checked, and for one with no application ID. An elevated window
  has no such line: it is always kept out.

*Put it in a layout*, *Move to desktop* and *Move to screen*, which only
shows with two screens or more, open a menu of their own beside the line,
at the right, or at the left where the right has no room. It opens once the
pointer has rested on the line for 200 milliseconds, and at once by a press,
*Right* or *Enter*. *Left* and *Esc* close it, and so does the pointer
resting on another line. *Up*, *Down*, *Home* and *End* go through the lines,
and a letter to the next line that begins with it. Among the layouts the
arrows go from zone to zone, and *Esc* alone goes back. A screen is named
by its maker and model, with its connector's name if two are alike, or by
that name if it does not say them.

# A WINDOW THAT DOES NOT ANSWER

windowd asks a program whether it is there (*xdg_wm_base.ping*) when the
person turns to a window of its: gives it the keyboard, presses it, closes
it, or moves the pointer over it for a while. It asks nobody else, and a
program one question at a time.

A program that has not answered within 5 seconds is stuck. The title of
each of its windows is followed by *(not answering)*, in the list of
windows and to the screen reader too, their contents are darker by a
quarter, and *desktopd*(8) is told so with the state *stuck*. All of it
ends with the answer. A window whose program draws a part of the title bar
itself has no title there, and so shows it by its darker contents alone.
A program that was paused, as *monitor*(1) pauses one, has *(paused)* there,
and the box below says so and where it goes on.

A program that stands still reads nothing of what is sent to it, and one with
too much unread is cut off from the screen and ends. So the moves of the
pointer and the turns of the wheel over a window are held back once 320 moves
wait for an answer. With the answer the program is told where the pointer is.

When the person closes a window of a stuck program, windowd shows a box
over it that says for how long the program has not answered. *Wait*, which
has the keyboard first, and *Esc* close the box. *End it* ends the program,
and what was not saved in it is lost. A press beside the box does nothing.
If the program answers while the box shows, the box goes and the window is
asked to close as any other.

In a screen session *authd*(8) ends the program, asked by *sessiond*(8)
with the process that the kernel says made the connection. In a desktop
without them windowd ends that process itself, if it is of its own account.
When a program could not be ended, a notification says so where windowd
knows it, and the log says why. The box of an elevated program's window has
*Wait* alone: such a program is ended from a terminal.

# FULL SCREEN

A program asks for its window to fill a screen
(*xdg_toplevel.set_fullscreen*), the one it names or the one the window
is on. The window is then told so and the size to draw, and shows with
no frame in front of that screen's other windows, until the program
asks for it as it was, the person presses Super+Down, or chooses
Restore from the window's menu (Alt+Space). The desktop's keys work as
always.

When a full-screen window is all its screen shows, drawn as one opaque
buffer with a pixel for each of the screen's, and the screen is not
turned, windowd draws no frame: the display layer shows the buffer
from the program's own memory (ADR 0728). The program is given a buffer
back only once the screen shows another. Anything over the window, as
a menu, has the screen drawn as always for as long as it shows.

Such a window may say that its frames need not wait for the screen's
beat (*wp_tearing_control_v1*, the hint *async*): each then shows at
once, and the screen may show two frames in parts for one beat. For
every other window the hint changes nothing.

# KEPT ABOVE, SHAPE AND HINTS

Through _dukovo_title_bar_v1_ version 3 (ADR 1055), each from the
window's next commit:

A window can be kept above the others: its program asks, or the person
chooses *Keep on top* in the window's menu, which any window has. It lies
above ordinary windows, below the panels of the layer _top_, windowd's
menus, cards and banners, and below a window that fills the screen, unless
the person turns to it after that one. Its title bar shows a red pin at the
left of the buttons, with the tip *Kept on top*, and a press on the pin ends
it. It
keeps that across minimizing, and is not given the keyboard for it: one
that is kept above when it first shows leaves the keyboard with the
window that has it, unless that one is kept above too or the new window
is a dialog of it, and when the window with the keyboard goes, one that
is not kept above has it next. The program is told whether its window is
kept above. What the program asked for ends with its title bar object;
the person's choice stays.

A program can name the shape its content keeps, width over height, from
0.05 to 20. windowd keeps it, with the program's least and greatest
size, while the person resizes by any edge or corner, maximizes or
tiles. A window that cannot fill its screen or zone in that shape takes
the largest size that fits and lies in the middle.

The hints say that the window has changes not saved, which puts a dot
before its title, and on its close button until the pointer is on it;
that its title opens something of the program's, from version 5 (ADR
1250), which puts an arrow after the title and tells the program of a
press on it, with the title's place, once no second press can make it a
double click, which fills the screen; that it is private, so
neither it nor a dialog of it is told to a test driver (*TEST INPUT*),
nor is its field's text, and what is selected in it is not the primary
selection; its kind; and whether its glass goes on behind the command
bar. windowd keeps the kind and the glass and draws nothing for them yet:
the rows its frame goes on under are named by _set_glass_ (*TITLE BARS*).

# KEYBOARD AND POINTER

A program is given the layout of the consoles (_/system/settings/keyboard_,
*keymap*(1)) as the XKB keymap of that name: *us-intl* is XKB's layout
*us* in its variant *intl*. A layout of a person's own, which has no XKB
name, gives the programs *us*. A held key repeats in the program, as
often and after as long as the settings say (*windowd.json*(5)): 30
times a second after 250 milliseconds as built. The lock lights of
every keyboard show what the keymap says is locked.

Two aids stand between the keyboards and everything that reads a key
(ADR 0889), by the rules the consoles have (*accessibility.toml*(5)).
With slow keys a key is none until it has been held for the delay,
for the screen reader's key and windowd's own chords as for a program.
With sticky keys a modifier pressed alone, Shift, Ctrl, Alt or Super,
is held down for the programs: windowd keeps its release back until
the next key has gone down, or until the modifier is pressed alone
again once it is locked. A program is told of a key that is down and
cannot tell sticky keys from a hand that holds two keys; windowd's
chords read the same keyboard. The settings turn both on, and where
they say nothing the consoles' settings do (*windowd.json*(5),
*KEYBOARD*).

Super+L asks for the screen to lock. Only a screen session's window
server (*A SCREEN SESSION*) sends the request, and *sessiond* locks it; in
a desktop that *desktop*(1) started the key does nothing.

Ctrl+Alt+T starts a terminal in the desktop, in any desktop: a screen
session's or one *desktop*(1) started. The key reaches no program.

In a screen session windowd asks *sessiond*(8), which has *authd*(8)
start *terminal*(1) as the person, in the person's own domain and login
session, as it started the session's first program, and never in the
window server's domain (*A SCREEN SESSION*). windowd logs *desktop:
Ctrl+Alt+T asks for a terminal*, and asks nothing while the session is
locked.

In a desktop that *desktop*(1) started, windowd starts *terminal*(1)
itself, by its command name, found on the *PATH*, with *WAYLAND_DISPLAY*
the whole path of this desktop's socket and windowd's own
*XDG_RUNTIME_DIR* (the person's runtime folder), in a process group of
its own and with the null device as its standard input, output and
error. windowd logs *desktop: Ctrl+Alt+T starts a terminal*, or why it
could not.

Alt+Tab, or the keys the person gave it instead (*windowd.json*(5), *THE
DESKTOP'S KEYS*), goes through the windows for as long as the Ctrl, Alt and
Super of those keys are held, and letting one of them go chooses (*THE
DESKTOP'S SHELL*). Keys with none of the three, as F9, show windowd's own
list of the windows, which stays until the person chooses one or presses
Escape.

# A PROGRAM THAT TAKES EVERY KEY

windowd takes the desktop's keys before a program sees them. A program
that shows another computer, or that waits for the keys a person wants for
something, as the page *Shortcuts* of *settings*(1) does, asks for them
with *zwp_keyboard_shortcuts_inhibit_manager_v1* for one of its surfaces.
While that surface has the keyboard every key goes to it, the desktop's
and the apps' (*GLOBAL SHORTCUTS*) too. Not among them are:

- the secure key, Ctrl+Alt+Delete;
- Ctrl+Alt+F1 to Ctrl+Alt+F12, which switch the console;
- Super+Esc, which gives the desktop its keys back;
- Super+Shift+Esc, which stops all AI clients (*AI CLIENTS*);
- Ctrl+Alt+Shift+R, which puts the screens back (*windowd.json*(5));
- the screen reader's keys, while it is on (*reader*(1));
- any key while the session is locked, or while a card or something else
  of windowd's own has the keyboard.

A key whose press the program had goes up at the program too, wherever the
keyboard is by then.

No card asks the person first. A program outside a sandbox can do what the
person can, and hears no key by this but those pressed at its own window.
The person leaves it by a press of the pointer elsewhere, or by Super+Esc.
The program is told with *inactive*, and the keys are the desktop's until the
person comes to the program again: from another window, or by a press of the
pointer in one of the program's own. What it asks for before that is granted
then, so asking again at once keeps nobody in its window. Super+Esc turns the magnifier off as well, as it
does in any window. A program in a sandbox is not offered the protocol.

# PERMISSIONS

An app asks for the screen and for the mouse and keys while it runs
(*dukovo-permissions*(7), ADR 1270). windowd
asks the person on a card: only after a press or an act of theirs in one of
the app's windows, one question for each, and never twice for what they
answered. It says what is asked for in its own words and quotes the app's
under them. *bundled*(8) keeps the answers and says which app a program is,
over a link that only the window server of a screen session has; while there
is none, no app is asked for or given anything. "Only this time" ends as the
app closes and as the session locks. When nobody was asked, the log has a
line that begins with *permissions:* and says why.

# GLOBAL SHORTCUTS

An app that is a bundle's may propose a key for a command that is to
work wherever the person is (*dukovo-global-shortcuts*(7), ADR 1087).
windowd keeps the key itself, so that no program reads what is typed
in another, and sends the app *pressed* when the key goes down and
*released* when it or a modifier of it is let go. An app is told of its
own commands alone.

A proposal is refused at once when its key has no Ctrl, Alt or Super
with it, when it is a key windowd or the desktop keeps (every chord of
this page's *KEYBOARD AND POINTER*, the mouse keys', the secure key,
Super with no other modifier, Alt with the key above Tab, the screen
reader's keys), and when another app holds it. Otherwise windowd asks
the person once, on a card (*CARDS*), which names the app, the label
and the key, with *Allow*, *Change key* and *Don't allow*. *Change key*
takes the next chord the person presses. A card nobody answers in a
minute goes, and the app is told that the command has no shortcut. After
such a card or a refusal the app's next card comes after a minute at the
soonest, and after twice as long each time in a row, up to an hour; what it
proposes before is refused. Allowing one ends that.

The answer is kept for the app's bundle ID in the person's settings
(*windowd.json*(5), *GLOBAL SHORTCUTS*), so that the person is not
asked again. The page *Shortcuts* of *settings*(1) lists those answers.
When the person changes one there or takes it away, an app that runs is told
at once, with *changed* or *refused*. A shortcut fires while the session is
open and this desktop is in front, whichever window has the keyboard, and
the key reaches no window. When the session locks while a key is down, the app
is sent *released*.

In a screen session the key of an app that does not run starts the app
(*A SCREEN SESSION*). The press waits for the app to propose the command
again, for 30 seconds at the most, and is told to it then.

A button on an app's page in *settings*(1) has the app run a command in the
same way (*dukovo-global-shortcuts*(7), *A BUTTON IN SETTINGS*). *bundled*(8)
asks windowd on the connection it has for permissions, and windowd says whether
the person pressed it in that window of Settings just then.

# PICTURES OF THE SCREEN

windowd takes the pictures of the screen itself (ADR 1211). The person
asks for one with a key (*desktop*(1), *KEYS*), in the desktop's shell or
in a window's menu. No program can ask for one, and none is told of one.
The keys of the test input (*TEST INPUT*) take none.

*Print*, or *Super+Shift+S*, has every screen stand still and dimmed until the
person has marked what they want. desktopd draws the bar for it at the bottom of the screen that
the pointer is on (ADR 1317), with an area chosen each time unless
*picture_as_last* is set (*windowd.json*(5)):

*Area*
	A drag marks a part, with its size in pixels at its corner, and letting
	go takes it. With *Alt* held then, the part stays, with eight handles to
	pull it by, and a drag in it moves it. The arrow keys move it by one
	pixel, and with *Ctrl* by 16; with *Shift* they change its size, and
	one that is held goes on. A drag with *Shift* keeps the shape the part
	has. *Enter* takes the part, or the whole screen where none is marked.
	The part that was taken last is there the next time. With
	*picture_stays* each part stays, as with *Alt*.

	The pixels around the pointer show large beside it, with the place and
	the color. *C* copies the color's code.

*Window*
	The window under the pointer is lit, or the one the arrow keys are
	at. A click or *Enter* takes it, with its shadow if the bar says so.

*Screen*
	The screen the pointer is on.

The bar says besides whether the pointer is in the picture, and whether it is
taken at once or after 3 or 10 seconds. The desktop goes on meanwhile, with the
seconds that are left in a corner, and what was marked is taken as it is then:
for a menu that a key would close. *Esc* ends the count.

The gear leaves the marking and opens the page of Settings for all this.
What is chosen on the bar holds until the session ends or that setting
is changed. Where desktopd does not run or does not answer for a second, windowd draws a bar of its own on top of
the screen, with *A part*, *A window*, *The whole screen* and *In 5 seconds*,
after which the desktop stands still again. So it does while the person marks
what an app gets.

*Tab* goes through what the bar has and *Esc* leaves. No program but desktopd
hears a key or a motion of the pointer meanwhile. Locking the session, another console and
a screen that comes or goes end the marking without a picture.

A picture is on the clipboard at once, and desktopd shows it small at a corner of
the screen the pointer is on, for five seconds or for as long as the person uses
it. It stands for twenty while the screen reader is on, and longer where
*look.time* is *longer* (*windowd.json*(5)). Its file is written as it goes from
there, and sooner when it is dragged or opened, when the next picture is taken,
when the session locks and when it ends. Where desktopd does not run and while
the session is locked, it is written at once.

A window that something covers a part of stands whole while it is lit, in front
of what covers it, and its picture is what the person saw then. One that no
picture has stays where it is, with the line around it alone.

The keys reach all of this. *Tab* goes through the bar and *Space* presses what
it is at. The screen reader says what each choice has the arrows do, each window
and screen they come to, the seconds of a count, and what was taken with its
width and height. *Super+A* sends the keyboard to the small picture, which stays
while it has it, and back.

A picture has the screen's own pixels, without what lies over them for
the person's eyes alone: the color filter, the tint, the magnifier, the
box around what the screen reader reads, and the pointer unless
*picture_pointer* is set (*windowd.json*(5)). A window whose program says
that its contents are private (*KEPT ABOVE, SHAPE AND HINTS*) and an
elevated one are a plain plate with an icon and the words *Not shown* in
it, wherever a view of the desktop's has them. The small picture of an elevated window, as in its
preview, is left empty, and so is that of a desktop it is on. A private
window's own menu takes it with its contents; an elevated window has no
such line. No
picture is taken while the session is locked, at the sign-in screen or
while a card shows (*CARDS*).

One function says for every picture that leaves windowd what is not in it
(ADR 1274). What an app has of the screen, which it may show to others, has
less than what the person keeps for themselves:

[[ *What*
:- *The person's own*
:- *What an app shows to others*
|  An elevated window, one that hides its contents
:  a plate
:  a plate
|  A window that the person keeps out of recordings and sharing
:  as it is
:  a plate
|  A Terminal in the window of an app (*A TERMINAL IN AN APP'S WINDOW*)
:  as it is
:  a plate for that app, and as it is for others
|  A card that asks the person
:  a plate
:  a plate
|  A notification, the center of them, the list of what was copied before, the
   list of which app sees what
:  as it is
:  a plate
|  What else *desktopd*(8) leaves out of a panel
:  a plate
:  a plate
|  The keys of a keyboard on the screen, while a password or another secret
   is typed or windowd cannot tell
:  a plate
:  a plate
|  What the person drags, the pointer's rings, the bar of a picture and the small
   one of the last
:  nothing
:  nothing

An app may have the person point at one color of the screen
(*dukovo-capture*(7), *A COLOR*). The screens stand still for it as others may
have them, and a plate has no color.

The trusted prompt, the lock screen and the shield over a paused session are
not windowd's to draw. While one of them is in front there is no picture at
all.

The picture is on the clipboard as *image/png* and in the folder
*picture_folder* as _2026-12-23 14.05.09.png_, by the time of its taking;
a second one of that second is _2026-12-23 14.05.09 2.png_. The file is
the person's alone to read. A notification shows the picture small, and
says how many windows were left out; its buttons copy the picture again
and delete the file. A picture that cannot be saved is on the clipboard
all the same, and the notification says why there is no file. No more
than three pictures wait to be saved at once.

# CARDS

windowd asks the person on a card (ADR 1048): before an AI client uses an
app (*AI CLIENTS*), before an app has a shortcut that works anywhere
(*GLOBAL SHORTCUTS*), and before an app adds a launcher to the menus
(*dukovo-launchers*(7)). It draws the card itself, near the top of the
screen the pointer is on, in front of every window and banner. The words
are windowd's; what a program chose, as a name or a value, stands apart
from them, is cut after 160 letters, and is whole under *Details*. An
address is never cut. A character that shows as nothing, or that turns the
text around it, is written as its number, as *\\u{202e}*.

One card shows at a time. Those that wait show in turns, one of each app
or client, and one that has waited five minutes goes unanswered. A card
shows for a minute at the most, or for three with *look.time* at *longer*
(*windowd.json*(5)), and no answer is a no. None shows while the session is
locked or this desktop is not in front: one that showed shows again later,
with its whole time.

A press on a button answers when all of this holds; any other press on a
card does nothing, and no window hears of it:

- the card has been on the screen, where it is and as it is, for half a
  second, or for a second where another card or a banner had just been;
- it is no part of a double click (*windowd.json*(5), *pointer.double_click_ms*);
- the pointer came from beside the card onto it since the card showed, or
  since it showed elsewhere under the pointer;
- the button is let go where it went down.

Where a card comes up under the pointer, its buttons look off until the
pointer is moved off the card and back, or the card has the keyboard. Only
a mouse, a touchpad or another pointing device brings the pointer onto a
card. No program can: where one asks for the pointer to be after a lock is
not gone to if a card, a banner, a panel or a mark is there.

A card never takes the keyboard by itself. Super+A sends the keyboard to
the card that shows, onto the button that says no, and back. There Tab and
the arrow keys go from one part to the next, Shift+Tab goes back, Space and
Enter press it, the arrow keys, Page Up, Page Down, Home and End scroll a
long card, and Esc gives the keyboard back without an answer. A press beside
the card gives it back too, and so does another window that has the focus or
a panel of the desktop's that opens. A key with Ctrl, Alt or Super held is
none of the card's: a chord of the desktop's does what it always does, and
any other does nothing.

The buttons that say yes are off until every part of the card has been on
the screen, from its top to its end. What was jumped over, as with End, is
still to be shown: they turn on once the person has gone through the card
from where they left it. Page Down goes just so far that no line is left out.

windowd takes an answer from the machine's own keyboards and pointers and
from a braille display alone: no program can send one.

# AI CLIENTS

A program that speaks the Model Context Protocol, an AI client, uses the
person's apps through *actionsd*, a service of the session. In a screen
session windowd holds the socket AI clients connect to, *actions-0*, which
authd bound beside the desktop's own. When a client connects and no
actionsd runs, windowd asks *sessiond*(8) for what the service needs and
starts _/system/commands/actionsd_ (*actionsd*(8)), at most 3 times a
minute.

An app may hold work that came from a client while it has no connection to
actionsd, as when that was started again. It asks for one with the request
*wants_service* of *dukovo_app_actions_v1*, which every program of the
desktop's is offered. windowd starts actionsd for it as for a client, and
tells it which process asked. One such request of a connection counts in 10
seconds, and one for which no actionsd runs within 10 seconds is dropped.

actionsd is started with one argument, the numbers of four descriptors
with commas between them: that socket; the folder in which it keeps what
it knows of the person, _/system/state/actionsd/_*uid*; a connection to
*bundled*(8) that authd opened for the person; and its connection to this
desktop, the only one *dukovo_consent_v1* is offered on. It ends when the
connection to bundled does, and is started again for the next client. As
the desktop ends, windowd ends its own connection to actionsd, which writes
what changed and ends; one that has not after a second is killed.

Through that protocol actionsd has windowd ask the person (*CARDS*), start
an app of the person's, whose windows open behind the one in front, or that
opens none until the person opens it or a client calls for what one shows,
and say whether the person pressed Enter in a terminal (*THE PERSON'S
TYPING*). It also has windowd say whether a press in a window of Settings was
the person's own, for what lets a client do more there (*actionsd*(8)): one
made with a device within the last second, on no locked screen, by no program
that drives the desktop, and counted once. It asks as well what the person's
managers allow a client, which windowd asks *sessiond*(8).

When an app asks for an administrator's rights in a screen session,
sessiond asks windowd which client may be behind it (*sessiond*(8),
*who-asks*). windowd asks actionsd, and answers with what it calls the
app and with the client actionsd names, if it names one. With no actionsd
there, or one that ends, the answer is that no client is.

While a client acts, windowd shows its name (ADR 1049): on the title bar
of each window it acts in, after the title or over the end of the part the
program draws, and on a mark at the bottom right of the first screen, in
front of every window and banner, or at the bottom left where the banners
have the right corner. While the magnifier enlarges the whole of that
screen, the mark is in the corner of the part that shows. It takes a third
of the width at the most. Where the desktop's taskbar has the mark, windowd
draws none in the corner (*THE DESKTOP'S SHELL*). Each stays for 10 seconds after what it shows is
over, and none shows while the session is locked.

Of several clients the mark in the corner names the first and says how many
more there are. A title bar names, of those whose call goes on, the one
that acted last, and otherwise the one that acted last of all, with how
many more acted there. A longer name is cut before that count. A bar too
narrow for a name has the client's sign alone. A modal dialog fastened to
its window has no bar, and a client that acts in it is named on the bar of
that window.

A press on any of these marks, or Super+A while no card shows, opens the
list of the clients and what each does now, which can stop them all, and puts
it away again. A press
on a title bar's mark reaches no program. The list opens at its first row,
and the arrow keys, Page Up, Page Down, Home, End, the wheel and a drag
scroll it. *Open the actions log* shows what clients did: windowd asks
*sessiond*(8), which has *authd*(8) start *terminal*(1) as the person,
as for Ctrl+Alt+T, with *actions log --wait* in the shell's place
(*actions*(1)). The row is there while actionsd runs. *What it did*, below a
client, shows the settings that it changed in its last go: all with no pause of
more than ten minutes between two. Its *Open the actions log* shows what the
clients of that name did, in apps and files too. *Put back its last changes*
gives each the value it had, unless somebody changed it since, and says what
became of it. A setting of the whole computer stays, since an administrator
changes it back in Settings. A program that drives the desktop cannot choose
that.

*What the desktop does for a client* (ADR 1271) is on the card in windowd's
words: which windows, by their title and their app, which desktops, and for
windows that are arranged a small picture. What it says stays as it is while
the card shows, though a program gives its window another title. The acts are to
show, minimize, move, arrange or close windows, to make, name or go to a
desktop, to open an app, to put a text on the clipboard, to have the person
choose a picture, to lock the screen, to sign out, to restart and to shut down,
at most 20 on one card; the last five, and no other, stand alone on theirs. A yes gives actionsd a serial of windowd's own, which it hands to
desktopd with the call and with which desktopd has windowd do just that: once,
within 10 seconds, and not after the screen was locked, the client ended or the
person stopped the clients. At most 32 of them stand at once. An act that need
not be asked about gets such a serial too; to close a window, to choose a
picture, to sign out, to restart and to shut down are always asked about.

No client has anything done with a window that is private or an
administrator's, with a dialog, such as a chooser of files, or with a window
that has a private one. windowd looks before the card shows, while it shows,
as it is answered and right before the act. A card for a window that closes
goes, and the client is told that the system does not allow it. The log says
*an AI client's act was not done*, and why, once a minute at the most. An act
that was not asked about just now leaves the keyboard where the person pressed
something within the last 2 seconds, and opens an app behind the others. While
a button of the mouse is held it does nothing to windows, and until the pointer
has rested for 2 seconds nothing that has another window lie under it: the
client is told that the person is busy.

The title of a window and the name of a desktop on a card are those of now, also
when they change while the card waits; one that shows takes up to 3 changes. A
window that the person keeps out of recordings and sharing has no title for a
client, and one on the card. While a card has the keyboard (Super+A) no window
that comes up takes it. Where the window behind it closed, or the card went
without the person's answer, as one that its client takes back, no key reaches a
window for half a second: the Enter meant for the card would go there.

*A picture for a client.* A client can ask the person for one. After the yes the
screens stand still, and the person marks a part, a window or a screen, within a
minute. A second card shows the picture as it would go, at most 2,000 pixels wide
or high, with *Send*, *Choose again...* and *Don't send*. windowd gives it to
actionsd after the press on *Send*, for that call, and to no program before; no
file of it is written. A window that is private, an administrator's or kept out
of recordings, one in which the person is typing a password, a card, a
notification and what *desktopd*(8) marks are a plate in it. Where the screen
locks, the client goes or the person stops the clients, no picture goes. At most
4 calls wait for one, and those after the first ask once it is over. A program
that drives the desktop can neither mark for a client nor send.

A text that a client puts on the clipboard is offered as text and as
_application/x-dukovo-ai-client_, which holds the client's name, so that a
program can say whose it is before it pastes it. No program can offer that kind
itself: windowd leaves it out of what it tells the others. The history of copies
does not have such a text. The card shows a line break as a space and says how
many there are: in a terminal each may run what stands before it.

*Stop.* Super+Shift+Esc, and *Stop all AI clients* in the list, end what
windowd does for clients: each card is answered with a no, what was said yes to
is not done any more, and actionsd is told, which ends the calls. The key is
taken before any program has it, on a locked screen too, and cannot be changed.
Until the person chooses *Let AI clients go on* in the list, no card shows for a
client, and a mark on the first screen says *AI clients are stopped*. actionsd
keeps that on the disk; windowd starts one to write it down if none runs. A
program that drives the desktop cannot choose that row.

*What becomes of their work* a card asks right after a Stop, if there is
anything to ask: a setting that a client changed since its work began, or a job
with an administrator's rights that waits (*authd*(8), *clients-work*). A
client's work goes on over a pause of up to ten minutes. *Go on* lets the
clients go on; *Stop and put back* gives each of those settings the value it
had, unless somebody changed it since, ends the jobs, and says what went back
and what stayed, and why; *Stay stopped*, or no answer, leaves everything as it
is. What the clients did in apps and files is not put back. The question comes
again by Stop, and by a row of the list. On a locked screen it does not show,
and what is pressed there is no answer. The changes are those that Settings and
the desktop noted in _~/.local/state/settings-file/changed.json_, by the key that
actionsd gives with each client. Those notes also say what clients changed in the
last ten minutes that worked before windowd was started again. A program that
drives the desktop can press none of the buttons.

windowd gives actionsd and desktopd an end each of a connection between them,
over which a client's calls reach the desktop, and another whenever either is
started again.

# THE DESKTOP'S SHELL

The taskbar, the Super menu and the wallpaper are drawn by *desktopd*, a
program of the session (*desktopd*(8), ADRs 1200 to 1202). In a screen session (*A SCREEN
SESSION*) windowd starts _/system/commands/desktopd_ as soon as it runs,
unless *session.shell* is *false* (*windowd.json*(5)); a change of the
setting ends it or starts it at once. A desktop that *desktop*(1) started
has none.

desktopd is started with one argument, the number of the descriptor of its
connection to the desktop, on which alone *dukovo_shell_manager_v1* is
offered, and with the person's languages in *LANGUAGE*. When the desktop
ends, or the setting has it end, windowd ends its own connection to it, and
kills one that has not ended a second later.

*When it ends* by itself, windowd says so in the system's log (*log
desktop windowd*) and starts it again, at most 3 times a minute. When the
third ends too, a notice says *The desktop stopped. Ctrl+Alt+T opens a
terminal; signing out starts it again.*, and windowd tries once a minute
until one has run for a minute. From the second end within a minute on,
desktopd is started with a second argument, *plain*, and does without what
may have ended it.

*When it hangs.* windowd asks desktopd whether it runs with each key and
press that goes to it, and once a minute while something else wakes
windowd. One that has not answered within a second is as gone until it
answers: Super shows windowd's own list of windows, and the desktop's other
keys (*desktop*(1), *KEYS*) go to the program that has the keyboard. The
Super that waited for the answer shows the list then. One that has not
answered within 5 seconds is killed and started again.

*The keys of its views.* *Super+W*, *Super+Shift+W* and *Super+Tab* go to
desktopd. While it hangs *Super+W* shows windowd's list of windows, and the
other two do nothing. *Super+Space* held for 300 milliseconds has every
window show as an outline until either key is let go or another is pressed.
The keys that the person gave these instead do the same.
A window that fills its screen and has locked the pointer to itself, as a
game does, keeps all of these from acting, and every swipe of three or four
fingers (*TOUCHPADS*): they reach nobody.

*A switch between windows.* *Alt+Tab*, and *Alt* with the key above Tab for
the windows of the app worked in, choose a window as they are pressed: the
one used before the present one, or with Shift the one used longest ago, of
those that show on every screen and then the minimized ones. Alt let go
within 150 milliseconds shows that window, and nothing else is seen. After
that, or as the key is pressed again, desktopd is asked for its panel, and
every key is the panel's until Alt is let go. windowd holds the keys until
the panel has the keyboard, 64 presses and releases at the most, and counts
the steps itself: Alt let go before then shows the window they came to. A
session that is locked or not in front, or a press that gives the keyboard
to something else, ends the switch with nothing chosen. When desktopd ends
or does not answer within a second, windowd's own list goes on at the same
choice. A desktop without desktopd shows that list at the first press. The
windows are those that *switcher* in *desktop.json*(5) says, for desktopd's
panel, a quick press and windowd's own list alike: windowd reads that much of
the file, and leaves it to desktopd to say what is wrong in it. Where
the person gave the switch other keys, their Ctrl, Alt or Super holds it as
Alt does here.

*The apps' icons.* windowd reads no picture files. When an app's first
window is about to show, it asks desktopd for the app's icon, drawn for the
scale of the window's screen, and again for each other scale a window of the
app comes to (ADR 1260). The title bar and the tile after a snap show it.
No window waits for it: a plain window's icon shows until it is there, and
stays where the app has none and on a desktop without desktopd. The icons
are kept until the app's last window closes, also when desktopd ends; the
next one is asked for them all. An elevated program's window has the shield
(*LOOKS*), and a program that no launcher started a plain window's icon.

*The panels.* The taskbar, the Super menu and the desktop's other panels
are surfaces of desktopd's (ADR 1202). From the front, a screen shows windowd's own cards,
prompts and notifications; the panels of the layer *top*; a window that
fills the screen; those of the layer *panel*; the windows; those of the
layer *background*; and the picture. There are at most 64 panels.

A panel may reserve rows or columns at an edge of its screen, at most a
third of the screen in each direction. What is left is the work area:
maximized and snapped windows fill it or their part of it, a new window
is in its middle, and dialogs, popups, the window menu, the list of
windows and the notifications keep to it. When it changes, the windows that
fill a part of the screen follow. Any other moves only if its title bar or
its buttons were in the work area and are no more: it goes into what is left
by the least way, is asked to be smaller only if it is larger than that, and
is where it was, as large as it was, once there is room again, unless the
person moved or resized it meanwhile. A window that fills the screen has all
of it.

A panel that can have the keyboard has it from a press on it, or when
desktopd asks for something the person did within the last second. The
window the person works in stays that, and has the keyboard again when
the panel goes. Keys typed after desktopd asked and before the panel
shows are held for it, for 250 milliseconds and 64 presses and releases
at the most.

A picture is read from a memory file desktopd sealed, in the pixels of
its screen, and shows over the one before within a second at the most, or
at once where the person wants no motion. When desktopd ends, the
picture stays, and so does the work area until the next one has a panel
on the screen; where *session.shell* becomes *false*, the windows have the
whole screen again at once. The pictures of a screen that is pulled out are kept for a
minute.

*What desktopd shows for the system.* desktopd shows the notifications once
it was given a connection to *notifyd*(8), and the mark that says which AI
clients act on its panels of the name it gives, for as long as it has the
object for the two (*dukovo_shell_area_v1*) and answers. The connection
speaks for the person's account and session. In a screen session windowd
asks *sessiond*(8) for it (*notifications*) once it has said that the desktop
is up, and passes it on without reading it; a desktop that root runs with no session makes its own; any other has
none. windowd shows the notifications itself before that, when desktopd lets
the object go, asks for another connection, ends or hangs. It asks desktopd
whether it runs after each notification that comes, and shows the ones that
desktopd did not answer for within a second. What windowd has to say itself,
as of the battery, it always shows.

windowd's own mark shows on each screen where such a panel is there and is
not all seen, as under a window that fills the screen or while the magnifier
enlarges a part of it. It shows on the first screen when there is no such
panel on any: with no desktopd, one that hangs, or a taskbar that is hidden.
So a screen never has both, and no client acts without a mark.

*The desktop's views*: desktopd may have the windows of a screen anywhere on
it and at any size, as to show all of them side by side. It says where each
goes, how much of it shows, and how bright what lies behind them is, and
windowd takes them there within a second at the most, and back. A window
that desktopd gives no place fades out, and one that is minimized shows if
it has one. Meanwhile the pointer, the wheel and touches reach none of the
screen's windows, their popups are done, and the keys go where they went.
windowd shows the windows in their own places at once when the session is
locked or not in front, the screen goes, or desktopd ends or does not
answer for a second. Fingers on a touchpad may have a view follow them
(*TOUCHPADS*), and one that they take back is over. Where three frames in a
row come late, windows move as plates for the next 10 seconds: rectangles in
the color of their frames, with their titles. Where frames come late again
soon after that, it is for four times as long, up to 10 minutes. At rest
windows show whole.

desktopd may also have one window seen in its place, in front and minimized
or not, or all windows of a screen seen through: the others show as
outlines, over 120 milliseconds. That gives no window the keyboard and
changes nothing about any, and is over with desktopd.

*What desktopd is told of the windows*: of each that is no dialog and no
utility window its title and its application ID, both without control
characters and cut to 1024 and 256 bytes, how and where it is, and which
launcher it belongs to (*launchers*(5)). That comes from who started the
program, and never from what the program says of itself: a bundle's app
belongs to its own bundle, whose launcher the application ID chooses where
there are several, and a program of the system to the launcher it was
started for. Every other window, and one that runs as the administrator, is
a program's, whose application ID proves nothing. windowd
follows the launchers of the person's bundles as *bundled*(8) lists them.
A window server that was started again in a screen session asks *sessiond*(8)
what the programs that still run were started for, and starts desktopd once
it knows or half a second has passed. One that was started again at a console
has nobody to ask: the windows of the system's programs that come back to it
are of no launcher.

*What desktopd asks for* is held to the person. Raising a window, closing
one and closing all of an app's each need the serial of a key or button
event that desktopd was sent within the last second, and a serial serves
once. Going to another desktop needs one as well, or a step of the wheel
over a panel of desktopd's within the last second, which lets that once and
nothing else. A start of an app without one is done, and the app's first window
opens behind the others; with one it opens in front, unless the person
pressed something in another program since. The program of such a start is
given an activation token (*xdg-activation-v1*) in _XDG_ACTIVATION_TOKEN_,
by which the window comes in front whichever program shows it: an app that
runs already takes over what the new process was started with, and that ends.
Its window comes back out of the minimized ones, and one on another desktop
takes the person there. One start brings one window in front, by the token or
as the first of its process. A terminal gets no token, nor does what runs in
one or as the administrator, and neither does a start that no press led to or
that is for an AI client: a window that came up behind so is not one that the
person used. What desktopd starts itself, as a file that the person opened in
the Super menu, has a token for the press as well. So has an app whose
notification the person pressed while it runs: *notifyd*(8) hands it on. If
they pressed it in a menu of the desktop's, as the notification center, and
nothing since, the window takes the keyboard from that menu, which is told that
the person is done with it; any other menu keeps the keyboard until it closes.
The list of what AI clients do now opens, as with Super+A, for such an event
alone. No app is started while the session is locked or not in front.

# THE PERSON'S TYPING

windowd notes each press of Enter, on the keyboard or its keypad, that
comes from a keyboard and goes to a window of one of the session's
terminals. A key that repeats, and a key from the on-screen keyboard,
an input method, a braille display, the mouse keys or the screen reader,
is not noted. The
terminal then says which terminal of its own the press went to
(*dukovo_typed_v1*), within 2 seconds. A word so completed counts once,
for 2 seconds, and shows that the person pressed Enter in that
terminal.

# THE WINDOW OF A PROCESS

A program of the person's own may ask whether a process has a window, and
have it shown (*dukovo_find_window_v1*): the window of files does, to show
what holds a drive that cannot be taken out. The window is one of the
process, or of the nearest process above it that has one, at most 63 up,
as a command in a shell has the terminal's; of several it is the one used
last, and none is the asking program's own. It is shown with the keyboard,
on its own desktop, for a key or button event that the program was sent, or
an act of the screen reader's in it, within the last second, which shows
one window. A request without one is passed over and logged, once a minute at
the most.

# A TERMINAL IN AN APP'S WINDOW

An app with the permission *terminal* (*dukovo-permissions*(7)) names a place in
its window, and windowd has *terminal*(1) started for it and lays its window
there (*dukovo_terminal_panes_v1*, ADR 1476). It is started as from the menu,
as the person and outside the app's sandbox, for a key or button event that the
app was sent or an act of the person's screen reader in it, within the last
second, or for the person's yes to the permission. An app has 16 such places at
the most, of which one shows in each window, and one Terminal starts at a time.
One that shows no window within 10 seconds is waited for no more.

The title bar over the place and the line around it are windowd's. A drag of it,
and its window menu, move the app's window, with which the place goes. The app is
told of no key or press there, nothing that it captures has the Terminal in it,
and nothing of the app's lies over it while the person works in it. A place of
less than 320 by 120 shows nothing. The keyboard goes there by a press, or by
the keys *pane* and *pane_switch* (*windowd.json*(5)); where the Terminal goes
while the person types in it, no window has the keyboard until they go to one.
A screen reader calls it *Terminal, in* and the title of the app's window.
A press counts once what is under the pointer has been there for half a
second.

Where the app closes its window or ends, or may have no Terminal any more, the
Terminal has one second to say that nothing runs in it. Else its window gets a
frame of its own, and the keyboard if the person typed in it last. One that has
a frame of its own already goes on in that.

# TOUCHPADS

Every device that *inputd*(8) marks as a touchpad, a Precision Touchpad
(*radix-input*(2)) or a Synaptics or Elantech pad on PS/2, is read by
its fingers, in millimeters and milliseconds, by the rules of ADR 1132
(*windowd.json*(5), *TOUCHPAD*). A pointing stick is read by its own
rules. windowd logs *desktop: the touchpads are heard* or *not heard*
when that changes.

*Pointer.* One finger moves the pointer on a curve of its speed: about
10 pixels for each millimeter between 7 and 130 millimeters a second,
less below 7 for fine work, and up to 5 times as far from 520 on. The
pointer stays put for a tremor of 0.2 millimeter.

*Taps.* A finger that goes down and up within 180 milliseconds and
moves less than 2 millimeters is a click: one finger the left button,
two the right, three the middle. The press is sent at the lift. A finger
that lands again within 180 milliseconds holds the button while it
moves (a drag), and lifting releases it. A second quick tap that does not
move is a double click.

*Clicks.* On a touchpad whose surface is the button, one finger in the
bottom 15 percent presses the left button, or the right in its right 40
percent. Two fingers press the right button and three the middle. A
thumb at rest is not counted. A pad with the TrackPoint's buttons in its
top 10 millimeters has them there: left, middle and right in 40, 20 and
40 percent of its width. They go through the pointing stick's rules.

*Scrolling.* Two fingers that move together, within 30 degrees, more
than 1.5 millimeters, scroll: one way until the other has moved 5
millimeters. A program is sent *wl_pointer* axis events of source
*finger*, with no *value120*, and an axis stop for each axis that scrolled
when the fingers lift. A program whose *wl_pointer* objects are all
below version 5 hears no stop, so windowd goes on scrolling for it,
slowing to a stop within 2 seconds. A touch ends that. A pad that
reports two corners of a box scrolls by the box's middle and does not
pinch.

*Pinch.* Two fingers whose distance changes by 8 millimeters before
they move 5 together zoom. windowd gives the keyboard to the window under
the pointer, presses Ctrl for it unless Ctrl is held, sends one wheel
notch for each 10 percent of size, fingers apart away from the person
as zoom in, and lets its Ctrl go at the end. A Ctrl pressed during the
pinch is the person's from then on, and once Ctrl is up the pinch zooms
no more.

*Swipes.* Three or more fingers that move more than 8 millimeters, within
30 degrees of an axis, swipe. A swipe is armed after 25 millimeters and
acts when the fingers lift, or at once above 150 millimeters a second.
Coming back under 20 millimeters cancels it. In a desktop without
*desktopd*(8), and while it does not answer:

- Three fingers right or left choose a window as Alt+Tab does, right
  the next: the list shows when the swipe is armed, each further 25
  millimeters steps it, resting holds it, lifting chooses it, and coming
  back puts it away.
- Three fingers up show the list of windows, or bring back what three
  down took away. Three down show the desktop: every window that shows is
  minimized, and up again brings them back with the one used last in
  front.
- Four fingers left go to the next desktop, and right to the previous.
- A tap of four fingers opens the center with the notifications and puts
  it away, as Super+N does, where *desktopd*(8) takes the desktop's keys,
  and else does nothing. Four fingers up do nothing.

While desktopd takes the desktop's keys (*THE DESKTOP'S SHELL*), what a
swipe is for is settled as it begins, and what it moves follows the fingers
one to one, from the first 8 millimeters on until 42. Fingers that lift past
half of that way finish it, and so does a flick, at 100 millimeters a second
or more. Others take it back, and so do one more finger that lands and a
button.

- Three fingers up open the view of every window side by side, and three
  down close it.
- Three fingers down with no view open clear the desk as *Super+D* does, as
  they lift. Three up then bring the windows back, and open nothing.
- Three fingers right or left hold the switch between windows as Alt+Tab
  does, right the next: each further 25 millimeters steps it, lifting shows
  the chosen window, and coming back changes nothing.
- Four fingers up open the overview of the desktops, and four down close
  it.
- Four fingers left go to the next desktop, and right to the one before. At
  an end of the row the desktop gives by 6 percent of its screen at the most
  and comes back.

Where the person wants less motion nothing follows the fingers, and what
the swipe is for is done as they lift.

*Palms.* A touch the pad calls a palm is never a finger. A touch that
lands in the 6 percent at either edge (10 with *strict*) and does not
move 5 millimeters inward within 200 milliseconds neither taps nor
scrolls, and moves the pointer once it comes in. A touch that lands
within 300 milliseconds of a key of the machine's own keyboard, 500
when keys come fast, is a palm; Shift, Ctrl, Alt and Super, and keys
pressed with one held, do not count. The machine's own keyboard is one on
the PS/2 controller, or one on the touchpad's bus with the touchpad's
maker. With *strict* there are no taps for 500 milliseconds after typing.

*The touchpad key.* KEY_TOUCHPAD_TOGGLE, F21, or Super+Ctrl+F24, as
Windows touchpad drivers send it, turns the touchpads off, or on again,
and shows the level with the touchpad's icon and *Off* or *On* (*LAPTOPS*),
which a screen reader says as *Touchpad off* or *Touchpad on*. A mouse that comes
or goes, or a new setting, undoes what the key did. Turning the
touchpads off lets go of any button they hold. A machine with no
touchpad ignores the key.

*Pointing sticks.* A device with INPUT_PROP_POINTING_STICK moves the
pointer on the mouse's curve. The middle button held while the stick is
pushed scrolls; a middle press let go within 200 milliseconds with no
push is a middle click.

When events were lost (*SYN_DROPPED*) windowd ends what the fingers were
doing, lets go of every key and button, and reads the fingers again from
the device.

# LAPTOPS

*The level.* A small box near the bottom of the screen the pointer is
on shows for a moment and a half: an icon, a bar and the percent, or a
word in the bar's place. A new one takes the place of one that shows,
and a screen reader says it. Its look is the theme's *[level]*
(*windowd-theme*(5)).

*Brightness.* The brightness keys (KEY_BRIGHTNESSUP, KEY_BRIGHTNESSDOWN,
KEY_BRIGHTNESS_CYCLE and KEY_BRIGHTNESS_ZERO) work whatever else is
held, and no program is given them. In a screen session windowd asks
*sessiond*(8), which owns the brightness, for the step (*brightness up*,
*down*, *cycle* or *least* on the link), and shows the level with the
percent it is told. A desktop started from a console has no one to ask
and does nothing with them.

*The battery.* On a machine with a battery, the first line of the list
of windows says what the battery is doing and its charge, as *On
battery, 75%, about 2 h left*. It is no window: the keys and the pointer
pass over it, and a screen reader reads it with the list. Plugging the
charger in or pulling it shows the level, *Charging* or *On battery*,
with the charge. At 10 percent a notification from *System* says
*Battery low:* _P_*%* and the time left; at 5 percent a critical one
says *Battery very low:* _P_*%* and stays until it is taken away. When
the battery is almost empty a critical one says that the computer shuts
down, or sleeps, in 60 seconds, and goes when the machine is plugged in.
sessiond decides when; windowd shows what it is told.

*The lid.* sessiond locks the session and turns the screens off when
the lid closes. windowd is told *lid closed* or *lid open* and writes
*desktop: the lid closed* or *desktop: the lid opened* in its log; it
does nothing more with it until a display driver can tell the built-in
panel from other screens.

*Sleep.* The sleep key asks sessiond to put the machine to sleep. Whoever
asked for a sleep, windowd is told before and after it, and tells every
program that bound *dukovo_power_v1* (*dukovo-power*(7), ADR 1183). In a
desktop started from a console the key does nothing.

# THE HELP LINE

While no window is open on a desktop that is not locked and that has no
taskbar on its first screen, such as when *desktopd*(8) does not run,
windowd draws one line in the middle of that screen. In a screen session it
says *Press Ctrl+Alt+T to open a terminal. Press Ctrl+Alt+Delete to lock,
sign out or shut down.* In a desktop that *desktop*(1) started it says
*Press Ctrl+Alt+T to open a terminal.* It goes as soon as a window or a
taskbar shows, and comes back when neither is there.

With mouse keys the number pad's keys are the pointer's and reach no
program (ADR 0893, *desktop*(1), *MOUSE KEYS*). The pointer goes as
for a mouse that moved so far, after the speed's curve: a program that
asked for a mouse's own motion is told it, a constraint holds it, and
a window dragged by it snaps as by a mouse. While a direction key is
held windowd moves the pointer every 8 milliseconds; with none held
nothing wakes it.

The pointer is the display layer's pointer plane, and moves when the
mouse does without a frame being drawn (ADR 0715). A mouse moved slowly
moves the pointer a pixel for each count, to point at a pixel; moved
fast, up to two and a half times as far; the settings make every
motion longer or shorter. A device that says where it
points, as a tablet does, points at that place of the first screen. A
wheel scrolls the window under the pointer. On a card with no pointer
plane no pointer shows.

The pointer's pictures are a set of drawings (*windowd-pointers*(5),
ADR 0877): the set *dukovo* is built in, and a set of a person's own
is laid over it shape by shape. The settings name the set, the
pointer's size, from 24 to 64, and its color, white, black or yellow
(*windowd.json*(5), *POINTER*). A picture is drawn for the very size
it shows at, the size set times the scale of the screen the pointer is
on, up to what that screen's pointer plane has room for: 128 pixels
on most cards, 64 on some.

Over windowd's own things the pointer is the arrow, the arrows of the
edge it would drag, and the four arrows while a window follows it.
Over a program's surface it is what the program asks for: a shape by
its name (*wp_cursor_shape_device_v1.set_shape*), which windowd draws
from the set, or a surface of the program's own
(*wl_pointer.set_cursor*), of which 64 by 64 pixels show. A program
that asks for nothing is shown the arrow. The shapes *wait* and
*progress* turn, once in 1.1 seconds, with only the pointer's plane
changed and no frame drawn; with *look.motion* reduced they stand
still.

Every motion of a mouse is also told to a program that asks
(*zwp_relative_pointer_v1*), to the surface with the pointer: as far
as the pointer went for it, and as the mouse's own counts. A program
may ask for the pointer to stay where it is on a surface of its own,
or to stay on the surface or a region of it
(*zwp_pointer_constraints_v1*). windowd says when that holds: while the
surface has the pointer, its window is the one the person works in,
and the desktop itself has no hold of the pointer, as while a window
is dragged or the list of windows shows. One asked for once is gone
when it stops holding; one asked for to last holds again when the
person comes back to the window. A lock begins only for a pointer that a
mouse moves: one that a tablet, a virtual machine's window or a helper
from afar puts at places tells of no motion, and the program goes on
hearing where it is. When a lock ends, the pointer is
where the program last said it would have it, if that is on the
surface.

The time a key or pointer event carries is in milliseconds. A program
that makes a timestamps object for its keyboard or its pointer
(*zwp_input_timestamps_v1*) is sent the whole time just before each
event: the time the kernel's driver read the event at, on the monotonic
clock, in nanoseconds (ADR 0723). Only the program an event goes to is
told its time.

# WINDOWS' PLACES

A program may give a window a name of its own that lasts longer than
the window does, before the window first shows
(*dukovo_session_manager_v1.name_window*, ADR 0729): *main*, or the
name of a terminal's profile. With the window's application id the
name is how windowd knows the window again. A name is one window's at
a time.

windowd keeps where each named window was: its screen, the place and
the size of its frame, and whether it was maximized or snapped and to
what, and its group (*desktop*(1), *SNAPPING*), and whether the person
keeps it on top and shows it on all desktops. A window that shows with a
name windowd knows is asked for that size in its first configure and shows there, on the desktop that
shows, and never minimized. If its screen is not there it shows on the
screen the pointer is on, and goes to its own when that is back. The
tabs of a frame (*TABS*) are kept as such, in their order and with the one
that showed: each window goes to those of its frame that are there again,
while its program still has them go together.

The places are in a file of the person's (*FILES*), written a second
after the windows last changed and when the window server ends. It
holds the last 256 windows that changed, and outlives the desktop.

The file also holds what a window server needs that is started again
in its desktop (ADR 0848): for each named window its desktop, whether
it was minimized and whether it was open; for each screen how many
desktops its row has and which showed; and for each desktop where its
snapped windows' zones meet, the columns of a
layout of thirds among them. Such a window server has the rows and
the zones as they were, and for 30 seconds from its start it awaits
the windows that were open. One of them that shows within that time
is put back on its desktop, minimized if it was; it is given the
keyboard only if it shows on the desktop the person is on. A window
that was closed, and one that shows after the 30 seconds, shows where
the person is. The rows of at most 64 screens are read.

A desktop's first window server has the rows and the zones as they were too,
and awaits no window. One of a program that the sign-in started (*desktop*(1),
*STARTUP APPS*) shows on the desktop it was on, never minimized, until the
person has used a window of that program or asked for it. Any other shows
where the person is.

With *windows.keep_desktops* off (*windowd.json*(5)) the file has none of the
rows and the zones, and every window's desktop is the first. Both kinds of
window server then have one desktop on each screen, with every window that is
known again on it, at its place.

# NOTIFICATIONS AND THE NOTICE

windowd follows *notifyd*(8) over one connection, asking for every
notification from then on and none from before, and shows those of its
own person and of the system as banners (*desktop*(1), *NOTIFICATIONS*,
ADR 0845). Whose a notification is, is the *user* notifyd puts on its
line from what the kernel says of the sender: the number of the
account windowd runs as, or 0. A line without it is not shown, nor one
that notifyd says is not to show as a banner. One that notifyd says is gone
is taken away. A line longer than 32 KiB ends the connection, which is made
again. While desktopd shows the notifications, windowd shows none of
notifyd's (*THE DESKTOP'S SHELL*).

The banners are windowd's own pixels over the windows, and belong to
no program. A press of a button on a banner is the banner's, unless
another button is held already, as during a drag. Where a banner is,
the pointer is over no window. Super+Shift+N takes away every
notification that windowd shows, as a press on each would, and a screen
reader is told how many went.

consoled tells windowd, on the connection of the loan, when a password
or a question waits at the prompt of the console the desktop stands in
(*consoled*(8), *LENDING THE SCREENS*, ADR 0846). windowd shows its
notice for as long as one waits. windowd reads Ctrl+Alt+Delete from no
keyboard as a key for a program: the kernel keeps it for consoled, and
where a keyboard's events reached windowd all the same, the press is
given to no window.

# SCREEN READER

consoled tells windowd, on the connection of the loan, whether
something reads the screens to the person: the screen reader's voice,
a braille display, or both (*consoled*(8), *LENDING THE SCREENS*, ADR
0882). While something does, windowd runs the desktop's screen reader,
*desktop-reader*(8), and ends it when nothing does, and with the
desktop (ADR 0881).

In a session signed in at the screen, *sessiond*(8) lends the screens and
says the same on a connection for the reader alone, which comes with *reader
comes* on its link and ends when nothing reads any more (ADR 1188). What
follows says *consoled* for whichever of the two lends the screens. sessiond
passes on what the reader has said while the session is in front.
Super+Ctrl+S asks sessiond to turn the reader on or off.

The reader is started with one end of a pair of sockets. On that
connection alone windowd offers *dukovo_reader_v1*, through which the
reader is told of each window, which has the keyboard, what the
windows' programs say they hold (*dukovo-accessibility*(7)), and the
keys pressed with the reader key held, *Caps Lock* or *Insert*
(*reader*(1), *KEYS*). No program on the desktop's socket is offered
that global, and one that asks for it by a guessed number is
disconnected. windowd reads none of what a program says its window
holds: it counts the updates and passes them on, at most 64 that the
reader has not read for each window, after which the program is told
to stop until they are read.

What the reader has said, and the text screen it writes for a braille
display, windowd passes to consoled, which alone speaks to
*readerd*(8) and to the display. What a braille display's keys type,
consoled tells windowd, which gives each key to the window with the
keyboard as if the keyboard had typed it; a character that no key of
the layout types is dropped.

A panel of the desktop's (*THE DESKTOP'S SHELL*) is a window to the
reader, by the name *desktopd* gave it.

windowd's own lists, the window's menu and the menus of desktops and
screens beside it, the zones of the layouts to pick from, each with the
digit that chooses it, and the notifications are read as a window's, and
what it does to the window with the keyboard is said in a word. A bar of
tabs (*TABS*) is a list of tabs, each with its title and _not saved_ if it has
changes, and as the keyboard comes to a tab it is said which of how many it
is. A card (*CARDS*) is said as it appears, who asks first,
and read part by part once Super+A sent the keyboard to it. The name of
an AI client is said as it begins to act. Around the thing the reader is on windowd draws the
mark, in the theme's *reading-mark-color* (*windowd-theme*(5)), unless
*reader.mark* is *false* (*windowd.json*(5)).

A reader that ends by itself is started again, three times in a
minute at the most. windowd logs *the screen reader ended*, and says
*The screen reader started again* in words and as a notification. One that cannot be started is
logged as *the screen reader could not be started*, with why.

# COLOR FILTERS

A color filter (*windowd.json*(5), *COLORS*) is one matrix of three
rows and an offset, in whole numbers with 12 bits after the point (ADR
0887). windowd draws a frame as it does without one, and then puts
each pixel of the rectangles it just drew through the matrix, where
the frame's picture lies in memory: nine multiplications a pixel, for
the pixels that changed and no others. The pointer's picture is
filtered when it is drawn; what is added to a pixel of it is added by
as much as the pixel shows, so that the picture's clear part stays
clear.

A filtered screen shows no program's buffer from where it is (*FULL
SCREEN*): a program's pixels are its own, and windowd changes none of
them. When a filter goes on or off every screen is drawn whole once.

The three corrections add, to channels the person sees well, the
difference of two channels they tell apart poorly: how much greener
than red a color is for the two red-green kinds, and how much greener
than blue for the blue-yellow kind. A gray, whose channels are equal,
stays the gray it was under each of them.

The screen tint (*windowd.json*(5), *TINT*, ADR 1171) is a matrix too,
of three gains, one a channel: the filter and the tint make one matrix
together, the filter first, so a tint costs no more than a filter. Its
hours are kept on the wall clock in the system's time zone: windowd
wakes at the next edge of them and at no other time for the tint.

# POINTER LOCATOR

With *pointer.locate* on (*windowd.json*(5), *POINTER*, ADR 1172),
Ctrl pressed and let go alone within a second, with no other key,
button, wheel, scroll or touchpad gesture between, draws rings about
the pointer's tip on the screen it is on. The keys are taken as the
person presses them, so with sticky keys on a tap latches Ctrl and
draws the rings too. They are a picture of windowd's own in front of
everything the screen shows and under the pointer, drawn anew each
frame for 600 milliseconds while their radius closes from 64 points to
8, in the color of the screen reader's mark between two dark lines. On
a magnified screen they are drawn as much smaller as the screen is
enlarged, so they show as large as elsewhere, and a lens shows them
enlarged about the tip with the rest, smaller if the lens is too small
for them to show whole. With *look.motion* reduced one
ring stays at 32 points.

# MAGNIFIER

As the whole screen (*windowd.json*(5), *MAGNIFIER*), the magnifier
has one screen, the one the pointer is on, show a part of itself, its
view (ADR 0886). windowd draws that screen from the same scene at the
screen's scale times the magnification, with everything moved up and
to the left by the whole pixel nearest to the view's corner. Nothing
of the layout changes, and no program is told. What is windowd's own
on that screen, the frames, the menus and lists and the notifications,
is drawn for the zoom nearest to how large it shows, up to four, and
enlarged from there; a program's pixels are enlarged, by the nearest
pixel at a whole factor when *magnifier.smooth* is *false*. A still
view draws nothing, and a view that moved draws what changed place.

The view follows the pointer, and goes to the thing with the keyboard,
to the text cursor and to the reader's mark when one of them is
somewhere else than it was, each if *magnifier.follow* names it. For
windowd's own lists and menus it knows where those are. A program is
asked for the two with *wanted*'s bit 2 while the view follows either,
and answers with *spot* (*dukovo-accessibility*(7)). After it went to
one of them the view stays until the pointer moves.

As a lens (ADR 0894), the screen is drawn as it is, and then the scene
is drawn a second time into the lens's box, enlarged about the
pointer's tip, with the theme's *lens-border-color* around it
(*windowd-theme*(5)). All of the box is drawn again whenever it moves
or anything under it changes, and no more of the screen than without
it.

The pointer's picture is drawn as much larger, up to the 128 pixels of
its plane. A screen the magnifier is on shows no program's buffer from
where it is (*FULL SCREEN*). A color filter changes what the magnifier
shows as it does all else, once.

# TEST INPUT

The windowd of a test image, built with the feature *test-input*,
offers one more global, *dukovo_test_input_v1* (ADR 1039). The windowd
of a release image has no code for it and offers nothing of the kind.
Only the person's own programs are offered it; a program in a bundle's
sandbox is not. A test binds it to press and release keys by their evdev
codes, type text with the person's layout, move the pointer, press
buttons, turn the wheels, scroll as two fingers on a touchpad do, move a
mouse, and hear which windows are mapped and which has the keyboard. The
input goes through the calls a keyboard's and a mouse's do, so the desktop's chords and its rules for the pointer apply
to it. The protocol's file is _dukovo-test-input-v1.xml_ of the window
protocols; _dukui-driver_, a program a test carries, speaks it. With
*WINDOWD_TEST_DESKTOPD* in its environment such a windowd starts
*desktopd*(8) in a desktop at a console as well: the installed one for
_1_, or the program at the path it holds.

Version 2 adds the window's accessibility tree. The request *tree* names
a window by the number the test input gave it, and windowd answers with
the events *tree_part*, which carry the tree as JSON in pieces of 2048
bytes at the most, and then *tree*, which says whether the window has a
tree and where the top left corner of its geometry is on the desktop. To a
test that bound version 7 one event, *tree_file*, gives the tree in a file
in place of the pieces: windowd cuts off a program whose connection is full
of what it has yet to read, and a large tree in pieces fills it.
The tree is an update that holds all of it (*dukovo-accessibility*(7),
*AN UPDATE*): windowd puts the updates the window's program sent
together, the first with the whole tree and each later one with the
nodes that changed, and drops a node that the root no longer reaches. It
keeps at most 8192 nodes for a window, dropping those past it as the
screen reader does, and at most 16 MiB of them, and none of a tree that
comes to more. A window whose program does not describe it has no tree.

Version 3 adds text input (ADR 1034). The requests *compose*,
*commit* and *delete_around* play an input method for the window that
has the keyboard: windowd sends *preedit_string*, *commit_string* or
*delete_surrounding_text*, in bytes of the text around the cursor, and
*done* through each text input the window's program enabled
(*TEXT INPUT*), and nothing if it enabled none. The event
*text_input_state* says what that program last committed of its text
input: whether it enabled one, the content purpose and hints, the text
around the cursor cut to 512 bytes around the cursor, and the cursor's
place in that text; neither, for a field whose hints include
*hidden_text* or *sensitive_data*. It is sent when a test binds and whenever it changes, to the
tests that bound version 3, so that a test can wait for a field to
enable text input before it types.

Version 4 adds the machine's power: with the request *power* a test says
what powers the machine and whether it saves power, which the programs are
then told (ADR 1183).

Version 5 adds the touchpad. The request *fingers* scrolls what is under
the pointer by a distance right and one down, in logical pixels, with the
axis source finger, as a touchpad's two fingers do; a distance of 0 on
both lifts them, which tells each axis that scrolled to stop. windowd
does not go on scrolling for a program too old to hear the stop, as it
does after a touchpad.

Version 6 adds the screens' frames: the request *frames* asks how many were
drawn since a test last asked, how many of them came late and how long the
longest took to draw.

Version 8 adds the mouse: the request *mouse* is a report of a mouse that
moved by counts right and down, for a program that holds the pointer and
hears the mouse's own motion.

While a test is bound, windowd asks the program of every window it
describes for its tree, as it does while a reader listens, and stops
when the last test is gone. The window's reader, if one runs, is passed
the updates as before. A test that binds and asks for a tree at once,
as each run of *dukui-driver find* does, asks before the program has
answered: windowd holds such a request until the program's whole tree
comes, and answers that there is none if the window goes or its program
stops describing it first. It holds one as well while a popup of the
window, such as a menu, has its place and does not show yet: a click on
an item would go to what is there still. A test that goes takes its
requests with it.

# THE WINDOW SERVER'S START

*desktop*(1) starts the window server as

```
windowd --serve 5,6,9
windowd --serve 5,6,9 --again
```

The three numbers are descriptors it hands down: the listening socket
programs connect to, the listening socket of the bundles' runners
(*APPS' SOCKETS*), and the writing end of a pipe. Once the window
server has the screens and listens, it writes one line, *up*, on the
pipe and closes it; desktop starts the person's command only then.
*--again* says that it is not the desktop's first window server: it
puts back what the one before kept (*WINDOWS' PLACES*), and draws its
first frame over that one's last picture.

A window server that is sent SIGUSR2 writes the places and ends with
status 75, without giving the screens back, and desktop starts another
(*desktop*(1), *THE SESSION*). Nobody else starts windowd with
*--serve*: without the descriptors it says so and ends.

# A SCREEN SESSION

The desktop of a graphical session (ADR 1120) is not started by the
person. *authd*(8) starts it, as the person, in a domain and a login
session that are not the person's, so that none of the person's programs
can signal, trace or replace it (*authd*(8), SCREEN SESSIONS). authd runs

```
windowd --keep-screen
```

with the descriptors the session needs already open: _/devices/null_ as 0
to 2, the display holder *sessiond* opened for the session as 3, the link
to *sessiond* as 4, and the listening sockets *wayland-0*,
*wayland-0.apps* and *actions-0*, which authd bound in
_/system/live/authd/screens/_*N*, as 5 to 7. It takes no other argument. This keeper binds nothing, runs no
command and has no pipe to *desktop*: it starts the window server as

```
windowd --serve --screen HOLDER,LINK,DESKTOP,RUNNERS,CLIENTS
windowd --serve --screen HOLDER,LINK,DESKTOP,RUNNERS,CLIENTS --again
```

the five numbers being the descriptors it hands down, copies of its own
3 to 7, in the order holder, link, desktop's socket, runners' socket and
AI clients' socket, and *--again* meaning
as it does for *--serve*. It hands all five to each window server it
starts, so the sockets and the link outlast one, and starts another after
a fault as *desktop* does (*THE WINDOW SERVER'S START*). One that cannot
stay up, more than 3 starts in 60 seconds, ends the keeper with a failure
status, which ends the session (SES-102). *WAYLAND_DISPLAY* is the
absolute path of the socket, and programs of the session find the desktop
there.

This window server has no loan from *consoled*(8): *sessiond* lends it the
screens, and it says *up* on the link, not on a pipe: once the desktop's
shell is there, or after 1.5 seconds without it (*THE DESKTOP'S SHELL*), so
that the sign-in's picture stays until there is a desktop to show. It speaks to
*sessiond* in lines on the link:

- It gives the front back when *sessiond* asks, and says what the person
  set of locking (*windowd.json*(5), *session.lock_after* and
  *session.lock_on_lid*), once it is up and each time the settings
  change. It says how the person's desktop looks too, in a *look* line
  with the scheme, the window color and intensity as written
  (*-* for one that is not set) and the text size, so that the lock
  screen looks as the desktop does. It says it again whenever the
  settings are read and the look changed.
- It tells *sessiond* when a program asks to confirm the person (*verify*),
  with a number of its own, and passes the answer (*verified*) on. When
  *sessiond* has a prompt to show it asks for a picture
  (*picture WIDTH HEIGHT*, with a memory file of its own): windowd draws
  its first screen's last frame, scaled down to that size, into the file,
  and says *picture*, before it gives the front back. It says nothing when
  it has no frame of its own to draw from, as while a full-screen window
  shows from its program's buffer. It shows a notice while *sessiond*
  says *prompt waiting*, and takes it away on *prompt none*. It passes
  *updated* on to the programs.
- It asks *sessiond* for a brightness step when a brightness key is
  pressed, and shows what *sessiond* says of the brightness, the
  charger, the battery and a low or almost empty battery (*level*,
  *battery*, *battery-low*, *battery-critical*), and hears *lid closed*
  and *lid open*, *sleep* and *wake*, and what powers the machine
  (*power*; *LAPTOPS*).
- It asks for the screen to lock with Super+L, and for a text console
  with Ctrl+Alt+F1 to F6. *sessiond* shows the console and gives the screens
  back. Ctrl+Alt+Backspace does not end a screen session, whose person
  signs out instead, and goes to the focused program.
- It asks for an app to be started (*app*), for a global shortcut of one
  that does not run and for *actionsd*, and hears the process of the app's
  runner. It hears the process of each terminal *authd* started
  (*terminal*). For *actionsd* it also asks what the account's managers
  allow AI clients (*ai-actions*), for a manager to allow one
  (*ask-manager*), and for the store and the connection the service is
  started with (*ai-service*). For *desktopd* it asks for a connection to
  *notifyd*(8) (*notifications*).
- If *sessiond* ends, the link hangs up, and the window server goes on
  with what it has. It connects to *sessiond*'s socket
  _/system/live/sessiond/screens_, a second after the hang-up and then ever
  more slowly up to a minute, until *sessiond* is there. It says *up* on
  the connection with one descriptor, its display holder, and that
  connection is the link from then on: the window server says what the
  person set of locking and of the look again, and *sessiond* answers
  with *locked* or *unlocked*, as it does on every link.

*sessiond* tells the window server when the session is locked and
unlocked (*LOCKED*), that the session is to sign out, and what was on in
the accessibility menu of the sign-in.

# WHAT THE PERSON DID, FOR AUTHD

A program of the system that asks *authd*(8) for an administrator's work names
the press that led to it, by the serial of its event. authd asks windowd whether
that is so, over a connection of their own (*authd*(8), *presses*). windowd says
yes for a key or button event that it sent that program in the last second, and
for what the person did there with the screen reader, once for each act. A program
cannot say it for itself, and no protocol offers it.

With the yes goes a number for the window that the act was in. An administrator can
unlock a page of Settings for that window alone, and windowd tells authd as it closes
and as the session locks, which lock the page. The number is 0, which unlocks nothing
and is good for no change of a page, where the window did not lie open to the person:
for a click where another window lay over the pointer, for a key where a window of
another program lay over any part of it, and for what was done before the session
locked. It is 0 also for a press that comes as soon after one on another program's
window as the second of a double click does (_double_click_ms_), and for one where
another program's window lay that short a time before: it may have gone away under
the pointer, and the person meant the press for it.
When windowd cannot tell authd so, it ends the connection, and authd locks every
page of the session.

# LOCKED

While *sessiond* says that the session is locked, every window is told
that it is suspended (the *suspended* state of xdg_toplevel, from version
6 of the protocol; a program of an earlier version is configured as it
was), and the window server configures it. A window that opens meanwhile
is suspended from its first configure on. A program may stop drawing a
window that is suspended. The windows stay as they are, and nothing is
drawn over them: *sessiond* has the screens. No notification shows
either: those that show wait again, those that come wait, and when the
session is unlocked the windows are told that they are not suspended and
the notifications show in the order they came.

# SIGN-OUT

When *sessiond* says that the session is to sign out, windowd tells the
programs and waits for them to close their windows, as far as the
person may still say no.

Each program that has a *dukovo_session_v1* object (*THE SESSION OBJECT*)
is sent *signing_out* with a serial of this sign-out. Each toplevel of a
program that has none is sent xdg-shell's *close*. A program closes its
windows and says *unsaved* for each that holds the sign-out, then *done*.
windowd waits until every session object has said *done* and no toplevel
is open but those that hold the sign-out and the others of their
programs, which may stay open until the person chose, and for at most 5
seconds. Then, if no toplevel is open, it says *sign-out ready* to
*sessiond*, which ends the session.

Otherwise windowd shows the *sign-out sheet* over the desktop, its own
panel as the list of windows is, and it has the keys and the pointer
while it shows. It says *These windows have unsaved work*, then a row for
each window that holds the sign-out and each toplevel still open of a
program that holds it with no window, with the name of its program, the
window's title and *Show*, then *Sign out anyway* and *Cancel*. Cancel
has the keys first, and Esc is Cancel. A press beside the sheet does
nothing. The screen reader reads it as it reads the window menu.

- *Show* ends the sign-out, tells each session object *sign_out_canceled*
  and *sessiond* *sign-out canceled*, and brings that window to the front
  with the keyboard so that the person can save its work.
- *Cancel* does the same without a window. A program that has closed its
  windows by then is not started again.
- *Sign out anyway* says *sign-out ready*.

The sheet goes with any of them, and when *sessiond* says the session is
locked: it would show a locked person's windows to whoever stands there.
A *sign-out* that arrives while another runs begins again with a new
serial, and what a program says of an old serial is ignored.

A sign-out that nothing may hold (*sign-out forced*, from *session end*
or a shutdown) is told to the programs with *forced* set, and no sheet
shows. windowd says *sign-out ready* once every session object has said
*done* and no toplevel of a program without one is open, or after 5
seconds whatever is open.

# THE SESSION OBJECT

A program that binds *dukovo_session_manager_v1* at version 2 makes a
session object, *dukovo_session_v1*, with *get_session*, as many as it
likes (*PROTOCOLS*, *dukovo-session-v1.xml*). Through it a program hears
and asks:

- *state* says whether the session is locked and whether this desktop is
  in front on the screens, when the object is made and on each change.
  Its *front* is 0 while *sessiond*'s own screens, another person's
  session or a text console show. A desktop that *desktop*(1) started is
  never locked, and its front is the console's.
- *signing_out*, *unsaved*, *done* and *sign_out_canceled* are the
  sign-out above.
- *updated* says that a newer version of the program's app is installed.
  It is sent to the programs of that app.
- *verify_person* asks to confirm that the person is at the screens, by
  their password, which the program never sees (section 4.9 of the
  design). windowd answers *verified* with *unavailable* at once, and a
  reason in a sentence, unless the surface is a toplevel of the program,
  that toplevel has the keyboard, and a real key or pointer button press
  was given to the program within the last 2 seconds. What counts is
  windowd's own record, made where it gives a press from a keyboard or a
  pointer to a program; nothing a program sends, and no input a program
  makes, counts. A program whose last request the person canceled is
  answered *canceled* at once for 10 seconds. A reason of more than 200
  bytes is cut, and its control characters are shown as spaces; one that
  is not UTF-8 text is the *bad_reason* error. A yes may be kept for at
  most 300 seconds. windowd passes *sessiond* the program's name from its
  own record, the file name of its process, never text the program chose,
  and the bundle's ID if it is an app's. A session with no *sessiond* (a
  desktop that *desktop*(1) started, or one whose link is gone) answers
  *unavailable*.

# THE SIGN-IN'S ACCESSIBILITY MENU

What was on in the accessibility menu of the sign-in is on in the
session. The screen reader reads on by itself (*SCREEN READER*). Of the
other four *sessiond* says it in lines, *access* AID *on* or *off*,
once the window server is up, and only the window server that starts with
the session hears them, not one that is started again after a fault. For
each aid that is on:

*sticky-keys*
	Sticky keys are on (*keyboard.sticky_keys*).

*magnifier*
	The magnifier is on (*magnifier.on*).

*high-contrast*
	The high contrast scheme is the scheme (*look.theme*).

*larger-text*
	The larger text size is the size (*look.size*).

A setting the person's own file, _~/.config/windowd.json_, has is theirs
and stays, whatever the sign-in had: the aid is only turned on where that
file does not set the key. An aid that was off changes nothing.

# SERVICES THAT GO AWAY

The window server waits for no service (ADR 0849):

- When its connection to consoled ends, it keeps the screens and
  the keys. It then asks consoled to stand in its console again, on
  _/system/live/consoled/stands_, with a descriptor of its holder
  that consoled may read and pass on. From consoled's *stands* on,
  Ctrl+Alt+F1 to F12 work as before, and windowd logs *consoled lets
  it stand in console N again*. At *refused* it asks no more.
- When inputd's connection ends, it reads the devices it has until
  inputd answers again, then lets those go and reads the ones inputd
  hands it anew, and logs *inputd is back*. inputd is given a
  descriptor that names the holder and can do nothing else.
- When notifyd's connection ends, no notification shows until it is
  there again. desktopd, which has a connection of its own, asks for
  another.

consoled and inputd are asked a second after they went, and after
each try that fails twice as long after as the time before, up to a
minute; notifyd from a tenth of a second on, likewise. A desktop on
which nothing changes is woken for nothing else.

# SIGNALS

Sent to *desktop*, which passes the first two on to its window server,
or to the window server itself:

*SIGUSR1*
	windowd reads its settings again (*windowd.json*(5)), and the theme
	they name (*LOOKS*). It does so by itself when a settings file
	changes, so the signal is for a theme or a set of pointers that did.

*SIGUSR2*
	The window server ends so that another is started in its place
	(*THE WINDOW SERVER'S START*).

*SIGTERM*, *SIGHUP*, *SIGINT*
	End the desktop (*desktop*(1), *EXIT STATUS*).

# FILES

_/system/live/authd/screens/_*N*_/wayland-0_, _wayland-0.apps_
	The sockets of a screen session, which *authd*(8) binds, as the
	next two are in a desktop that *desktop* starts. The folder is root's.
	The first is the person's and the second root's, mode 0600 (*A SCREEN
	SESSION*).

_/system/live/authd/screens/_*N*_/actions-0_
	The socket AI clients connect to, bound and kept the same way (*AI
	CLIENTS*).

_/system/commands/actionsd_
	The service of the person's AI clients, which windowd starts (*AI
	CLIENTS*).

_/system/commands/desktopd_
	The desktop's shell, which windowd starts (*THE DESKTOP'S SHELL*).

_/system/resources/launchers/_
	The system's own launchers (*launchers*(5)), by which windowd knows
	what desktopd may have started.

_$XDG_RUNTIME_DIR/wayland-N_
	The socket programs connect to, in a folder that is the person's
	alone (*desktop*(1), *ENVIRONMENT*). Whoever can open the folder can
	draw windows and read the keys typed into them.

_$XDG_RUNTIME_DIR/wayland-N.apps_
	The socket the runners of bundles' programs bring their apps'
	sockets to (*APPS' SOCKETS*).

_/system/live/consoled/display_
	Where windowd asks for the screens (*consoled*(8)).

_/system/live/consoled/stands_
	Where windowd asks to stand in its console again, under a consoled
	that was started again.

_/system/live/inputd/devices_
	Where windowd asks for the keyboards and pointers (*inputd*(8)).

_/system/live/notify/socket_
	Where windowd follows the notifications (*notifyd*(8)).

_/system/commands/desktop-reader_
	The desktop's screen reader, which windowd starts (*SCREEN
	READER*).

_/system/settings/keyboard_
	The layout of the keyboard.

_/system/settings/windowd.json_, _~/.config/windowd.json_
	The desktop's settings, the system's and the person's own
	(*windowd.json*(5)).

_/system/settings/desktop.json_, _~/.config/desktop.json_
	Of the taskbar's settings only which windows *Alt+Tab* goes through
	(*desktop.json*(5), *switcher*).

_~/.config/windowd/themes/_, _/system/resources/themes/_
	The person's themes and the system's (*windowd-theme*(5)). The
	built-in theme's file is among the system's, to read.

_~/.config/windowd/pointers/_, _/system/resources/pointers/_
	The person's sets of pointers and the system's
	(*windowd-pointers*(5)). The built-in set's folder is among the
	system's, to look at.

_/system/resources/fonts/_
	The fonts of the desktop's words.

_/applications/.fonts/_
	Links to the fonts that bundles bring, for the scripts that the
	fonts above do not write.

_~/.config/windowd-session.json_
	Where the named windows were, and what a window server that is
	started again puts back (*WINDOWS' PLACES*). The file is windowd's
	to write and the person's alone to read; taking it away has every
	window placed as new.

_~/.local/state/windowd/screens.json_
	What the person's file had of the screens before a change of them that
	is tried (*windowd.json*(5), *SCREENS*), while that is so, and until
	that file has it again. A window server that starts and finds the note
	puts the screens back first. The folder is windowd's to write and the
	person's alone to read, and an app in a sandbox does not change it
	(*bundle*(1), *files.home*).

_~/.local/state/windowd/fonts-tried_
	There while windowd draws words with the fonts of installed bundles.
	When it was not removed twice in a row, windowd draws with the
	image's fonts alone and says so in the log, until bundles of fonts are
	installed or removed, or the file is.

_/system/resources/xkb_
	The XKB layouts, of xkeyboard-config.

_~/pictures/screenshots/_
	Where the pictures of the screen are saved, unless the person's
	settings name another folder (*PICTURES OF THE SCREEN*).

# SEE ALSO

*desktop*(1), *windowd.json*(5), *windowd-theme*(5), *windowd-pointers*(5),
*bundle*(1), *elevate*(8), *desktopd*(8), *desktop.json*(5),
*launchers*(5), *desktop-reader*(8), *dukovo-accessibility*(7),
*dukovo-look*(7), *dukovo-frame-clock*(7), *dukovo-global-shortcuts*(7),
*dukovo-launchers*(7), *dukovo-permissions*(7), *dukovo-terminal-pane*(7),
*bundled*(8), *consoled*(8), *authd*(8), *inputd*(8),
*notifyd*(8), *keymap*(1), *reader*(1),
*radix-display*(2), *radix-input*(2)
