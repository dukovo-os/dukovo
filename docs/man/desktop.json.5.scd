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
    "edge": "bottom",
    "size": 40,
    "transparency": 25,
    "locked": true,
    "hide": false,
    "labels": "never",
    "screens": "all",
    "windows": "this-screen",
    "date": true,
    "seconds": false,
    "battery_percent": false,
    "hidden_icons": [],
    "pinned": ["atlas", "terminal", "settings"]
  },
  "main_screen": "virtio0/0",
  "super_menu": {
    "pinned": ["atlas", "terminal", "settings", "help"],
    "show_pinned": true,
    "show_recent": true,
    "show_all": true,
    "show_person": true,
    "places": {},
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
    "screens": "main",
    "files": true,
    "home": false,
    "computer": false,
    "trash": true,
    "drives": false
  },
  "wallpaper": {
    "picture": "twilight",
    "fit": "fill",
    "span": false,
    "match_theme": true,
    "slide_minutes": 0,
    "slide_folder": null,
    "screens": {
      "virtio0/1": {"picture": "/users/ada/Pictures/hills.png", "fit": "fit"}
    }
  },
  "desktops": {
    "DP-1": [{"name": "Work"}, {}, {"name": "Music"}]
  },
  "center": {
    "tiles": ["do-not-disturb", "night-light", "dark-theme",
              "accessibility", "power-mode", "network"]
  },
  "clock": {
    "week_numbers": false
  },
  "clipboard": {
    "history": false,
    "hours": 8
  },
  "session": {
    "open_again": true,
    "startup": [],
    "startup_off": []
  },
  "menus": {
    "hidden": {}
  }
}
```

The example has each key with the value it has as built, but for
*main_screen*, *wallpaper.screens* and *desktops*, which have none.

A launcher is named by its ID: the ID of the bundle and the launcher's own,
as _org.dukovo.mosaic/main_, or a word alone for a program of the system, as
_terminal_. A launcher that is not installed is not shown. When an app is
removed, its pins keep their place for 30 days, in case it is installed
again, and *desktopd*(8) then takes them out.

A screen is named by its name, as _virtio0/0_: the card and the number of its
plug. Its monitor's maker and model, by which *windowd.json*(5), *SCREENS*,
has a screen too, do not name it here.

# TASKBAR

*taskbar.pinned*
	The launchers that are always on the taskbar, in their order, 256 at
	the most, each ID of 256 bytes at the most. A launcher written twice
	counts once. *["atlas", "terminal", "settings"]* as built, with the
	launchers that *comes-with.toml*(5) pins after the first.

*taskbar.edge*
	The edge of the screen it lies along: *"bottom"*, *"top"*, *"left"* or
	*"right"*. *"bottom"* as built.

*taskbar.size*
	How high it is, in points, from 28 to 72. At the left or the right it
	sets the size of what is in the column, which is 22 points wider, or
	240 points wide with titles. *40* as built.

*taskbar.transparency*
	How clear it is, in percent: with *0* nothing shows through, and with
	*100* the wallpaper shows as it is. The words on it are light or dark
	by what is behind them, with a soft shade behind them where neither
	is read well. *25* as built.

*taskbar.locked*
	Whether it cannot be dragged to another edge or size. *true* as
	built.

*taskbar.hide*
	Whether it slides away until the pointer rests at its edge. Windows
	then have the whole screen. *false* as built.

*taskbar.labels*
	When its buttons have titles.

	*"never"*: an app has one button, whatever its windows. As built.

	*"when-room"*: each window has a button with its title while there is
	room for all, and an app has one when there is not.

	*"always"*: each window always has a button with its title.

*taskbar.screens*
	The screens that have a taskbar: *"all"*, or *"main"* for the main one
	alone, which then has the windows of every screen. *"all"* as built.

*taskbar.windows*
	The windows it has buttons for: *"this-screen"* for those on its own
	screen, or *"every"*. *"this-screen"* as built.

*taskbar.date*, *taskbar.seconds*
	Whether its clock has the date, *true* as built, and the seconds,
	*false* as built, which have the taskbar drawn once each second. A bar
	lower than 36 points at the top or the bottom has no room for the date.
	The clock's menu changes both.

*taskbar.battery_percent*
	Whether what the battery holds is written beside its mark. *false* as
	built.

*taskbar.hidden_icons*
	The icons of the notification area that do not show on the bar: a list
	of the words *"network"*, *"volume"* and *"battery"*. They stand behind
	an arrow at the inner end of the area, and a press on it shows them. A
	word that is none of these is passed over, and stays in the file, 32
	words at the most. The clock cannot be hidden. *Choose which icons
	show...* in their menus opens the choice in *settings*(1). *[]* as
	built.

*taskbar.desktops_button*
	When it has the button of the desktops, before the notification area:
	*"when-used"* once its screen has two desktops, *"always"* or *"never"*.
	*"when-used"* as built.

*taskbar.show_desktop*
	Whether its end has the strip that shows the desktop when it is
	pressed. *true* as built.

*taskbar.look_through*
	Whether the pointer resting on that strip shows the desktop through
	the windows until it leaves. *false* as built.

*main_screen*
	The screen whose taskbar has the network, volume and battery, and on
	which the desktop's own notice shows, by a name of 128 bytes at the
	most. Without the key, or while that screen is not there, it is the
	largest one.

# SEEING THE WINDOWS

*previews.show*
	Whether the windows of an app show over its button of the taskbar
	while the pointer rests there. A press on the button of an app with
	several windows, and the keys, show them all the same. *true* as built.

*previews.size*
	How large each of them is there: *"small"*, *"medium"* or *"large"*.
	*"medium"* as built.

*previews.wait_ms*
	How long the pointer rests before they show, in milliseconds, from 0 to
	2000. *400* as built.

*previews.peek*
	Whether the pointer resting on one of them shows its window in place,
	with the others as outlines. *true* as built.

*switcher.desktops*, *switcher.screens*
	The windows that *Alt+Tab* goes through: *"this"* for those of the
	desktop, or of the screen, that you are on, or *"all"*. *"this"* desktop
	and *"all"* screens as built.

*switcher.minimized*
	Whether *Alt+Tab* has minimized windows too, after the others. *true* as
	built.

*spread.minimized*
	Whether the view of every window side by side has minimized windows.
	*false* as built.

*spread.titles*
	Whether each window has its icon and title there. *true* as built.

# SUPER MENU

The menu that the Super button and the Super key open.

*super_menu.pinned*
	The launchers pinned in it, in their order, with the same bounds as
	*taskbar.pinned*. *["atlas", "terminal", "settings", "help"]* as built,
	with the launchers that *comes-with.toml*(5) pins after the first.

*super_menu.show_pinned*, *super_menu.show_recent*, *super_menu.show_all*
	Whether it shows what is pinned, what was used last, and the list
	of all apps: each *true* or *false*. *true* as built. With
	*show_recent* *false*, the menus of apps' buttons on the taskbar show no
	files either, and *docd*(8) keeps no list of those used last.

*super_menu.show_person*
	Whether it shows the person's picture and name: *true* or *false*.
	*true* as built. With it hidden, the arrow of the power button still
	has the account's menu.

*super_menu.places*
	What the person changed of the places at its left: an object of the
	lists *order*, *hidden* and *added*, 64 entries each at the most. A
	place is *"home"*, *"documents"*, *"pictures"*, *"music"*,
	*"downloads"*, *"computer"*, *"settings"*, *"help"* or *"run"*, or a
	folder's whole path. *order* is the places as the person ordered
	them, *hidden* those that do not show, and *added* those that show
	though they are off as built, which *"run"* and every folder of the
	person's own are. A folder that is in no *order* follows
	*"downloads"*. *{}* as built.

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
	The order that was chosen last: *"none"*, *"name"*, *"changed"*,
	*"kind"* or *"size"*. An order is made once, when it is chosen: the
	apps go by it first, then the files of the Desktop folder. An app has
	no size and no time, so these two leave the apps by name. *"none"* as
	built, which has files by name.

*icons.one_press*
	Whether one press opens an icon, and a file in *atlas*(1), in place of
	two. *false* as built.

*icons.screens*
	The screens that show the icons: *"main"*, the main screen alone, or
	*"all"*. *"main"* as built.

*icons.files*
	Whether what is in the person's Desktop folder stands among the
	icons, each in the next free place. When there are more files than
	places, the last place opens the folder. *true* as built.

*icons.home*, *icons.computer*, *icons.trash*
	Whether the home folder, the drives and phones of this computer, and
	the Trash each have an icon. *true* for the Trash as built, and
	*false* for the two others.

*icons.drives*
	Whether each drive that is plugged in has an icon while it is there.
	*false* as built.

Where these icons stand is not kept here: a file's place goes by its name,
and is in *~/.local/state/desktopd/icons.json*.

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

*wallpaper.slide_minutes*
	How many minutes each picture of a slide show stays, from 0 to 1440.
	With *0*, as built, there is no slide show. The pictures are those of
	*wallpaper.slide_folder* in the order of their names, over every screen
	that has no picture of its own. It waits while the session is locked,
	while the machine runs on its battery, while a full-screen window
	covers every screen, and in high contrast, and goes on with the time
	that was left. A picture that does not read is passed over and said
	once in the log, and so is a folder with no picture in it. Another
	*wallpaper.picture* shows at once, and the slide show goes on from
	there: with the picture after it where it is one of the set, and else
	with the first of the set.

*wallpaper.slide_folder*
	The whole path of the folder whose pictures the slide show has: the
	regular files in it that end in *.png*, *.jpg*, *.jpeg*, *.gif*,
	*.webp* or *.svg*, of 64 MiB at the most, the first 1000 by name. Without
	it, or with *null*, the slide show has the system's pictures.

*wallpaper.screens*
	An object from a screen to what it has of its own: a *picture*, a
	*fit* or both, 64 screens at the most, and *desktops*: an object from
	a desktop's number, from 1 to 16, to that desktop's own picture, which
	shows in the screen's fit. *desktopd*(8) writes the numbers anew as
	desktops are moved and closed, so that each keeps its picture. It has
	none as built. While *wallpaper.span* is *true* it is not looked at.

# DESKTOPS

*desktops*
	An object from the name of a screen to the list of its
	desktops in the order of their row, 16 at the most and 64 screens at the
	most. Each is an object, whose *name* is what the desktop is called, at
	most 64 bytes without control characters; a desktop without one is
	called by its number. At a sign-in the screen has at least as many
	desktops as its list has. It has none as built. The person's list of a
	screen takes the place of the system's. *desktopd*(8) writes it as
	desktops are named, moved and closed, and leaves out the unnamed ones at
	the end of a row.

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

# CLIPBOARD

What is kept of what was copied (*desktop*(1)). The last copy stays when
its program ends, whatever is here.

*clipboard.history*
	Whether the copies before the last one are kept too, for *Super+V*
	to show. *false* as built. *false* empties the history at once.

*clipboard.hours*
	How many hours a copy stays in the history, from 1 to 72. *8* as
	built. A pinned copy stays until the person signs out.

# SIGN-IN

*session.open_again*
	Whether the apps that had windows when you signed out start again at
	your next sign-in. *true* as built.

*session.startup*
	The launchers that start at a sign-in, by their IDs, in order. The
	desktop starts at most 32. *[]* as built. That of an app whose ID another
	maker's app had before on this computer has the number of its maker in it,
	as _org.example.chat~2/main_ (*bundled*(8), *FILES*): what you said of the
	one app does not start the other.

*session.startup_off*
	Those of *session.startup* that are turned off, and wait to be turned
	on again. *[]* as built.

# MENUS

*menus.hidden*
	The lines that the person took out of the menus with *Edit this menu*
	(*desktop*(1), *MENUS*): an object from a menu to the list of its
	lines. *{}* as built. A line that is not one of its menu's hides
	nothing, and *Edit this menu* itself cannot be taken out.

	*"super-button"*: *"apps"*, *"power-options"*, *"logs"*,
	*"network"*, *"disks"*, *"terminal"*, *"terminal-administrator"*,
	*"settings"*, *"super-menu-settings"*, *"search"*, *"run"*, *"leave"*
	(*Shut down or sign out*) and *"desktop"*.

	*"app"*, the menu of an app in the Super menu and on its button of
	the taskbar: *"recent"* (the files it had last, on its button alone),
	*"open"*, *"new-window"*, *"run-as-administrator"*, *"tasks"* (all of
	the app's own), *"pin-menu"*, *"pin-taskbar"*,
	*"on-desktop"*, *"start-at-sign-in"*, *"details"*, *"show-folder"*, *"uninstall"*, *"change"*,
	*"remove"* and *"close"*.

	*"taskbar"*, the menu of an empty part of it: *"every-window"*,
	*"desktop"*, *"arrange"*, *"locked"*, *"hide"*, *"icons"* (*Choose
	which icons show...*) and *"settings"*.

	*"desktop"*, the menu of the empty desktop: *"view"*, *"sort"*,
	*"new"*, *"terminal"*, *"wallpaper"*, *"display"* and *"settings"*
	(*Desktop settings*).


	The menus about files, in Atlas and wherever else files are shown,
	are edited in *Settings*(1), on the page *Atlas*, and show again there
	too. Their row of pictures has *"cut"*, *"copy"*, *"rename"* and
	*"trash"*.

	*"file"* and *"folder"*: those four, *"share"* (of a folder),
	*"extract-here"* and *"extract-to"* (of an archive), *"open"*,
	*"open-with"* and *"install"* (of a file), *"open-in-tab"*,
	*"open-in-window"*,
	*"open-beside"*, *"open-in-terminal"*, *"preview"*, *"wallpaper"*
	(*Set as wallpaper*, of a picture), *"from-apps"* (the lines that apps
	add for a file), *"show-target"* and
	*"point-elsewhere"* (of a link), *"paste-into"*, *"copy-path"*,
	*"compress"*, *"add-favorite"*, *"remove-favorite"*,
	*"previous-versions"* and *"more"*.

	*"program"*: those four, *"run"*, *"open-with"*, *"open-in-terminal"*,
	*"preview"*, *"from-apps"*, *"copy-path"*, *"compress"*,
	*"add-favorite"*, *"remove-favorite"*, *"previous-versions"* and
	*"more"*.

	*"several-files"*: those four, *"open"*, *"open-with"*,
	*"preview"*, *"from-apps"*, *"extract-here"*, *"extract-to"*,
	*"compress"*,
	*"new-folder-with-these"*, *"copy-path"* and *"more"*.

	*"drive"*: *"open"*, *"open-in-tab"*, *"open-in-window"*, *"eject"*,
	*"rename-drive"* and *"what-uses-space"*.

	*"folder-empty-part"*: *"view"*, *"sort"*, *"group"*, *"new"*,
	*"paste"*, *"paste-link"*, *"undo"*, *"select-all"*,
	*"open-in-terminal"* and *"previous-versions"*.

# KEYS THE SYSTEM FIXES

*fixed*
	A list of keys that the person's file does not change, for a machine
	whose administrator decides them, as
	*["wallpaper.picture", "taskbar.pinned"]*. It counts in the
	system's file alone. Such a key in the person's file is said and
	passed over, and the desktop offers no change of it.

# CHANGING THE SETTINGS

*desktopd*(8) follows both files while it runs, and writes to the person's
what the person does in the menus, by dragging and by typing: the pins,
what the Super menu shows and the order of its places, the lines taken out of
the menus, the taskbar's edge, size, lock, hiding and clock, the icons, the
names and the order of the desktops, the tiles of the quick settings and the
numbers of the weeks. Each change writes one key. In the lists of the icons
and of a screen's desktops, an entry with a mistake and a key within an entry
that it does not know stay as they are.

Names of desktops that another writes into the file are taken by the
desktops in the same places of the row. When the names cannot be written,
*desktopd*(8) says so in the system log and tries again once they or the
files change.

A program that changes a key writes the whole file in the folder
_.desktop.json.new_ beside the old one, which the new one then replaces,
under a lock on _.desktop.json.lock_ in the same folder, as
*windowd.json*(5) is changed. Everything but the key stays as it was
written, a key that no program of this version knows among it.

An app in a sandbox does not write the person's file, with the permission
*files.home* either: it reads the one that was there when the app started
(ADR 1214).

# MISTAKES

A value of the wrong kind, a key the desktop does not know and a key the
system fixes are each said by the file and the key, and the key keeps what it
had from before:

```
/users/ada/.config/desktop.json: `wallpaper.fit` is "zoom", not "fill", "fit", "stretch", "center" or "tile"
/users/ada/.config/desktop.json: `taskbar.color` is not a setting the desktop knows
/users/ada/.config/desktop.json: `wallpaper.picture` is fixed in /system/settings/desktop.json, and stays as it is there
```

A launcher or a screen of a list that is written wrongly is left out,
and the others stay. An empty or all blank file is as one that is not
there. A file that is not JSON is said so and is as if it were not
there, and no program writes into it.

# FILES

_/system/settings/desktop.json_
	The system's settings, an administrator's to write.

_~/.config/desktop.json_
	The person's own.

# SEE ALSO

*desktop*(1), *desktopd*(8), *launchers*(5), *windowd*(1),
*windowd.json*(5), *windowd-theme*(5), *comes-with.toml*(5)
