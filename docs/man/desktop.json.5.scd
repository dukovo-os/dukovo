desktop.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

desktop.json - how the desktop's taskbar, Super menu, icons, wallpaper and
desktops are set

# SYNOPSIS

_/system/settings/desktop.json_

_~/.config/desktop.json_

# DESCRIPTION

What the desktop shows around its windows is set in these two files: the
system's, for everyone who uses the machine, and then the person's own,
which is laid over it key by key (ADR 1207). A key the person's file does
not have keeps what the system's says, and a key neither has is as built.
Neither file has to be there. How the windows look, and what helps a person
see and type, is in *windowd.json*(5).

Each is one JSON object, which has no comments:

```
{
  "taskbar": {
    "pinned": ["atlas", "terminal"],
    "hidden_icons": [],
    "date": true,
    "seconds": false
  },
  "main_screen": "DEL U2720Q",
  "super_menu": {
    "pinned": ["atlas", "terminal", "help"],
    "show_pinned": true,
    "show_recent": true,
    "show_all": true,
    "power_button": "shut-down"
  },
  "icons": {
    "show": true,
    "items": [{"launcher": "settings"}, {"launcher": "terminal"}],
    "size": 48,
    "grid": true,
    "arrange": false,
    "sort": "none",
    "one_press": false,
    "screens": "main"
  },
  "wallpaper": {
    "picture": "twilight",
    "fit": "fill",
    "span": false,
    "match_theme": true,
    "screens": {
      "virtio0/1": {"picture": "/users/ada/Pictures/hills.png", "fit": "fit"}
    }
  },
  "center": {
    "tiles": ["do-not-disturb", "night-light", "dark-theme",
              "accessibility", "power-mode", "network"]
  },
  "clock": {
    "week_numbers": false
  },
  "desktops": {
    "DP-1": [{"name": "Work"}, {}, {"name": "Music"}]
  }
}
```

The example has each key with the value it has as built, but for
*main_screen*, *wallpaper.screens* and *desktops*, which have none.

A launcher is named by its ID: the ID of the bundle and the launcher's own,
as _org.dukovo.mosaic/main_, or a word alone for a program of the system, as
_terminal_. A launcher that is not installed is not shown. When an app is
removed, its pins keep their place for 30 days, in case it is installed
again, and *desktopd*(8) then takes them out. A screen is named as in *windowd.json*(5), *SCREENS*: by its
monitor's maker and model, or by its name.

# TASKBAR

*taskbar.pinned*
	The launchers that are always on the taskbar, in their order, 256 at
	the most, each ID of 256 bytes at the most. A launcher written twice
	counts once. *["atlas", "terminal"]* as built.

*taskbar.hidden_icons*
	The signs beside the clock that do not show, 32 at the most:
	*"network"*, *"volume"* and *"battery"*. As built none. A name that is
	none of these is passed over and stays in the list. A chevron before
	the signs shows those that are hidden, and *Choose which icons show...*
	in the menu of each changes the list.

*taskbar.date*, *taskbar.seconds*
	Whether the clock has the date under the time, and the seconds in it:
	each *true* or *false*. As built it has the date and no seconds, which
	have the taskbar drawn once each second. The clock's menu changes both.

*main_screen*
	The screen whose taskbar has the network, volume and battery, and on
	which the desktop's own notice shows, by a name of 128 bytes at the
	most. Without the key, or while that screen is not there, it is the
	largest one.

# SUPER MENU

The menu that the Super button and the Super key open.

*super_menu.pinned*
	The launchers pinned in it, in their order, with the same bounds as
	*taskbar.pinned*. *["atlas", "terminal", "help"]* as built.

*super_menu.show_pinned*, *super_menu.show_recent*, *super_menu.show_all*
	Whether it shows what is pinned, what was used last, and the list
	of all apps: each *true* or *false*. *true* as built.

*super_menu.power_button*
	What the power button in it does: *"shut-down"*, *"restart"*,
	*"sleep"*, *"sign-out"* or *"lock"*. *"shut-down"* as built.

# ICONS

The icons that stand on the desktop, under the windows (*desktop*(1),
*THE DESKTOP*).

*icons.show*
	Whether they show. *true* as built. With *false* the empty desktop
	keeps its menu.

*icons.items*
	The icons, in their order, 512 at the most. Each is an object:

	*launcher*: the ID of what it opens.

	*name*: what it is called in place of the launcher's own name, of 1
	to 128 bytes without control characters. It is left out for the
	launcher's own.

	*at*: _[column, row]_, the cell it stands in, counted from the top
	corner where reading starts, down and then across. Each is from 0 to
	4096, and may lie between cells while *icons.grid* is *false*. An
	icon without it takes the first free cell. On a screen too small for
	its cell it takes a free one there, and keeps its own in the file.

	A launcher's ID alone, as *"terminal"*, is an item too. A launcher
	listed twice counts once. An ID that no launcher has shows nothing
	and stays in the file. The items of an app that is removed are taken
	out as its pins are. *settings* and then *terminal* as built.

*icons.size*
	How large a picture is, in points, from 32 to 96. The cells and the
	names grow with it, and with the text size. *48* as built.

*icons.grid*
	Whether a dropped icon goes to the nearest free cell. *true* as built.

*icons.arrange*
	Whether the icons are kept in the order of the list with no gaps,
	whatever their *at*. *false* as built.

*icons.sort*
	The order that was chosen last: *"none"*, *"name"* or *"kind"*. An
	order is made once, when it is chosen. *"none"* as built.

*icons.one_press*
	Whether one press opens an icon, in place of two. *false* as built.

*icons.screens*
	The screens that show the icons: *"main"*, the main screen alone, or
	*"all"*. *"main"* as built.

# WALLPAPER

*wallpaper.picture*
	The picture behind the windows: the name of one of the system's, of
	at most 64 lowercase letters, digits and *-*, or the whole path of a
	file of the person's, at most 4096 bytes. *"twilight"* as built. A
	picture that cannot be read gives way to *twilight*, and that to a
	plain color. While the theme is *high-contrast* the screens are
	black, whatever is here.

*wallpaper.fit*
	How a picture that has not the screen's shape is laid on it.
	*"fill"* as built.

	*"fill"*: it covers the screen, and what reaches past an edge is cut.

	*"fit"*: the whole of it shows, with the ground beside it.

	*"stretch"*: it is made the screen's shape.

	*"center"*: it is in the middle at its own size.

	*"tile"*: it is repeated at its own size.

*wallpaper.span*
	Whether one picture goes over all the screens together. *false* as
	built.

*wallpaper.match_theme*
	Whether a picture that has a light and a dark side shows the side of
	the theme that shows. *true* as built. Only pictures of the system's
	have two sides.

*wallpaper.screens*
	An object from a screen to what it has of its own: a *picture*, a
	*fit* or both, 64 screens at the most. It has none as built. While
	*wallpaper.span* is *true* it is not looked at.

# QUICK SETTINGS

*center.tiles*
	The tiles of the quick settings that show, in their order:
	*"do-not-disturb"*, *"night-light"*, *"dark-theme"*,
	*"accessibility"*, *"power-mode"* and *"network"*. As built all six.
	A name that is none of these is passed over. A tile that the
	computer cannot have does not show and stays in the list. The
	center's gear and a tile's menu change the list.

# MONTH

*clock.week_numbers*
	Whether the month says the number of each week: *true* or *false*.
	*false* as built. Where the week begins on Monday the numbers are
	those of ISO 8601, and else the week with the first of January is
	week 1. The month's menu changes it.

# DESKTOPS

*desktops*
	An object from the name of a screen, as _DP-1_, to the list of its
	desktops in the order of their row, 16 at the most and 64 screens at the
	most. Each is an object, whose *name* is what the desktop is called, at
	most 64 bytes without control characters; a desktop without one is
	called by its number. At a sign-in the screen has at least as many
	desktops as its list has. It has none as built. The person's list of a
	screen takes the place of the system's. *desktopd*(8) writes it as
	desktops are named, moved and closed, and leaves out the unnamed ones at
	the end of a row.

# KEYS THE SYSTEM FIXES

*fixed*
	A list of keys that the person's file does not change, for a machine
	whose administrator decides them, as
	*["wallpaper.picture", "taskbar.pinned"]*. It counts in the
	system's file alone. Such a key in the person's file is said and
	passed over, and the desktop offers no change of it.

# CHANGING THE SETTINGS

*desktopd*(8) follows both files while it runs, and writes to the person's
what the person does in the menus, by dragging and by typing: the pins, what
the Super menu shows, the icons, and the names and the order of the desktops.
Each change writes one key. In the lists of the icons and of a screen's
desktops, an entry with a mistake and a key within an entry that it does
not know stay as they are.

Names of desktops that another writes into the file are taken by the
desktops in the same places of the row. When the names cannot be written,
*desktopd*(8) says so in the system log and tries again once they or the
files change.

A program that changes a key writes the whole file beside the old one, which
the new one then replaces, under a lock on _.desktop.json.lock_ in the same
folder, as *windowd.json*(5) is changed. Everything but the key stays as it
was written, a key that no program of this version knows among it.

# MISTAKES

A value of the wrong kind, a key the desktop does not know and a key the
system fixes are each said by the file and the key, and the key keeps what it
had from before:

```
/users/ada/.config/desktop.json: `wallpaper.fit` is "zoom", not "fill", "fit", "stretch", "center" or "tile"
/users/ada/.config/desktop.json: `taskbar.edge` is not a setting the desktop knows
/users/ada/.config/desktop.json: `wallpaper.picture` is fixed in /system/settings/desktop.json, and stays as it is there
```

A launcher or a screen of a list that is written wrongly is left out, and the
others stay. A file that is not JSON is said so and is as if it were not
there, and no program writes into it.

# FILES

_/system/settings/desktop.json_
	The system's settings, an administrator's to write.

_~/.config/desktop.json_
	The person's own.

# SEE ALSO

*desktop*(1), *desktopd*(8), *launchers*(5), *windowd*(1),
*windowd.json*(5), *windowd-theme*(5)
