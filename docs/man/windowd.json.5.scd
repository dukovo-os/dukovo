windowd.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

windowd.json - how the desktop's screens, title bars, looks, pointer, keys and notifications are set

# SYNOPSIS

_/system/settings/windowd.json_

_~/.config/windowd.json_

# DESCRIPTION

The desktop (*desktop*(1), *windowd*(1)) reads these two files when it
starts: the system's, for everyone who uses the machine, and then the
person's own, which is laid over it key by key (ADR 0722). A key the
person's file does not have keeps what the system's says, and a key
neither has is as built. Neither file has to be there. What a file holds
while the desktop runs holds from the moment it is written (*CHANGING THE
SETTINGS*).

Each is one JSON object of eighteen groups and two keys of their own
(*PICTURES OF THE SCREEN*), in the person's own file with a command (*AT
SIGN-IN*) and in the system's with a list of what it *fixed* (*KEYS THE
SYSTEM FIXES*). It is JSON alone, which has no comments:

```
{
  "screens": {
    "DEL U2720Q": {"scale": 1.5},
    "virtio0/1": {"mode": "1920x1080@60", "turn": 90}
  },
  "layouts": [
    {"screens": {"DEL U2720Q": [0, 0], "virtio0/1": [2560, 0]}}
  ],
  "title_bars": {
    "apps": "decide",
    "full": ["org.example.editor"],
    "shared": []
  },
  "look": {
    "name": "dukovo",
    "theme": "dark",
    "color": "twilight",
    "intensity": 42,
    "frame": "basic",
    "size": "normal",
    "motion": "full"
  },
  "pointer": {
    "speed": 0,
    "main_button": "left",
    "double_click_ms": 500,
    "set": "dukovo",
    "size": 32,
    "color": "white",
    "middle_click_paste": false
  },
  "touchpad": {
    "enabled": "on",
    "speed": 0,
    "tap": true,
    "three_finger_tap": "middle",
    "tap_drag_lock": false,
    "click": "both",
    "scroll_speed": 0,
    "natural_scroll": false,
    "palm": "normal",
    "gestures": true
  },
  "trackpoint": {
    "speed": 0,
    "middle_scroll": true
  },
  "windows": {
    "snap_bar": true,
    "shake": false
  },
  "previews": {
    "hidden": {"org.example.bank": true}
  },
  "capture": {
    "kept_out": {"org.example.mail": true}
  },
  "keyboard": {
    "repeat_delay_ms": 250,
    "repeat_rate": 30,
    "mouse_keys": false,
    "mouse_keys_speed": 600,
    "mouse_keys_ramp_ms": 1500
  },
  "notifications": {
    "position": "top-right",
    "timeout_seconds": 5
  },
  "reader": {
    "mark": true
  },
  "colors": {
    "filter": "none",
    "strength": 100,
    "on": true
  },
  "magnifier": {
    "on": false,
    "percent": 200,
    "step": 100,
    "shape": "screen",
    "lens": [480, 300],
    "follow": ["pointer", "focus", "caret", "reader"],
    "pointer": "edge",
    "smooth": true
  },
  "session": {
    "lock_after": 300,
    "lock_on_lid": true,
    "shell": true
  }
}
```

The example names every key of the last thirteen groups with the value
it has as built, but for the one application in *full*, the one in *hidden* and for the
three keys of *keyboard* that follow the consoles' settings unless
they are written (*KEYBOARD*). As built no screen has an entry and
there is no layout. *region* is left out, as its keys follow the time zone
until they are written (*TIME AND DATES*).

# SCREENS

*screens* has an entry for a screen, by one of two keys: the screen's
name, as programs are told it and as the display layer has it
(_virtio0/1_: the card and the number of its plug), or its monitor's
maker and model as the monitor says them (_DEL U2720Q_). A setting by
the monitor follows it to whatever plug it is in. A screen with both
entries has the one by its name laid over the one by its monitor, key
by key (ADR 0725).

*screens.*_key_*.mode*
	The mode the screen runs in: its width and height in pixels, as
	*"1920x1080"*, with the frames a second after an *@* if the monitor
	has that size at several, as *"1920x1080@60"*. Without it, or if the
	monitor has no such mode, the one the monitor prefers.

*screens.*_key_*.scale*
	How many of the screen's pixels a point of the desktop is across,
	from 1 to 4 in quarters: at 2 everything is twice as wide and as
	high. 1 as built. The frames, the lists, the notices and the
	pointer are drawn for the scale, with lines of whole pixels at
	every one (*windowd*(1), *SCREENS AND FRAMES*); a program that
	draws for the scale it is told is as sharp. *Ctrl+Alt+Plus* and
	*Ctrl+Alt+Minus* change the scale of the screen the pointer is on
	and write this key (*desktop*(1), *LARGER*): into the entry by the
	monitor, or into the one by the screen's name if that sets a scale
	already or the monitor says no maker and model. If a layout of
	*layouts* is in use, they write it as well, with the screens moved to
	each other's edges at the new size.

*screens.*_key_*.turn*
	How far the picture is turned, clockwise, for a monitor that stands
	turned: 0, 90, 180 or 270 degrees. 0 as built.

*screens.*_key_*.use*
	*false* leaves the screen dark, with no desktop on it. If that
	leaves no screen at all, the desktop shows on every one.

A change of a screen's *mode*, *use* or *turn* that a file comes to hold
while the desktop runs is tried: a card on every screen asks whether to
keep it, and after 15 seconds without *Keep them*, or 45 with *look.time* at
*longer*, the screens go back.
*Put them back* and *Esc* do that at once. What goes back is *screens* and
*layouts*, on the screens and in the person's file, and no other key. A
further change while the card shows starts that time again, and what
goes back is what was before the first. A change of a *scale*, of
*layouts* or of the main screen is not tried, nor is what the files hold
when the desktop starts. *Ctrl+Alt+Shift+R* puts the screens back as they
were before the last change of *screens* or *layouts* at any time in the
session. With nothing to put back, as at a start with a screen that the
files leave dark, or after one that was undone by hand while its card
showed, it has each screen that is plugged in as with nothing set of it,
and takes what the person's file sets of those screens out of the file.

A desktop that ends while the card shows, as when the computer loses its
power, starts with the screens put back: until the card is answered, what
goes back is kept in _~/.local/state/windowd/screens.json_, which an app in a
sandbox does not write (ADR 1219). Where the person's file cannot be written,
as on a full disk, the screens go back all the same, at the end of a trial as
at such a start. What the file has of them is then not laid until it has
something else, and the next start tries to write it again.

The desktop does not write the system's file. A change that came from
there goes back on the screens alone, which the desktop says on its
standard error with the file's name, and it is not tried again while the
files hold the same screens. When the desktop next starts, it shows them
as the files have them.

*layouts* is a list of layouts, each for one set of screens: an object
whose *screens* has, for each screen by one of its keys, the column
and the row of the desktop its top left corner is at. The layout whose
keys are exactly the screens in use places them. A screen's area is
its mode's size, turned, divided by its scale: a monitor of 3840 by
2160 at scale 1.5 takes 2560 by 1440 of the desktop. For a set with no
layout the screens are side by side in the display layer's order,
their tops level.

A layout has to leave the desktop in one piece: one in which two
screens overlap, or a screen touches no other, is not used and is
said (*MISTAKES*).

An entry of the person's file is laid over the system's for the same
key, key by key. A layout of the person's file takes the place of the
system's for the same set of screens.

# TITLE BARS

The desktop draws the title bar of every window. An application may ask
to draw a part of the bar itself, between the window's icon and its
buttons, as a browser does for its tabs; these keys say which
applications may. An application is named by the id it gives its
windows, as _org.dukovo.terminal_.

*title_bars.apps*
	What holds for an application with no entry of its own: *"decide"*,
	the application draws a part of the bar if it asks to, or *"full"*,
	every window has the desktop's whole bar whatever its application
	asks. *"decide"* as built.

*title_bars.full*
	A list of applications whose windows have the desktop's whole bar
	whatever they ask.

*title_bars.shared*
	A list of applications that decide, whatever *title_bars.apps*
	says.

An application in a list of the person's file has that entry whichever
list the system's file has it in. One that is in both lists of one file
has the full bar.

The desktop writes these two lists itself. The menu of a window whose
application asks for a part of the bar (*Alt+Space*, or the right
button on the title bar) has the line *Full title bar for this app*.
Choosing it puts the application in *title_bars.full* of the person's
file and takes it out of *title_bars.shared*; choosing it again does
the reverse. Everything else in the file stays as it was written, in its
order and with its white space.

# WINDOWS

*windows.snap_bar*
	Whether a window dragged to the top of a screen brings down the snap
	bar with the layouts to snap into (*desktop*(1), *SNAPPING*): *true*
	or *false*. *true* as built.

*windows.picker*
	Whether the pointer resting on a window's maximize button opens the
	layouts to snap into: *true* or *false*. The keys open them all the
	same. *true* as built.

*windows.assist*
	Whether the free parts of a layout show the other windows once one is
	snapped, to fill them with a press: *true* or *false*. *true* as built.

*windows.groups*
	Whether windows that are snapped side by side are a group, which shows
	and hides as one: *true* or *false*. *true* as built.

*windows.shake*
	Whether a window that is dragged by its title bar and shaken from
	side to side minimizes the other windows that show on its screen,
	and brings them back when it is shaken again: *true* or *false*. A
	shake is three changes of direction within 600 milliseconds, each
	after at least 40 points one way. *false* as built.

*windows.corner*
	What the pointer does that is pushed into the top left corner of a
	screen, or the top right one where the desktop's language is written
	from the right: *"off"* for nothing, *"spread"* to see every window side
	by side, *"overview"* to see every desktop, or *"desktop"* to clear the
	desktop and bring the windows back. *"off"* as built.

*windows.desktops_together*
	Whether every screen goes to its desktop of the same place in the row
	when one of them does: *true* or *false*. *false* as built.

*windows.keep_desktops*
	Whether the desktops of each screen, and the windows' places on them,
	are kept when you sign out: *true* or *false*. *true* as built. With
	*false* each screen has one desktop too after the window server was
	started again while you were signed in.

# PREVIEWS

*previews.hidden*
	The applications whose windows show no contents in the pictures of
	windows, as the taskbar's and those of the list of windows: an object
	with an application ID, or an app's bundle ID, for each, and *true* to
	hide its windows or *false* to show them. *false* in the person's
	file overrules *true* in the system's. As built there is none. A
	program that hides its window itself is hidden whatever is said
	here.

The desktop writes the person's entries itself, when *Hide contents in
previews* is chosen in the window's menu (*windowd*(1), *THE WINDOW'S
MENU*).

# CAPTURE

*capture.kept_out*
	The applications whose windows are in nothing that an app records or
	shares (*windowd*(1), *PICTURES OF THE SCREEN*): an object as
	*previews.hidden* is, with *true* to keep an application's windows out
	and *false* to show them. As built there is none. A window that hides
	its contents in previews is kept out whatever is said here.

The desktop writes the person's entries itself, when *Keep out of
recordings and sharing* is chosen in the window's menu.

# LOOK

How the desktop draws what is its own: the frames of the windows, the
menus and lists, the notifications and the tips (*windowd*(1),
*LOOKS*).

*look.name*
	The theme, by its name: small letters, digits and hyphens. The
	theme *"dukovo"* is built in. For any name the desktop looks for
	_~/.config/windowd/themes/NAME.toml_, then
	_/system/resources/themes/NAME.toml_, and lays the first it finds
	over the built-in theme key by key (*windowd-theme*(5)). A name
	with no file is said, and the theme is the built-in one. *"dukovo"*
	as built.

*look.theme*
	The theme's scheme: *"dark"*, light words on dark frames;
	*"light"*, dark words on pale frames; or *"high-contrast"*, black
	and white with one accent, for a person who sees little contrast.
	*"by-time"* is the light one in the hours below and the dark one in
	the others. Every program is told the scheme that holds, never
	*"by-time"*. *"dark"* as built.

*look.light_from*, *look.dark_from*
	When the theme *"by-time"* becomes the light one and when it becomes
	the dark one, each as *"HH:MM"* on the 24-hour clock in the system's
	time zone, as the hours of the tint are (*TINT*). *"07:00"* and
	*"19:00"* as built. The dark one may be the first of the day: with
	*"22:00"* and *"06:00"* it is light through the night. With the same
	time in both the theme is always the dark one, which is said to be
	wrong. Under another *look.theme* they are kept and not used.

*look.color*
	The window color, which the frames are turned to: one of the
	theme's names, or any color as *"#RRGGBB"*. The built-in theme
	names *"sky"*, *"twilight"*, *"steel"*, *"lagoon"*, *"fern"*,
	*"duke"*, *"orchid"* and *"graphite"*. A name the theme does not
	have is said with the names it has. Without the key the color is
	the one the theme was designed in, *"twilight"* for the built-in
	theme.

*look.intensity*
	How strong the window color is in a frame, a whole number from 15
	to 85. Without the key it is the one the theme was designed at, 42
	for the built-in theme.

*look.frame*
	How the frame of an ordinary window is drawn: *"basic"*, a fill
	that covers what is under it, or *"glass"*, a tint through which
	the desktop and the windows behind show blurred (*windowd*(1),
	*LOOKS*). The menus, the lists, the notifications and the tips are
	solid in both. *"basic"* as built.

*look.size*
	How large the desktop draws what is its own: *"normal"*,
	*"larger"*, a third larger, or *"largest"*, two thirds larger (ADR
	0888). Every length and every text of the theme grows by as much,
	to a whole point: a title bar of 36 points is 48 or 60 high, and
	its title of 15 is 20 or 25. What a program draws in its window
	stays as large; a screen's scale makes that larger too
	(*screens.*_key_*.scale*). *"normal"* as built.

*look.motion*
	*"full"*, windows are seen to go where they go when the desk is
	cleared, another desktop comes, or a view of the desktop shows them
	elsewhere, and a button's fill fades in and out under the pointer. Or
	*"reduced"*, every window is in its place at once, how the screen was
	fades out over that within 100 milliseconds, and the fill changes at
	once. *"full"* as built.

*look.time*
	How long what goes away by itself stays, such as a message that
	closes itself: *usual*, the default, or *longer*, three times as
	long. Notifications, cards that ask, the levels of the volume and
	the screen, the numbers of the windows, the small picture of the
	screen, the trial of a screen's change and apps of *dukui*(7) follow it.

*look.cursor*
	How Left and Right move the text cursor where text reads in both
	directions: *visual*, the default, the way the arrow points, or
	*logical*, through the text's order.

*look.transparency*
	*"full"*, or *"reduced"*, which has the desktop draw its frames
	basic and tells every program not to let what is behind it show
	through (*dukovo-look*(7)). *"full"* as built.

*look.style*
	The desktop's style: *"horizon"*, *"zenith"*, *"quadrant"* or
	*"meridian"*. It is told to every program with the rest of the look.
	*"horizon"* as built.

The high contrast scheme takes no window color and has no glass:
*look.color*, *look.intensity* and *look.frame* are kept and not used
while it is chosen. Whatever
the color, a title is kept readable on its bar: a frame in a very
light or a very dark color is drawn a little darker or lighter than
written. The frame of a program that runs as an administrator keeps
its own color, and changes to another of its own when the window
color is near it. Nothing shows through it, whatever *look.frame* is.

A change of look holds from the next frame for everything that
shows, the open windows too.

# LANGUAGE AND UNITS

What windowd tells every program of the person's language, formats and
units (*dukovo-look*(7)).

*locale.languages*
	A list of BCP 47 tags, the person's first. Without the key the
	list is made from the sign-in's *LANGUAGE*, *LC_ALL*,
	*LC_MESSAGES* and *LANG*, where *C* and *POSIX* mean *"en-US"*.
	*["en-US"]* as built.

*locale.formats*
	The BCP 47 tag whose dates, times and numbers the person has, if
	*region.formats* does not say (*TIME AND DATES*). Without either it
	is made from the sign-in's *LC_ALL*, *LC_TIME*, *LC_NUMERIC* and
	*LANG* in the same way, where *C* and *POSIX* name none.

*locale.measurement*
	*"metric"*, *"us"* or *"uk"*. *"metric"* as built.

*locale.temperature*
	*"celsius"* or *"fahrenheit"*. *"celsius"* as built.

*locale.apps*
	An object from an app's ID to the language the person chose for it.
	That language is the first one the app is told.

# TIME AND DATES

How the person writes a time and a date, which every program is told
(*dukovo-look*(7)) and every DukUI app follows, a sandboxed one too. Until
the person chooses they have the habits of a country (ADR 1212): that of
the locale *region.formats*, *locale.formats* or the sign-in names, or else
that of the computer's time zone (*timedatectl*(1)), as the time zone
database's _zone1970.tab_ names it. A computer on UTC is in no country and
has the formats of ISO 8601: 21:41, the week from Monday, and 2026-12-09.

*region.formats*
	The locale whose formats the person has, as a BCP 47 tag such as
	*"en-US"*: its words, its signs and the order of its dates. Without
	the key, and with none from *locale.formats* or the sign-in, it is the
	person's first language in the country of the time zone, as *en-DE*.

*region.hours*
	*"12"* for a clock with AM and PM, or *"24"*.

*region.date*
	The order of a date in digits: *"month-first"* (12/9/2026),
	*"day-first"* (9/12/2026) or *"year-first"* (2026-12-09). A date with
	the month's name is in the order of its language.

*region.first_day*
	The day a week begins on: *"monday"* and so on to *"sunday"*.

```
"region": {
  "formats": "en-US",
  "hours": "24",
  "date": "year-first",
  "first_day": "monday"
}
```

A time zone that spans countries has the one of its largest city:
_Europe/Berlin_ is Germany's, _Europe/Stockholm_, a name of the same zone,
Sweden's. When the computer's time zone changes, the desktop says so and
the formats follow at once.

# POINTER

*pointer.speed*
	How fast the pointer moves, from -1 to 1: every motion of a mouse is
	2 to this power times as far as built, so half as far at -1 and
	twice as far at 1. 0 as built. A fraction is allowed, as 0.5.

*pointer.main_button*
	Which button of a mouse is the main one, that chooses and drags:
	*"left"* or *"right"*, for a mouse in the left hand. With *"right"*
	the two are exchanged for the desktop and for every program. The
	buttons and the taps of a touchpad, and the buttons of a pointing
	stick, stay as they are. A button that is held is let go as the one
	it was pressed as. *"left"* as built.

*pointer.double_click_ms*
	The longest time between two presses that are a double click, in
	milliseconds, from 100 to 2000. 500 as built.

*pointer.set*
	The set of pointers, by the name of its folder: small letters,
	digits and hyphens. The desktop looks for
	_~/.config/windowd/pointers/NAME_, then
	_/system/resources/pointers/NAME_, and lays the first it finds
	over the built-in set shape by shape (*windowd-pointers*(5)).
	*"dukovo"* as built, the set that is built in.

*pointer.size*
	How wide and high the pointer is, from 24 to 64. 32 as built. It is
	as many pixels on a screen at scale 1 and as many times more on a
	screen that is magnified, and is drawn for that very size, not
	magnified. A screen whose graphics card has room for a smaller
	pointer only shows the largest that fits.

*pointer.color*
	*"white"*, with a black edge; *"black"*, with a white edge; or
	*"yellow"*, with a black edge, the easiest to find. *"white"* as
	built. What a set's drawings do not mark as the pointer's body
	keeps its own colors.

A program's own picture of the pointer is shown as the program gives
it, whatever these three say.

*pointer.middle_click_paste*
	*true* or *false*: whether a middle click pastes what was
	selected last, through the primary selection (*windowd*(1),
	*PRIMARY SELECTION*). *false* as built. It takes effect when the
	settings are read again, with no restart, and turning it off drops
	the selection that is held.

*pointer.locate*
	*true* or *false*: whether Ctrl pressed and let go alone shows
	where the pointer is, with rings that close in on its tip
	(*desktop*(1), *FINDING THE POINTER*). *false* as built, since a
	tap of Ctrl is common in some programs.

# TOUCHPAD

These keys are for the touchpads of a laptop (*windowd*(1), *TOUCHPADS*).
The numbers a person feels are in millimeters and milliseconds, so every
touchpad feels the same, whatever its resolution.

*touchpad.enabled*
	*"on"*, *"off"*, or *"off-with-mouse"*, which leaves the touchpads
	off while a USB or Bluetooth mouse is plugged in. A pointing stick
	and another pointer of the machine's own are no such mouse. *"on"*
	as built. The touchpad key turns them the other way until a mouse
	comes or goes or a setting changes.

*touchpad.speed*
	How fast the pointer moves under a finger, from -1 to 1: every
	motion is 2 to this power times as far as built. 0 as built. A
	fraction is allowed.

*touchpad.tap*
	*true*, a quick touch is a click; *false*, it is not. *true* as
	built.

*touchpad.three_finger_tap*
	What a tap of three fingers is: *"middle"*, a middle click, or
	*"off"*, nothing. *"middle"* as built. A tap of one finger is a left
	click and of two a right click; four or more are nothing.

*touchpad.tap_drag_lock*
	*true*, a tap and a touch that moves holds the button until the next
	tap; *false*, until the finger lifts. *false* as built.

*touchpad.click*
	What presses a touchpad whose whole surface is a button:
	*"fingers"*, one finger is the left button, two the right and three
	the middle; *"areas"*, the bottom of the surface is the buttons,
	the right two fifths the right and the rest the left; or *"both"*,
	two or more fingers by their number and one by its area. *"both"*
	as built.

*touchpad.scroll_speed*
	How far two fingers scroll, from -1 to 1: 2 to this power times as
	far as built. 0 as built. A fraction is allowed.

*touchpad.natural_scroll*
	*true* turns the direction of scrolling around, so the page
	follows the fingers as on a phone. *false* as built.

*touchpad.palm*
	Which touches are not fingers: *"off"*, only those the touchpad
	calls a palm; *"normal"*, those that land at the edges, while
	typing and as a thumb; or *"strict"*, wider edges and no taps for
	half a second after typing. *"normal"* as built.

*touchpad.gestures*
	*true*, three and four fingers swipe; *false*, they do not. *true*
	as built.

# TRACKPOINT

*trackpoint.speed*
	How fast the pointer moves under a pointing stick, from -1 to 1: 2
	to this power times as far as built. 0 as built.

*trackpoint.middle_scroll*
	*true*, the middle button held while the stick is pushed scrolls;
	*false*, the middle button is only a button. *true* as built.

# KEYBOARD

*keyboard.repeat_delay_ms*
	How long a key is held before it repeats, in milliseconds, from 100
	to 2000. 250 as built.

*keyboard.repeat_rate*
	How many times a second a held key repeats then, from 1 to 100. 30
	as built.

The desktop tells every program these two, and each program repeats the
keys it is given.

For a person who cannot hold two keys at once or press one briefly
(*desktop*(1), *STICKY AND SLOW KEYS*, ADR 0889):

*keyboard.sticky_keys*
	*true* or *false*. With sticky keys Shift, Ctrl, Alt and Super
	pressed and let go alone hold for the next key, and pressed twice
	hold until pressed again. Shift pressed five times turns them on
	and off, and the desktop writes this key into the person's own
	file when it does, leaving every other as it was.

*keyboard.slow_keys*
	*true* or *false*. With slow keys a key counts only once it has
	been held for *keyboard.slow_keys_delay_ms*, so that a key brushed
	on the way to another is none.

*keyboard.slow_keys_delay_ms*
	How long that is, in milliseconds, from 100 to 2000.

Where neither file has one of these three, it is as the consoles'
settings have it: *sticky-keys*, *slow-keys* and *slow-keys-delay* of
*accessibility.toml*(5), which the installer writes from what a person
chose there. Where that file does not say either, sticky keys and slow
keys are off and the delay is 300.

For a person who uses no mouse (*desktop*(1), *MOUSE KEYS*, ADR 0893):

*keyboard.mouse_keys*
	Whether the keys of the number pad move the pointer and press its
	buttons: *true* or *false*. *false* as built. *Alt+Left Shift+Num
	Lock* turns mouse keys on and off, and the desktop writes this key
	into the person's own file when it does.

*keyboard.mouse_keys_speed*
	The speed the pointer reaches while a key of the pad is held, in
	points a second, from 100 to 4000. 600 as built.

*keyboard.mouse_keys_ramp_ms*
	How long the pointer takes to reach that speed from the 20 points
	a second it starts at, in milliseconds, from 0 to 5000. 1500 as
	built. It starts once the key has been held for
	*keyboard.repeat_delay_ms*.

# NOTIFICATIONS

How windowd shows the notifications of *notifyd*(8) while the desktop's
shell does not (*desktop*(1), *NOTIFICATIONS*, ADR 0845). The shell takes
*timeout_seconds* for its banners too, and not *position*. Do not disturb is
notifyd's to keep (*notifications*(1)):

*notifications.position*
	The corner of a screen the banners stack from: *"top-right"*,
	*"top-left"*, *"bottom-right"* or *"bottom-left"*. *"top-right"* as
	built.

*notifications.timeout_seconds*
	How many seconds a notification shows whose sender did not say how
	long, from 1 to 60. 5 as built. A critical one stays until it is
	pressed on, whatever this says.

# SCREEN READER

*reader.mark*
	Whether the desktop draws a mark around the thing its screen
	reader is on, for a person who sees some of the screen
	(*desktop-reader*(8)): *true* or *false*. *true* as built. The
	mark's color is the theme's (*windowd-theme*(5)).

Whether the screen reader runs is not set here: it reads the desktop
while *reader*(1) is on or a braille display is plugged in.

# COLORS

A color filter changes the colors of everything the desktop shows, the
pointer too, for a person who sees them better so (*desktop*(1),
*COLOR FILTERS*, ADR 0887):

*colors.filter*
	The filter: *"none"*, *"inverted"*, *"grayscale"*,
	*"inverted-grayscale"*, or one that moves apart the colors a person
	tells apart poorly: *"red-green"* for weak green (deuteranomaly),
	*"red-green-weak-red"* for weak red (protanomaly), *"blue-yellow"*
	for weak blue (tritanomaly). *"none"* as built.

*colors.strength*
	How much of the filter shows, from 0 to 100: for grayscale how much
	of the color goes, and for the last three how far the colors are
	moved apart. *"inverted"* has no strength. 100 as built.

*colors.on*
	Whether the chosen filter is on: *true* or *false*. *true* as
	built. *Super+Ctrl+C* turns the filter on and off, and the desktop
	writes this key into the person's own file when it does, leaving
	every other as it was. Choosing a filter in *settings*(1) sets it to
	*true*.

# TINT

A tint makes the white of everything the desktop shows warmer, the
pointer too, as the light of a lamp is, for a person whose eyes a
screen at night wakes (ADR 1171). It is applied over the color filter,
which is applied first, and costs no more than the filter does:

*tint.on*
	Whether the tint is on: *true* or *false*. *false* as built.

*tint.warmth*
	How warm the white is, from 0 to 100. 0 is the screen's own white,
	6500 K, and changes nothing; 100 is 2000 K, the light of a candle.
	Between, the warmth is spread evenly over the mired of the white
	(a million over its temperature in kelvin). 50 as built.

*tint.from*, *tint.to*
	The hours the tint shows in, each as *"HH:MM"* on the 24-hour clock
	in the system's time zone, such as *"21:30"* and *"06:00"*. The tint
	shows from the first time, including it, to the second, not
	including it, and the hours may cross midnight. Outside them the
	screens show as they do with the tint off. Set both or neither: one
	without the other is said to be wrong and is ignored, and the tint
	shows all day. With the same time in both the tint never shows, which
	is said too. The desktop works the hours out again at each time they
	begin or end, with the clock's change to and from daylight saving
	time counted in, when the settings are read, when the clock is set or
	the time zone changed, when the computer wakes and when the session
	is unlocked, and it wakes for nothing else.

There is no key that turns the tint on; the Settings page does.

# MAGNIFIER

The magnifier shows a part of a screen larger, for a person who reads
it better so (*desktop*(1), *MAGNIFIER*, ADRs 0886 and 0894):

*magnifier.on*
	Whether the magnifier is on: *true* or *false*. *false* as built.
	*Super+Plus* turns it on and *Super+Esc* off, and the desktop
	writes this key into the person's own file when they do, leaving
	every other as it was.

*magnifier.percent*
	How large it shows the screen, in percent: a whole number from 100
	to 1600. At 100 the screen shows as it is. 200 as built. The keys
	that step it write this key too.

*magnifier.step*
	By how many percent *Super+Plus*, *Super+Minus* and Super with the
	wheel change it: 25, 50 or 100. 100 as built.

*magnifier.shape*
	*"screen"*, and the screen the pointer is on shows a part of itself
	over all of it; or *"lens"*, and a box around the pointer shows
	what is under it larger while the rest of the screen stays as it
	is. *"screen"* as built. *Super+Ctrl+M* changes it while the
	magnifier is on, and the desktop writes this key when it does.

*magnifier.lens*
	The lens's width and height in points, as a list of two whole
	numbers, 160 by 100 at the least. A screen smaller than that shows
	a lens of its own size. *[480, 300]* as built.

*magnifier.follow*
	What the whole screen's view goes to, as a list of any of
	*"pointer"*, *"focus"* (the thing with the keyboard), *"caret"*
	(the text cursor) and *"reader"* (what the screen reader is on).
	All four as built. The lens follows the pointer whatever this
	says.

*magnifier.pointer*
	How the whole screen's view follows the pointer: *"edge"*, and it
	moves when the pointer comes within an eighth of it of its edge; or
	*"centered"*, and the pointer stays in its middle. *"edge"* as
	built.

*magnifier.smooth*
	Whether what is enlarged is smoothed: *true* or *false*. With
	*false*, a magnification that is a whole number of the screen's
	pixels shows each pixel as a square. *true* as built.

# SESSION

The first two are for a graphical session that *authd*(8) opens at the
sign-in screen (*windowd*(1), *A SCREEN SESSION*, ADR 1120). The window
server tells *sessiond* them when it is up and when they change; a desktop
that *desktop*(1) starts does not use them.

*session.lock_after*
	How long the person may leave the screen without a key, a button or
	a touch before the session locks, in seconds, from 0 to 86400. *0*
	never. 300 as built, five minutes.

*session.lock_on_lid*
	Whether the session locks when the lid closes and whenever the
	machine goes to sleep: *true* or *false*. *true* as built.

*session.shell*
	Whether the desktop has its shell, the program that shows the
	taskbar, the Super menu and the wallpaper (*desktop.json*(5)): *true*
	or *false*. *true* as built.

A value that is not a whole number of seconds from 0 to 86400, or that is
not *true* or *false*, is said as a mistake (*MISTAKES*) and the key is as
it was before it.

# PICTURES OF THE SCREEN

Five keys of the object itself, in no group, say how a picture of the
screen is taken and saved (*windowd*(1), *PICTURES OF THE SCREEN*). The page
*Screen capture* of Settings has them:

```
"picture_folder": "~/pictures/screenshots",
"picture_pointer": false,
"picture_shadow": false,
"picture_stays": false,
"picture_as_last": false
```

*picture_folder*
	The folder a picture is saved in: a path from the root, or one from
	the person's home folder that begins with *~/*. A folder that is
	missing is made, for the person alone. As built it is
	*~/pictures/screenshots*.

*picture_pointer*
	*true* has the pointer in a picture of a screen or a part, as it was
	when the picture was asked for. As built it is *false*.

*picture_shadow*
	*true* has a window's shadow in the picture of that window, on a clear
	ground. As built it is *false*. The bar has both of these too, for one
	picture and those after it.

*picture_stays*
	*true* has the frame around a part stay once it is drawn, with its
	handles, until *Enter* takes it. As built it is *false*: letting go
	takes the part, and *Alt* held then has the frame stay.

*picture_as_last*
	*true* has the bar open with what the last picture that was taken from it
	was of: an area, a window or a screen. As built it is *false*: it opens
	with an area.

# GLOBAL SHORTCUTS

What the person answered when an app proposed a key that works from
anywhere (*windowd*(1), *GLOBAL SHORTCUTS*, *dukovo-global-shortcuts*(7)),
kept for the app's bundle ID. It is not in the example above, as the
desktop writes it when the person answers a card and a person seldom
writes it:

```
"global_shortcuts": {
  "org.example.chat": {"mute": "Ctrl+Alt+M", "quick-note": ""}
}
```

*global_shortcuts.<bundle>.<command>*
	The key the person allowed for the command whose ID the app
	proposed it by, written as modifiers and a key (_Ctrl+Alt+M_), or
	the empty string when the person did not allow a shortcut for it.
	A command with no key here is asked of the person when its app
	proposes it. The key the person chose in place of the proposed one
	is written the same way, and the app is told of it as the answer.
	The page *Shortcuts* of *settings*(1) changes a key here or leaves
	none, and an app that runs is told of that at once. That page and the
	app's own also allow a key that the app's manifest asks for before the
	app ever ran (*manifest.json*(5), *shortcuts*). The key stays here when
	the app is removed, for when it is installed again. An app of another
	maker that has the ID then, signed with another key, does not get it:
	what you say of that one stands under the ID with the number of the
	maker behind it, as _org.example.chat~2_ (*bundled*(8), *FILES*).

A value that is not a string, or that is not a key a shortcut can be
(one chord with Ctrl, Alt or Super), is said as a mistake (*MISTAKES*)
and the command is asked of the person again.

# THE DESKTOP'S KEYS

Other keys for what the desktop does, and keys of the person's own
(*desktop*(1), *KEYS*; ADR 1213). They are not in the example above, as
nothing is changed as built:

```
{
  "keys": {
    "changed": {"clear": "Super+Home", "notices_close": ""},
    "own": [
      {"keys": "Super+F2", "launcher": "terminal"},
      {"keys": "Super+F3", "launcher": "org.example.notes/main", "task": "new"}
    ]
  }
}
```

Keys are written as a global shortcut's are (*dukovo-global-shortcuts*(7)):
*Ctrl*, *Alt*, *Shift* and *Super*, then a letter, a digit or the name of a
key, with *+* between them. They have Ctrl, Alt or Super among them, or are
*Print*, a function key or a media key, so that no key that types is lost.
A digit is the key of its place in the row, whatever the layout types there,
and *`* is the key above Tab.
Delete with Ctrl and Alt is the secure key's, whatever else is held with it.
The page *Shortcuts* of *settings*(1) shows all of these keys and writes both
settings below.

*keys.changed*
	An object from the ID of what a key does to the keys that do it
	instead, or to *""* for none. The IDs are those of the table below.
	The keys it had before are then a program's. A row of nine keys, as
	*app* has, is changed by its first, that of the digit 1. *super_menu*
	can only be turned off. The keys that a person gets out of trouble
	with cannot be changed: *secure*, *console*, *stop_clients*,
	*magnify_off* and *screens_back*.

*keys.own*
	A list of at most 64 keys that open an app: *keys*, which is *""* for
	an entry that has none, the ID of a
	*launcher* (*launchers*(5)), and the ID of one of its tasks, *task*,
	if it is to start that. *desktopd*(8) starts it, as a button of the
	taskbar does. While that does not run the keys do nothing.

*keys.apps*
	Other keys for what an app can do: an object from the app's bundle
	ID to an object from a command's ID to the list of at most four keys
	that reach it, in place of those the app has, or an empty list for
	none. A key is written as *Ctrl+Shift+K*, or as two chords with a
	space between them. The window server passes over, and says in its
	log, a key that the desktop has (the table below with _keys.changed_
	and _keys.own_ laid over it), one with Super alone among Ctrl, Alt
	and Super, and one that types. A command none of whose keys can be
	had keeps the app's. An app is told of its own commands alone
	(*dukovo-look*(7)).

The IDs, with the keys as built; *desktop*(1) says what each does:

```
switch            Alt+Tab
switch_back       Alt+Shift+Tab
switch_app        Alt+`
switch_app_back   Alt+Shift+`
spread            Super+W
spread_app        Super+Shift+W
look_through      Super+Space
close             Alt+F4
window_menu       Alt+Space
layouts           Super+Z
snap_left         Super+Left
snap_right        Super+Right
snap_up           Super+Up
snap_down         Super+Down
screen_before     Super+Shift+Left
screen_after      Super+Shift+Right
clear             Super+D
pane              Ctrl+`
pane_switch       Ctrl+F6
overview          Super+Tab
desktop_new       Super+Ctrl+D
desktop_close     Super+Ctrl+F4
desktop_before    Super+Ctrl+Left
desktop_after     Super+Ctrl+Right
carry_before      Super+Ctrl+Shift+Left
carry_after       Super+Ctrl+Shift+Right
super_menu        Super
search            Super+S
orb_menu          Super+X
run               Super+R
files             Super+E
settings          Super+I
clipboard         Super+V
app               Super+1 to Super+9
new_window        Super+Shift+1 to Super+Shift+9
taskbar           Super+T
area              Super+B
center            Super+N
notices_close     Super+Shift+N
card              Super+A
stop_clients      Super+Shift+Escape
terminal          Ctrl+Alt+T
lock              Super+L
sleep             Sleep
end               Ctrl+Alt+Backspace
secure            Ctrl+Alt+Delete
console           Ctrl+Alt+F1 to Ctrl+Alt+F12
picture_part      Print or Super+Shift+S
picture_window    Alt+Print
picture_screen    Super+Print
magnify           Super++
magnify_less      Super+-
magnify_off       Super+Escape
screens_back      Ctrl+Alt+Shift+R
lens              Super+Ctrl+M
colors            Super+Ctrl+C
larger            Ctrl+Alt++
smaller           Ctrl+Alt+-
mouse_keys        Alt+Shift+NumLock
reader            Super+Ctrl+S
touchpad          Touchpad or Super+Ctrl+F24
brighter          BrightnessUp
darker            BrightnessDown
brightness_next   BrightnessCycle
darkest           BrightnessZero
louder            VolumeUp
quieter           VolumeDown
mute              Mute
```

If two are to have the same keys, the first has them: the keys that cannot be
changed before all others, then the order above, then *keys.own* in its order.
The other has none, which is said as a mistake. An app's global shortcut cannot
have keys that are the desktop's by these two settings, and can have those that
a change freed.

# KEYS THE SYSTEM FIXES

*fixed*
	A list of keys that the person's file does not change, for a machine
	whose administrator decides them, as *["look.theme", "screens"]*. A
	group's name fixes every key of the group. It counts in the system's
	file alone. Such a key in the person's file is said and passed over.
	What a key or a menu of the desktop's turns on for a fixed key holds
	until the person signs out and is not kept. *at_sign_in* cannot be
	fixed: it is the person's file's alone.

# AT SIGN-IN

*at_sign_in*
	The command the person's desktop starts with when they sign in at a
	console, as a list of its words: the program and each of its
	arguments, as *["/users/ada/apps/editor", "notes.txt"]*. Without the
	key, or with an empty list, no desktop is started (ADR 0850).

	In a graphical session (*SESSION*) the desktop is there already, and
	the key is the command that *login --screen* starts in it once the
	session is open (*login*(1)): without the key, the *terminal*; with
	an empty list, nothing.
*desktop --at-sign-in* writes the key and leaves every other as it was
(*desktop*(1), *AT SIGN-IN*). It is read from the person's own file
alone: in the system's file it starts a desktop for nobody, as whether
one starts is each person's to say. A value that is not a list of
words, or whose first word is empty, is said as a mistake and starts
nothing.

# CHANGING THE SETTINGS

The desktop watches both files (ADR 1207). A moment after one is written
or another file takes its place, what it says holds, for the windows that
are open as well: whether an editor wrote it, the Settings program or a
script. A file that is written as it was changes nothing.

A program that changes a key writes the whole file in the folder
_.windowd.json.new_ beside the old one, which the new one then replaces, and
holds a lock on _.windowd.json.lock_ in the same folder while it does, so that
two programs lose nothing of each other's. Everything but the key stays as it
was written. A symbolic link in the file's place stays one, and the file it
leads to is changed.

An app in a sandbox does not write the person's file, with the permission
*files.home* either: it reads the one that was there when the app started
(ADR 1214).

The desktop also reads both files again, and the themes and pointers they
name, when it is sent SIGUSR1:

```
pkill -USR1 desktop
```

# MISTAKES

A mistake never keeps the desktop from starting. A value of the wrong
kind or out of its range, and a key the desktop does not know, are said
on the desktop's standard error, by the file and the key, and the key
keeps what it had from before. A mistake that stays in the file is said
once, not at each change of another key:

```
desktop: /users/ada/.config/windowd.json: `pointer.speed` is 3, not a number from -1 to 1
desktop: /users/ada/.config/windowd.json: `screens.virtio0/1.scale` is 1.1, not a number from 1 to 4 in quarters
desktop: /users/ada/.config/windowd.json: `look.theme` is "dusk", not "dark", "light", "high-contrast" or "by-time"
desktop: /users/ada/.config/windowd.json: `look.frame` is "ice", not "basic" or "glass"
desktop: /users/ada/.config/windowd.json: `look.size` is fixed in /system/settings/windowd.json, and stays as it is there
desktop: /users/ada/.config/windowd.json: `keys.changed.lock` is "Super+D", which `clear` has
```

What is wrong in a theme's file is said the same way, by the file and
the key, and the key keeps what the built-in theme has
(*windowd-theme*(5)).

A mode its screen does not have and a layout that cannot be used are
said when the screens are laid out, and the screen shows in the mode
its monitor prefers, or the screens side by side.

An empty or all blank file is as one that is not there. A file that is
not JSON is said so and is as if it were not there. The desktop does not
write a choice from a window's menu, or what a key of its own turned on
or off, into such a file: it says that the choice is not kept, and the
choice holds until the desktop ends or reads its settings again.

# FILES

_/system/settings/windowd.json_
	The system's settings, an administrator's to write.

_~/.config/windowd.json_
	The person's own. The desktop makes it, and the folder, when the
	person first chooses from a window's menu, turns something on or
	off with a key of the desktop's, or keeps a command with
	*desktop --at-sign-in*.

_/system/settings/localtime_
	The link that names the computer's time zone, which the desktop
	watches too.

_/system/resources/zoneinfo/zone1970.tab_, _zone.tab_
	The countries of the time zones.

_~/.config/windowd/themes/_, _/system/resources/themes/_
	The person's themes and the system's (*windowd-theme*(5)).

_~/.config/windowd/pointers/_, _/system/resources/pointers/_
	The person's sets of pointers and the system's
	(*windowd-pointers*(5)).

# SEE ALSO

*desktop*(1), *windowd*(1), *desktop.json*(5), *windowd-theme*(5),
*windowd-pointers*(5), *timedatectl*(1),
*notify-send*(1), *reader*(1),
*notifyd*(8), *desktop-reader*(8), *dukovo-look*(7),
*dukovo-global-shortcuts*(7)
