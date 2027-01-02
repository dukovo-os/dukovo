settings(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

settings - set how the desktop looks and works

# SYNOPSIS

*settings* [_page_ [_setting_]]

*settings* *added-by-you* _program_ | *new*

*settings* *wallpaper* _screen_-_number_

*settings* *installed-apps* _app_ [_its-page_]

*settings* *permissions* _kind_

*settings* *--list* | *--search-list*

# DESCRIPTION

settings shows a window in the desktop (*desktop*(1)) with the settings
of your account, a page for each part of the desktop. The pages are in
the tree on the left, and the page that is chosen is on the right.

It opens on the page you used last, or on _page_, by its ID. Started again
with a page while it is open, the window that is there goes to that page
and comes to the front. A press of the middle button on a page of the tree
opens it in a second window, and *Ctrl+Shift+N* opens a new one; a change
in one window shows in the others.
A _page_ of small letters, digits and *-* that there is not opens the first
page, *home*, with a line that says there is no such page. Before you
used any page it opens on *home* too.

With a _setting_ after the page it opens there, with the setting's row lit for
a moment and the keyboard on it, as from the search below. *--search-list* has
their names: that of the clock's seconds is _taskbar-seconds_, on the page
*taskbar*. Where the page does not have the setting it opens all the same, and a
line says so: this computer may lack what the setting is for, as a touchpad, or
another setting may turn it off.

It is a program of the system, _/system/commands/settings_, and is
updated with it. The desktop knows its window as the app
*org.dukovo.settings*.

*Home* says what the computer is, and what needs you: an update that waits
for a restart, a disk that is nearly full or one that is failing. It lists
what was changed lately, by whom, with *Put back*, and the pages you used
last, until you choose *Forget what I did*. An administrator has *Restart
now* beside an update that waits. After a question it does what *Update and
restart* in the desktop's power menu does (*update*(8)), for which the system
asks for the administrator's password.

The list opens one group at a time: a press on a group opens it and closes
the one opened before, and its arrow, or *Right*, keeps it open.

# CHANGES

A change shows at once, and is written to your own file,
_~/.config/desktop.json_, _~/.config/windowd.json_ or
_~/.config/files.json_. What else is in the file stays as it is, and
another program may write it at the same time. What another program
changes shows in the window.

A slider writes while it moves, so that the taskbar and whatever else
follows the file change with it: the first value at once, then at most one
write in a tenth of a second, and always the value it ends on. While the
disk is slow, the write that waits takes the newest value. The files are
read and written beside the drawing, so a slow disk does not hold the
window. If a change cannot be written, the window says why, and the row
goes back to what the file has.

A setting that the system's file lists as fixed is dimmed: "Set by this
computer's administrator". A setting that does nothing with the others
as they are is dimmed as well and says why. Under a list of the page's
own, such as the places of the Super menu, the line about the
administrator stands as under any other row. The computer's own settings,
such as the sleep time, the network time and the keyboard's layout, are
asked for again every few seconds while their page shows.

In a narrow window the list of pages opens from the button *Pages*, and the
path at the head leaves its first parts out before the page's name.

A screen edge, a color, a picture of the wallpaper or an icon is chosen
from a row of them, which is one stop of *Tab*; the arrows choose within
it, and a screen reader says each by its name.

*Put this page back as it was built*, at the foot of each page, takes
the page's settings out of your file, so that the system's hold again.
What you made yourself, such as the apps that you pinned, the folders
that you added and your favorites, stays; where a page asks, tick *And
the pins too* to take them out as well, the folders with them. The folders
that stay are written with the system's places, which hold as they were
built. "Put back." shows,
and a screen reader says it, once the change is written, and *Undo* is
there until you leave the page or change something else.

Each change is noted for 30 days with the time, who made it, and what the
setting was and is, in _~/.local/state/settings-file/changed.json_. A
change that another program made without noting it is noted as nobody's:
settings does not guess who made it. It finds one while it runs, and as it
starts one of a setting that has a note.

What you change here for the whole computer is noted for you too, as *You, as
administrator*, or as *An administrator* where somebody else gave their
password for it. An AI client that had it changed is named. Its *Put back* is
gray and says why: the setting goes back on its page, where an administrator is
asked again. The time zone, the clock, the keyboard's layout, power and sleep,
the screen reader's voice and how long earlier versions are kept are such
settings.

# AI CLIENTS

An AI client that you let use Settings (*actionsd*(8)) has six actions:

*settings.find*
	Finds settings by words: what each can be, what the client may do with
	it, and what it is.

*settings.get*
	What settings are. You are asked before a client hears which aids for
	seeing, reading and typing you use, and how you write the time and the
	date.

*settings.set*
	Changes up to 20 settings, all or none. One card lists each with what it
	is and what it becomes. If somebody changed one of them while the card
	was open, nothing is changed.

*settings.set-for-everyone*
	Changes up to 4 settings of the whole computer, all or none: the layout
	of the keyboard, the time zone and whether the network sets the clock,
	when the screen turns off and the computer sleeps, what the lid, the
	power button and an almost empty battery do, the voice and the speed of
	the screen reader, and how many copies of files are kept from each day and
	each week. No card asks about it, but the system itself, for an
	administrator's password (*authd*(8)): it names the client and has a line
	for each setting with what it is and what it becomes. That is so each
	time, also while you have a page unlocked.

*settings.show*
	Opens the page of a setting, for you to change it.

*settings.undo*
	Takes back what this client changed, unless somebody changed it since.

Each setting has a class. How things look, move and are arranged a client
may change once you let it, without a card if you chose that. You are asked
each time about what could leave you unable to go on, and about what
loses something: an aid that goes off or gets weaker, the keys of the
keyboard that do something else, a touchpad that goes off, files kept
for a shorter time, and more kept of what you copy and look for. Pages that
have lists and pictures of their own, such as the screens and the
shortcuts, a client can only show you.

The startup apps, the programs you added, the page For developers, whether
apps that nobody checked may start, and when the screen locks are not there for a client: it hears that there is no such
setting, as of a name that never was one. A setting that a manager
fixed cannot be changed.

# SEARCH

The box at the top right finds a row by its label and by other words for
it. What is found takes the place of the page: each setting with the page
it is on and its own control, so that it can be changed right there. A
setting whose control only its page holds has a link to it. *Enter* in the
box opens the first: the page scrolls to the row, which is lit for a
moment, and the keyboard goes to the row's first control. Accents make no difference, and a search that finds
nothing says so. A row that this computer does not have is not found.
Under the settings are up to three answers of *help*(1) to the same words;
*Open* shows one in Help.
A screen reader says the title of a page that Back, Forward
or a second start of settings goes to, and of a page that a search finds
with no row.

# KEYS

*Ctrl+F*
	Go to the search box.

*Alt+Left*, *Alt+Right*
	Go back to the page before, and forward again.

*Page Up*, *Page Down*, *Home*, *End*
	On a slider: five steps more or less, the least and the most.

*Alt+Up*, *Alt+Down*
	In the list of places and in that of the sidebar: move the row up or
	down.

*Enter*
	In those lists and in that of a menu: tick the row's box, or take the
	tick out.

*Delete*
	In the list of places: take out a folder that you added. In the list
	of the sidebar: remove the favorite.

# OPTIONS

*--list*
	Print the ID and the title of each page, a line each, and exit.

*--search-list*
	Print what the desktop's search finds of settings, as JSON, and exit. It
	reads that from _/system/resources/settings/search.json_: a list with an
	object for each page: its _id_, its _title_, the _group_ it is in, the
	_words_ that find it, as a list of sentences, and its _rows_. Each of those
	is a setting, from the top of the page, with the _id_ that *settings* takes
	after the page, its _title_ and its _words_. The settings of every computer
	are there, with those that this one does not have.

# PAGES

*home*
	What needs you, what was changed lately and the pages used last.

*display*
	The screens, as pictures that are dragged to where they stand on the
	desk, or chosen with the arrow keys and moved with *Alt* and an
	arrow key; which is the main one; with more than one screen in
	use, a button that has each show its number, large, for three
	seconds (*windowd*(1)); and for
	each whether it is used, the size of everything on it, its resolution
	and its turn. A change of resolution, use or turn is undone after 15
	seconds unless it is kept (*windowd.json*(5), *SCREENS*). With a
	backlight, the panel's brightness (*brightness*(1)). The night light,
	its hours, or all day, and its warmth.

*notifications*
	Do not disturb, its schedule and whether it is on while a window fills
	a screen; how long notifications are kept; how each app's show, which
	of the kinds that its manifest names come, and whether its critical
	ones come through; and the tiles of the quick
	settings. All but the tiles is kept by notifyd (*notifyd*(8)), which
	tells the page of each change that is made elsewhere. While it does not
	answer, that part is dimmed and says why. Putting the page back turns the schedule
	off, keeps notifications for two weeks again and leaves do not disturb
	as it is; the apps' choices stay unless you tick _And the apps' choices
	too_.

*clipboard*
	Whether the desktop keeps what was copied, to be pasted again, and for
	how many hours.

*power*
	When the screen locks and, for everyone who uses the computer, when
	the screens turn off and it sleeps, and what its lid, its power
	button and an almost empty battery do. A change of those asks for an
	administrator's password. Whether closing the lid and every sleep
	lock is there also on a computer without a lid. On a computer with
	power modes: Saver, Balanced or Full speed, which only an
	administrator changes where the computer is set so, and _What uses
	power..._, which shows *power usage* (*power*(8)) in a terminal.

*storage*
	Each drive with the room it has, amber when it is nearly full, and a
	sign that ejects one you can take out. "See what uses space" opens the
	drive in Atlas with what takes the most room first. Under them is what
	Atlas keeps. First what the Trash holds, on the drives that are plugged
	in too. Its size is counted while the page is open, and the page says
	so until that is done. *Empty* deletes all of it for good, after a
	question; how far it is shows until it has ended, and it can be
	stopped. Then the small pictures of files, which are made again when
	they are needed, and what search knows, which is built again when it
	is cleared. After them comes after how many days something in the Trash
	is deleted for good by itself (*files.json*(5), *trash.days*). Last is
	how often copies of earlier versions are made and how long they are
	kept, which an administrator can change (*snap*(1)).

*developers*
	Your developer key, which signs the apps you make, with a copy of it
	and with another in its place; the other computers whose apps run
	here as yours; the apps that run from the folders you build them in,
	each with how much data it has and how it is removed; and, for
	everyone who uses the computer, whether apps run from folders at
	all, which an administrator says. It says what *bundle*(1) says, and
	does nothing that *bundle* does not.

*wallpaper*
	The picture behind the windows: one of the Dukovo pictures, one of
	your own or a color, how it fits, with several screens one picture
	across them or one for each, and a slide show. Choosing a picture or
	a color that is not one of the slide show's turns the slide show off,
	and the page says so. It also says when the slide show's folder has no
	picture or cannot be read. "Follow the light and the dark theme" is
	dimmed while nothing that shows has a light side. A desktop can have a
	picture of its own: *Change its wallpaper...* in the menu of a desktop
	in the overview opens the page with a box for that desktop, which is
	there from then on for as long as the picture is. So does the desktop's
	word on the command line: the screen's name in small letters, with *-*
	for every other character but a digit, and the number of the desktop,
	as _virtio0-0-2_. One picture across all screens leaves the desktops'
	own out, and the page says so.

*colors*
	Dark, light, high contrast or by the time of day, with the hour from
	which it is light and the one from which it is dark; the window color
	and its strength, transparency, the size of bars and words, and
	motion. In high contrast the color, its strength and transparency are
	dimmed.

*desktop*
	The icons on the desktop: whether they show; whether what is in your
	Desktop folder, the drives that are plugged in, Computer, Home, the
	Trash, Settings, Help and Terminal are among them; their size, order
	and screens; whether they are lined up or arranged, and whether one
	press opens them, and files in Atlas; whether the screens switch desktops
	together and keep them for the next sign-in; what the top left corner
	does (the top right in a language written from the right); and the end
	of the taskbar that shows the desktop. Choosing an order puts the icons
	in it once. Putting the page back leaves your icons and their places.

*taskbar*
	Where the taskbar is, how it looks, how it shows windows and what is
	at its end; the previews of an app's windows, their size, how long the
	pointer rests for them and whether one shows its window in place; and
	when the desktops button shows. In high contrast and with reduced transparency the taskbar
	is solid, and _Transparency_ is dimmed and says so.

*super-menu*
	What the Super menu shows, its power button, and the places on its
	left, with folders of your own among them.

*layouts*
	How windows snap into the parts of a screen and stay together, the keys
	that open the layouts, which windows *Alt+Tab* goes through, and what
	the view of every window side by side has.

*mouse*
	The pointer's speed, double press, size, color and main button, and
	what the touchpad and the pointing stick do, on a computer that has
	one.

*keyboard*
	The computer's keyboard layout, which asks for an administrator to
	change, how a held key repeats, and the keys worth knowing.

*shortcuts*
	Every key of the desktop's by what it does, the keys that open what
	you chose, and those you allowed apps or that an app's manifest asks
	for. Press a key, then the new ones:
	*Escape* keeps what it had, and *Backspace* leaves none. Keys that
	something has already are said with what has them, and "Use it here
	instead" gives them here and takes them there. "As built" puts a changed
	one back. "Add a shortcut..." has a key open an app, one of its tasks, a
	program of your own or a page of Settings. What cannot be changed says
	so (*windowd.json*(5), *keys*). "Find a shortcut" takes what a key
	does, or the keys themselves.

*drives*
	What the desktop does when you plug in a stick or a drive, a phone or a
	camera, or put in a disc: it shows a notification, opens it in Atlas,
	brings in the photos of a phone, or does nothing (*files.json*(5),
	_drives_). Nothing on a drive or a phone ever runs by itself. Under it
	are the drives that everyone on this computer may use. "Add a drive..."
	offers those that are plugged in, and "Take back" makes one its owner's
	alone again. An administrator is asked for both.

*shared-folders*
	The folders of this computer that others can come to, on the network
	or with an account here, and who can do what with each. "Change" opens
	Atlas's window for sharing, and "End" ends all of it: people here lose
	their rights to the folder, which "Undo" gives back, and an
	administrator is asked for a folder that is shared on the network
	(*share*(1)). "Set your sharing password..." asks for the password that
	other computers sign in with, beside your name. Under them are the
	places on other computers that you keep, with how you sign in to each.
	"Forget" forgets the place and its password; nothing on the other
	computer changes.

*atlas*
	Atlas, the file manager (*files.json*(5)): what a new window shows,
	where folders open that other programs show, how things are opened,
	the row of tabs, and whether it asks before it moves something to the
	Trash; then how folders are shown, with the sizes of folders, boxes to
	tick, whether files show small pictures of what is in them, and whether
	a kilobyte is 1,000 or 1,024 bytes. "Forget every folder's own view"
	has each folder start in the view it had at first. "Open the templates
	folder" opens the folder of what *New* offers in Atlas, and makes it if
	it is not there. At the foot are two lists. The first is the sidebar's:
	drag its rows into your order, and take the tick from a folder that is
	not to be there. The second has the lines of the menu that you choose
	above it, with a box at each that can be taken out. Lines that you took
	out of the desktop's own menus stay out when the page is put back.

*installed-apps*
	The apps that you installed, by name. The page of one has its icon, its
	name and its version, who published it, the day it was installed and
	when you opened it last,
	and the pages of its own settings where it has any: rows that Settings
	draws from what the app's signed manifest says, so an app draws nothing
	here. The way at the top of the window leads back to the app and to the
	list, and Back and Forward go through these pages too. A page of an app
	that is called as one of this window's own has the app's name instead.
	With _app_, an app's ID, Settings opens on the page of that app, and
	with _its-page_, the ID of a page in the app's manifest, on that page.
	A change shows at once.

	"May use" has every permission that the app asks for, with the app's
	reason in its own words, when it used it last, and a check box, as on
	*permissions*. "What it keeps" says how much room the app's own files
	take, where *bundled*(8) measured it. "Clear..." beside it deletes them,
	once you were told how many they are and how large: the app closes
	first, and what it may use stays as it is. What it keeps in your
	keyring stays too, unless you tick that it goes. The numbers change
	once *bundled* says that the files are gone. What the services of an
	app keep for everyone is an administrator's to delete. No AI client is
	offered the page.

	"Also" has what else the app adds to the system, as far as you have a
	say in it: how its notifications show, with a tick for each kind of
	them; whether it starts by itself when you sign in; and the keys
	it asks to have everywhere, each off until you tick it. Keys that
	something has already stay with that, and the page says what has them.
	*bundled*(8) writes it into the app's file, and the app hears it while
	it runs or finds it as it starts. A number or a text that the app would
	not take is not written, and what the app changes in its own window
	shows here a few seconds later. A search finds the settings of the apps
	too, each with the name of its app. A Settings that something else than
	the desktop started, such as a terminal, gets no app's settings, and says
	so.

*default-apps*
	Which app opens what by itself. The boxes at the top are for all that
	you do with web pages, mail, pictures, music, videos, text or
	archives, and name the one that has the most of them; mail, music and
	videos show once an app is for them. Until
	you choose, _Preview_ opens pictures, texts and archives: a window of
	*atlas*(1). Under
	*By kind of file* a field finds one kind by its ending, by its words
	or by the name of an app that opens it, with a box of its own. "Use
	the system's" takes your choice back. *By app* lists what each app
	opens by itself, but for the system's choices, where "Change..." finds those kinds, and the files
	that the app was handed and can use, where "Take back..." takes them
	from it after a question. What you choose is kept by *bundled*(8). An
	administrator chooses for everyone with *open*(1).

*documents*
	What the apps do with documents (*documents.json*(5)): whether these
	save by themselves or when you press Save, and then also as you go to
	another window. Under *Earlier versions*, whether new ones are kept, how
	much of a drive those of one app may take, and what they take now, with
	a bar and "Clear" for each app. "Unknown app" has those that were found
	again on a drive whose list was lost. *Never saved* lists what you wrote and
	gave no name: "Open" starts the app, which shows it again, and "Delete"
	deletes it after a question. *Paper* is the size that apps print on,
	your country's until you choose.

*startup-apps*
	What starts when you sign in: each app with a switch, how long it
	took to show its first window last, and a button that removes it.
	An app that is not on the computer any more says so and has no
	switch. An app whose manifest says that it can start by itself is in
	the list too, with its switch off: no app turns itself on. "Add an
	app..." lists the apps, with a search. "Open my apps again" starts, at a sign-in, what had windows
	when you signed out (*desktop*(1)).

*added-by-you*
	Your own programs and scripts (*launchers*(5)). A press on a row
	opens it: name, command, folder, icon, whether it runs in a terminal
	window, whether it starts when you sign in and whether it is on the
	taskbar, "Try it" and "Remove", which can be undone for ten
	seconds. The command is split into words as *nukesh*(1) splits them,
	and nothing is run through a shell. A change is written once the
	program has a name and a command that is there, and what keeps it from
	being written stands under its field. With the ID of a program, the
	name of its file without _.json_, its row is open. With *new*, an empty
	row is open and the keyboard is in its first field, unless a program's
	file is named so, whose row is open instead.

	While there are any, *Added by your apps* under them lists the
	launchers that an app added, such as the web apps of a browser
	(*dukovo-launchers*(7)), with the app that each is of and *Remove...*,
	which asks first.

*screen-capture*
	Pictures of the screen, which *Print* or *Super+Shift+S* takes
	(*windowd*(1)): the folder they are saved in, whether the bar begins
	with an area each time or with what was taken last, whether the frame
	around an area stays until *Enter*, and whether a window has its
	shadow and the pointer is in the picture. The gear on the bar opens
	this page.

*search*
	Whether the Super menu finds files as well as apps, whether search
	looks at what is inside files and works on battery, and whether your
	searches are kept, which they are not as built. *Ready* says how many
	files are known by name and how many of them were read, and what the
	rest waits for. The lists have the folders that search looks in beside
	your home, and those it leaves out: a press on "Remove" takes a folder
	out of a list, and "Add a folder..." and "Leave out a folder..." ask for
	one. What programs build in _~/development_ is left out until you add
	it. "Build it again" throws away what search knows and starts anew. All
	of it stays on the computer (*findd*(8), *files.json*(5)).

*date-and-time*
	The time zone, and whether the clock is set over the network, for
	everyone here. *Change these settings...* has the system ask for an
	administrator's password once, and unlocks them until *Lock now* is
	pressed, another page shows, the window closes, the session locks, or
	nothing was changed for five minutes. A Settings that a terminal or
	an app started has each change asked about, and so has a time that is
	set by hand. Then the hours of the clock, the
	order of a date and the day the week starts on, and whether the clock
	on the taskbar shows the date and the seconds. A zone is found by a
	city, a country or its name, with or without accents.

*overview*
	What Dukovo keeps to, each with what shows it: how often the clock, the
	updater and what looks after the apps went to the internet by themselves
	this month, with each day and server under "See each" (*timed*(8),
	*updated*(8), *bundled*(8)); the makers' servers of the apps that you
	alone have are shown to you alone; that the search has no
	connection; that your account is one of this computer's; and how many
	AI clients you let in. "kept" stands beside what was looked at just now
	or holds by how Dukovo is built, and says which of them it is. Then the
	points of the security check that are open, and what this computer
	remembers: the files you opened, for 30 days or not at all, what you
	copied, and what you looked for in Atlas, with *Clear* for the first
	and the last. No AI client is offered the page.

*permissions*
	What each app may do, by kind: a list of the kinds with how many
	apps have each, and the apps that ask for the chosen one, with a check
	box each and the day the app used it last. *bundled*(8) counts the use of
	the screen and of the mouse and keys; for the rest the page says when
	you opened the app. Clearing a box takes the permission back, and
	setting it gives back what you had refused or taken back. What was not
	asked for yet has its box dimmed, as the app asks when it needs it, and
	what nobody can give has a lock and says why.

	What an app was given as it started, such as the internet and folders,
	ends only with the app: the page asks whether to close it now or to take
	it back when it closes. "Take all of these back" does that for each app
	that has the kind. The box at the foot is whether an app that you did
	not open for 90 days loses what it had asked for while it ran.

	In a window 600 points wide or less the kinds are a page of their own,
	and Back leads to it. With _kind_, such as _screen_ or _files_, Settings
	opens on that kind. Only your own press changes anything here: no AI
	client is offered the page, and no program can press a box of it.

*ai-assistants*
	The AI clients that use your apps, as *actionsd*(8) has them: what each
	works in now, the apps that it may use, and how much it did today.
	*Stop* ends what one does, *Stop all AI clients* all of them, and *Take
	back* what one may do, in all apps or in the one that shows. Below stand
	how the chosen client is asked about what there is to do in the chosen
	app, since when and until when, and what it did, with who said yes.
	*Don't ask again*, and the end of *Ask about every change*, count only
	for a press of yours that the window server saw, so nothing that drives
	this window lets a client do more. A setting that a client changed goes
	back from here. No AI client is offered the page.

*security-check*
	Every point that *dukovo-check*(8) looks at each morning, with what it
	found and why it matters: those that are open first. A point has a
	button where Settings can mend it, such as *Turn it on* for the
	firewall, and *What to do* says it in words, with the commands. *Keep
	it* leaves a warning as it is: it no longer counts as open until it
	is another or you take it up again. What failed cannot be kept.
	*Check again* has the system ask for an administrator and looks now.
	Only an administrator sees the points, and no AI client is offered them.

*accessibility*
	The size of bars and words, contrast, transparency and motion,
	the color filter, the magnifier, the screen reader, and sticky,
	slow and mouse keys. The first four are those of *colors*;
	putting this page back leaves them. Taking high contrast off
	gives back the theme that it took the place of, also where quick
	settings turned it on. Choosing a color filter turns the filters
	on. The reader's voice and speed are the computer's: saving them
	asks for an administrator's password.

# FILES

_~/.config/desktop.json_, _~/.config/windowd.json_, _~/.config/files.json_
	Your settings, which settings writes.

_/system/settings/desktop.json_, _/system/settings/windowd.json_, _/system/settings/files.json_
	The system's, which yours are laid over, with the keys that are fixed.

_~/.local/state/settings-file/changed.json_
	What was changed in these files, and by you for the whole computer, in
	the last 30 days, and by whom.

_/system/resources/settings/leases/_
	What each page may change of the whole computer once it is unlocked
	(*authd*(8)).

_/system/resources/settings/search.json_
	What *--search-list* prints, as the system was built.

# EXIT STATUS

0 on success, 1 if the window cannot open, and 2 if the command line is
wrong.

# SEE ALSO

*actionsd*(8), *brightness*(1), *desktop*(1), *elevate*(8), *hardware*(8), *notifyd*(8), *power*(8),
*reader*(1),
*session*(1), *desktop.json*(5), *dukovo-launchers*(7), *files.json*(5),
*windowd.json*(5)
