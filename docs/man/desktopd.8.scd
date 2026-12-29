desktopd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

desktopd - the desktop's taskbar, Super menu, notifications and wallpaper

# SYNOPSIS

_/system/commands/desktopd_ _connection_ [*plain*]

# DESCRIPTION

desktopd draws what a person sees around their windows in a graphical
session: the taskbar of each screen, the Super menu and its search, the
right-press menus, the banners of notifications, the center with the quick
settings and the month, the list of sticks and cards, its dialogs and
notice, and the picture behind the windows. *desktop*(1) says what each of these does.

*windowd*(1) starts it, as soon as it runs in a screen session, unless
*session.shell* in *windowd.json*(5) is *false* (ADR 1201). Nobody else
does: it takes its connection to the window server as a descriptor, whose
number is its first argument, and the window server offers the desktop's
protocol on that connection alone (ADRs 1200 and 1202). It takes the
person's languages from *LANGUAGE*.

It runs as the person, in the domain of their screen session, so that the
person's other programs can neither signal it nor read its memory. It has
no network.

# ARGUMENTS

_connection_
	The number of the descriptor of its connection to *windowd*(1).

*plain*
	Leave out what may have ended desktopd before: the icons of bundles,
	and the wallpaper of both settings files, in whose place every screen
	shows the one the system has as built.

# WHAT IT ASKS

Of *windowd*(1): surfaces for its panels; the list of the windows and the
desktop's own keys; to show, minimize or close a window, and to clear the
desk; to start a launcher by its ID, with a task, a new window or as the
administrator (ADR 1203); to run a command of the person's own, given in a
sealed memory file; to show a picture behind the windows, and one of a
desktop's own as that desktop first shows, of which it keeps the last four of
each screen; and for a
connection to *notifyd*(8) that speaks for the person, on which it hears
their notifications and answers them (ADR 1205).

*windowd*(1) asks it for one thing: the icon of an app that has a window, so
many pixels wide and high, for the title bar (ADR 1260). desktopd draws it
as it does those of the taskbar, or says that the app has none, and gives it
again when the app has another.

Of *sessiond*(8), on _/system/live/sessiond/socket_, one line each:
*lock*, *switch*, *sign-out*, *sleep*, *restart* or *shut-down*. It waits
2 seconds at most for the answer, and shows the person the reason for a
refusal. For the quick settings it asks *volume*, *power-mode* and *eject*
there too (*sessiond*(8), THE SOCKET).

Of *docd*(8), on _/system/live/authd/files/NUMBER/files_: all that is done to
files, as on the desktop and in the Trash; how far that work is, for Atlas's
button; and which files each app had last. docd asks it to show Atlas's chooser
for an app and to start what a file opens with: a window in the person's
session is the desktop's to open. For a link that no app has, desktopd asks on
a card which app opens such links, one card at a time, and has *bundled*(8)
keep the answer.

Of *bundled*(8), on _/system/live/bundled/socket_: the launchers of the
person's bundles and of everyone's, followed as they change; their icons;
what it knows of an app, for *App details* and before an app is removed;
and to remove an app of the person's own. An app that is everyone's is
removed by running *bundle remove* through *elevate*(8), which keeps each
person's settings and data.

# AI CLIENTS

desktopd is the app *org.dukovo.desktop*, _The desktop_, for AI clients
(actionsd(8), ADR 1271). The window server makes the connection over which
actionsd calls it, so it is started by nothing and listed nowhere.

A client can see which windows, desktops and apps there are, read window
titles and notifications, open apps, arrange windows and desktops, lock the
screen, set some quick settings, and reply to or remove notifications. Each
is asked about on a card as the person allows it. To close a window, sign
out, restart, shut down, turn do not disturb on or off and anything with a
notification is asked about each time.

What a client does to a window, a desktop or an app, the window server does,
and only after the person said yes to it: desktopd asks it for nothing else
on a client's behalf. While the screen is locked, a client gets nothing done.

Private windows and those of an administrator show to a client as _A private
window_. No client sees a notification of the programs that keep passwords and
permissions, one that names a manager, or one with a code of four to eight
digits; the card says how many were left out. A client cannot open a launcher
that the person wrote, and cannot make the screen darker than 10 percent. A
volume under 10 percent while the screen reader speaks is asked about each
time.

# THE RUN BOX

*Super+R*, *Run...* in the menu of the Super button and _run_ typed in the
Super menu open a box for one command. It is split into words as
*nukesh*(1) splits it, with quotes and backslashes, and nothing in it is
expanded: a line with *|*, *>*, *$* or like, which only a shell can do, is
refused in words. What only prints, which is every command of the system
that opens no window by a launcher, runs in a terminal that stays
(*terminal*(1)).

Under the field are the last 20 commands, and with something typed those
that go on from it, the apps with a word that starts so, the programs on
the _PATH_ and the folders and programs of a path.

*Enter*
	Start what is chosen, or what is typed. A name that is no program but
	that of an app opens the app.

*Shift+Enter*
	In a terminal that stays.

*Ctrl+Shift+Enter*
	As the administrator, for an administrator.

*Up*, *Down*
	Choose one of what is offered.

*Tab*
	Complete what is typed; with nothing to complete, go to the buttons.

The box closes once the command started. A command that is not there is
said in the box, which stays. *Add to Super menu* makes a launcher of the
command (*launchers*(5), *YOUR OWN*) and pins it there. A command typed with
a space before it is not kept.

# WHAT IT READS AND WRITES

It reads:

_/system/settings/desktop.json_, _~/.config/desktop.json_
	The settings (*desktop.json*(5)), followed while it runs.

_/system/resources/launchers/_
	The system's launchers and their icons (*launchers*(5)).

_/system/resources/settings/search.json_
	The pages of *settings*(1) and the settings on them, which the Super
	menu's search finds. Read once at the start; without it the search finds
	neither, which the system log says. At most 256 KiB, 64 pages, 64 settings
	of one page and 1024 of all are read, and what is after them is left out,
	but for a file that is longer, which counts as none.

_~/.local/share/launchers/_
	The launchers of the person's own (*launchers*(5)), followed while it
	runs.

_~/desktop_, or the folder that the person's _user-dirs.dirs_ names
	The files on the desktop: their names, kinds and rights, and nothing
	of what is in them. Followed while they show.

The folders of _PATH_
	The names of the programs in them, at most 8192, each time the Run box
	opens; and the folder of a path that is being typed there.

_/system/resources/wallpapers/_
	The system's pictures, and any picture of the person's that the
	settings name.

_/system/settings/passwd_, _/system/settings/group_
	The person's name, home folder and whether they are an
	administrator. Their account's picture is read too, where there is
	one.

_/system/state/audio/audio.toml_, _/devices/audio_
	The volume, and whether the machine has a sound output.

_/kernel/class/power_supply_, _/kernel/class/net_, _/processes/net/route_
	The battery and the network.

_/system/live/audio/state.json_
	The sound and its outputs (*audiod*(8)).

_/system/live/disk/drives.json_, _/volumes_
	The volumes that can be ejected (*volumed*(8)), and their free room.

_/kernel/class/backlight_, _/processes_
	The brightness, and what uses the most power.

_~/.config/windowd.json_, _~/.config/windowd-session.json_
	Whether there is either, which tells a new person from one who used
	the desktop without a taskbar, for the first notice.

It writes, as the person:

_~/.config/desktop.json_
	What the person does in the menus, by dragging and by typing, as the
	pins, the icons and the names of the desktops (*desktop.json*(5),
	*CHANGING THE SETTINGS*), one key at a time, under a lock.

_~/.config/windowd.json_
	What the person turns on or off in the quick settings: the theme,
	the screen tint and its warmth, and what *Accessibility* lists. A
	theme turned on or off there is a choice of one theme, and ends
	*"by-time"* (*windowd.json*(5)) where the file had it.

_~/.local/state/desktopd/theme-before-contrast_
	The theme to go back to when high contrast is turned off.

_~/.local/state/desktopd/usage.json_
	How often and how lately each app was started, and the text typed
	before a result was chosen, for *Recent*, *New* and the order of a
	search (ADR 1204). At most 2048 apps and 200 texts of 64
	characters, for the person alone. A file that cannot be read is set
	aside as _usage.json.bad_.

_~/.local/state/desktopd/run.json_
	The last 20 commands started from the Run box, as they were typed and
	with when, for the person alone. *Remove from this list* and *Clear the
	list* in the menu of one take them out.

_~/.local/share/launchers/_
	A launcher that the person makes in the Run box, or removes.

_~/.local/state/desktopd/icons.json_
	Where the files, drives and places stand on the desktop.

_~/.local/state/desktopd/session.json_
	The apps that have windows, at most 32, and whether the session signed
	out, for *Open my apps again* (*desktop*(1)). The window server says
	when a sign-out begins, whoever asked for it, and when it is canceled:
	in between, the windows that close stay noted.

_~/.local/state/desktopd/startup.json_
	How long each startup app took to show its first window, in
	milliseconds.

_$XDG_RUNTIME_DIR/desktopd-session_
	The number of the session, a space and the number of the window
	server's process. A desktopd that finds both as they are was started
	again within a session, and starts nothing. One that finds its session
	with another window server asks about the apps that were open and do
	not come back within 4 seconds, and starts no startup app.

_~/.local/state/desktopd/first-time_
	That the first notice has shown.

_~/.cache/desktopd/_
	The pixels of up to 12 wallpapers that took long to make. The folder
	may be removed.

# WHEN IT ENDS

desktopd ends when its connection does. When it ends by itself, the
windows, the picture and the work area stay, and windowd starts it again,
at most 3 times a minute. When the third ends too, the person is told, and
it is tried once a minute. After it has ended twice without having run for
a minute in between, it is started with *plain*. A desktopd that does not
answer for 5 seconds, or has said nothing 15 seconds after its start, is
killed and started again; meanwhile *Super* shows
the window server's own list of windows (*windowd*(1), *THE DESKTOP'S
SHELL*).

What it says is in the system's log, as when it started and ended is:
*log desktop windowd desktopd* shows both to the person whose desktop it was
(*log*(1)).

# EXIT STATUS

0 when its connection ends, 2 for a wrong command line, and 1, with the
reason, when it cannot go on.

# SEE ALSO

*desktop*(1), *desktop.json*(5), *launchers*(5), *windowd*(1),
*windowd.json*(5), *sessiond*(8), *bundled*(8), *elevate*(8), *log*(1)
