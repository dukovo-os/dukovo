desktop(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

desktop - show the desktop, and a program's windows in it

# SYNOPSIS

*desktop* [_command_ [_argument_...]]

*desktop* *--here* [_command_ [_argument_...]]

*desktop* *--at-sign-in* [_command_ [_argument_...] | *off*]

*desktop* *--signed-in*

*desktop* *--help* | *--version*

# DESCRIPTION

desktop shows the desktop on every screen with a monitor, laid out as
the person's settings say (*windowd.json*(5)), in place of
the console it is typed at, and starts _command_ in it. The windows of
_command_, and of the programs it starts, show on the desktop and take
the keyboard and the pointer. When _command_ ends, the desktop ends and
the console shows again. Without a _command_ the desktop is empty, and
stays until its key ends it.

desktop keeps the desktop from its start to its end, and the window
server, *windowd*(1), draws it: desktop starts the window server, and
starts another in its place if that one ends without the person having
ended the desktop (*THE SESSION*). *windowd*(1) says what a program in
the desktop is given and how its windows show. A program draws its
windows as a Wayland client: it finds the desktop through the
environment _command_ is started with (*ENVIRONMENT*). What a program
may do there follows from who it is: the person's own, a bundle's in
its sandbox, or root's (*APPS*, *ELEVATED WINDOWS*).

desktop is typed at a console of the machine, by the person signed in
there: *consoled*(8) lends the screens to a program of the console that
shows, and to root's. Typed elsewhere, as over *ssh*(1), it says so and
ends. It runs as the person who typed it and needs no rights of its own:
the screens are lent by consoled and the keyboards and pointers handed
over by *inputd*(8).

Where *sessiond*(8) runs, the desktop is a graphical session that
*sessiond* opens, locks and switches, and *desktop* does not stand in
the console: it asks *sessiond* to show the graphical sign-in (*THE
GRAPHICAL SIGN-IN*). *--here* stands in the console as described here.

A person may have their desktop start whenever they sign in at a
console (*AT SIGN-IN*).

In a graphical session the desktop also has a taskbar on every screen
and the Super menu, and icons on the desktop itself, which *desktopd*(8)
draws (*THE TASKBAR*, *THE SUPER MENU*, *THE DESKTOP*). A desktop that *desktop* started in a console has neither,
and neither has one where *session.shell* is *false*
(*windowd.json*(5)).

# WINDOWS

Every window has a frame the desktop draws: a title bar with an icon,
the window's title and three buttons, and a border. A new window shows
in the middle of what the taskbar leaves of the screen the pointer is
on, a step down and to the right of the one before, in front and with the keyboard. A click on a
window brings it to the front and gives it the keyboard.

The pointer works a window by its frame:

- The title bar, held with the left button, moves the window. Some of
  the bar always stays on a screen. A double click on the bar maximizes
  the window, or restores a maximized one; dragging a maximized or a
  snapped window by its bar restores it under the pointer. A window
  let go at an edge of a screen is snapped there (*SNAPPING*).
- An edge or a corner, held with the left button, resizes the window.
  The edges reach a few pixels out from the frame, so that they are
  easy to catch.
- The buttons minimize the window, maximize or restore it, and ask it
  to close. A button acts when the left button is let go on it. The
  pointer resting half a second on the minimize or the close button is
  shown the button's name under it; resting on the maximize button it
  is shown layouts to pick from, under the button's name (*SNAPPING*).
- The right button on the title bar shows the window's menu.

A minimized window shows nowhere and is still in the list of windows
(*KEYS*), which brings it back.

The window's menu, which *Alt+Space* shows too, has these lines. One that
cannot be done now is dimmed, and a key that does the same is at its right.

- *Restore*, *Move*, *Size*, *Minimize* and *Maximize*. *Move* and *Size*
  give the arrow keys the window: each press moves it, or its right and
  bottom edges, 16 pixels, or one pixel with Ctrl; *Enter* keeps the
  change and *Esc* takes it back.
- *Put it in a layout* shows the layouts beside the line, and a click on a
  zone snaps the window there (*SNAPPING*). *Move to desktop* shows the
  desktops of the window's screen, with a dot at the window's own, and
  *A new desktop*, which makes one behind the last and moves the window
  there. *Move to screen* shows the other screens, if there are any.
- *Keep on top* keeps the window over all that are not kept so. A red pin
  shows in its title bar, and a press on the pin ends it.
- *Show on all desktops* shows the window on every desktop of its screen.
- *Hide contents in previews* shows no contents of the app's windows in the
  pictures of windows, from then on.
- *Keep out of recordings and sharing* shows a plain plate in the place of the
  app's windows in what other apps record or share of the screen, from then
  on. The pictures that the person takes themselves have them.
- *Take a picture of it* saves a picture of the window (*windowd*(1),
  *PICTURES OF THE SCREEN*). An administrator's window does not have the
  line.
- *Close*.

A window that is given a name by its program (below) is kept on top and
shown on all desktops at the next sign-in as well.

A window whose program does not answer for 5 seconds after the person turned
to it says *(not answering)* behind its title and is darker. Closing it
shows a box: *Wait*, or *End it*, which ends the program and loses what was
not saved in it (*windowd*(1), *A WINDOW THAT DOES NOT ANSWER*). The window
of a program that was paused says *(paused)*, and its box has *Go on* too,
which has the program run again.

If *windows.shake* is on (*windowd.json*(5)), a window that is shaken from
side to side by its title bar minimizes the others, and brings them back
when it is shaken again.

A program may draw a part of its windows' title bars itself, as a browser does
for its tabs and *terminal*(1) for its own; the menu of such a window
also has *Full title bar for this app*, which gives its windows the
desktop's whole bar from then on (*windowd.json*(5)). Under what such
a program draws lies the bar itself, in the window's color, so the
bar is one piece around the program's tabs.

A program may show its window full screen: it fills its screen with
no frame, in front of that screen's other windows. *Super+Down*, or
*Restore* in the window's menu, has it as it was.

A program that names its windows has them shown again where they
were: on the same screen, at the same place and size, maximized or
snapped as they were (*windowd*(1), *WINDOWS' PLACES*).

How the screens are laid out, how the title bars are shared out, how
fast the pointer moves, what a double click is and how a held key
repeats are settings (*windowd.json*(5)). So is the desktop's look: a
dark, a light or a high contrast scheme, the color of the windows'
frames and how strong it is, and a theme of the person's own
(*windowd.json*(5), *LOOK*; *windowd-theme*(5)).

# SNAPPING

A window snaps into a zone of its screen: a half, a quarter or a third
(ADR 0727). A snapped window keeps its frame and remembers the place and
the size it had.

A layout is a set of zones. There are six, in this order: two halves; two
thirds and one third; three columns; four quarters; one large and two
stacked beside it; and a quarter, a half and a quarter. Three columns
show where the work area is at least 1920 points wide, and the last from
2560. A screen that is taller than it is wide offers halves, quarters and
one with two stacked.

- *Super* with an arrow snaps the window worked in (*KEYS*).
- *Super+Z* opens the layouts under the maximize button of the window
  worked in, each with its number. A digit chooses a layout, which then
  numbers its zones, and a second digit the zone. The arrows and *Enter*,
  or the pointer, choose too. *Esc* or any other key puts it away.
- The pointer resting half a second on a window's maximize button is
  shown the same layouts, and a click on a zone snaps the window there.
  *windows.picker* turns this off (*windowd.json*(5)), and the button then
  shows nothing under it.
- A window dragged by its title bar snaps where it is let go: at the top
  edge of a screen it is maximized, at the left or the right edge it fills
  that half, and at one of those within 32 pixels of a corner that
  quarter. While the pointer is there the desktop shades what the window
  will fill. An edge another screen lies beyond snaps nothing.
- A window dragged to within 48 points of the top of the work area, and
  held there for a moment, brings down the snap bar, with the layouts in
  one row. The zone under the pointer lights, its place on the screen
  glows, and a window let go there snaps to it. The bar goes when the
  pointer leaves it and the strip at the top. *windows.snap_bar* turns it
  off (*windowd.json*(5)).

After a snap, each free zone of the layout shows the windows that are not
snapped as tiles, the one used last first, as many as fit. A click on a
tile, or *Tab*, the arrows and *Enter*, snaps that window into the zone.
*Esc*, any other key or a press elsewhere ends the offer. A snap with no
layout chosen, by an arrow key or at an edge, offers the zones of the
layout that suits the zone. *windows.assist* turns the offer off
(*windowd.json*(5)).

The windows of a desktop that lie side by side in zones are a group. A
window that snaps joins it and takes the place of one it overlaps. A
window that is moved out of its zone, maximized, closed or taken to
another desktop leaves it, and a minimized one stays. A group is kept
with the places of its windows, and is there again after a sign-in. With
*windows.groups* off (*windowd.json*(5)) no windows are a group, and none is
kept; windows that lie side by side as it is turned on become one when the
next of them snaps.

The edge two snapped windows share moves them both: dragged, it moves the
split, and every window along it is resized. An edge of a snapped window
that lies along the screen's own resizes that window alone, which is then
snapped no more.

# SCREENS AND DESKTOPS

A window is on the screen most of it is on. *Super+Shift+Left* and
*Super+Shift+Right* carry the window worked in to the screen before or
after its own, to the same place there. When a monitor is pulled out
its windows come to a screen that is left, and go back when it is
plugged in again.

Each screen has a row of desktops of its own, of which one shows
(ADR 0726). A window is on one of them and shows when it does. The keys
act on the screen the pointer is on (*KEYS*). A row has at most 16
desktops, and its last one does not close.

With *windows.desktops_together* (*windowd.json*(5)) the screens change
their desktops at once: when one goes to another place of its row, by the
keys, the fingers, a panel or a window that is gone to, every other goes to
the same place of its own, or to its last desktop if it has fewer. No screen
gets a desktop by it.

The desktops are there again at the next sign-in, and the windows that the
sign-in opens (*STARTUP APPS*) are on their own ones, if their programs name
them (*windowd*(1), *WINDOWS' PLACES*). A window that the person opens shows
where they are. With *windows.keep_desktops* off each screen begins with one
desktop, which has every window.

With *windows.corner* the pointer that is pushed into the top left corner of
a screen, or the top right one where the desktop's language is written from
the right, does what *Super+W*, *Super+Tab* or *Super+D* does, on that
screen. It has to stay in the outermost point for 150 milliseconds, and to
go 40 points away before it does so again. Nothing comes of it while a
button is down, something is dragged, a picture of the screen is marked, a
question of the desktop's has the keyboard, a window fills that screen or a
program holds the pointer.

# THE TASKBAR

The taskbar lies along the bottom of every screen, or along the edge
that _taskbar.edge_ in *desktop.json*(5) says. Windows keep beside it,
except one that fills the screen: where the taskbar comes over the title bar
of a window or its buttons, the window moves beside it, and back once there
is room again, unless the person moved it meanwhile. It has, from the left, the Super
button, the buttons of apps, the notification area, the clock and, at
the very end, a strip that shows the desktop.

The buttons of the apps the person pinned come first, in the person's
order, and then those of the apps that run, in the order they opened.
All windows of an app on that screen, on the desktop it shows, share one
button. The windows of a program that runs as the administrator have a
button of their own, and a program that is no app has the plain program's
icon.

A button says how its app is:

- A pinned app with no window there is its icon alone.
- An app with a window has a plate. Two windows show one more edge
  behind it, three or more show two.
- The button of the window that has the keyboard is brighter, with a
  line in ember color.
- A window that asks to be looked at makes the plate amber until it has
  been.
- While an app starts its button fills from the left, until a window of
  it shows, for 5 seconds at the most.
- A bar along the button's lower part shows how far something of its
  windows is: green, amber while paused, red once failed, and a part that
  moves while the app is only busy. With reduced motion it stands still.
- A number in its top corner says how much waits in the app, _99+_ at the
  most.
- Under the pointer the button glows in the color of its icon.

A press on a button, or *Enter* or *Space* on it, starts an app that has
no window there. It minimizes the only window when that one has the
keyboard, and otherwise shows it. With several windows it opens their
previews. The middle button, or a press with *Shift*, opens
a new window of the app. A press with *Ctrl+Shift* starts it as the
administrator, for an app of the system's, when the person is an
administrator. *Super+1* to *Super+9* press the first nine buttons
(*KEYS*).

A pointer resting on the button of an app with windows, for 0.4 seconds
(_previews.wait_ms_ in *desktop.json*(5)), opens their previews over it: a
card for each window with its icon, title and picture, three sizes of which
_previews.size_ chooses among. With _previews.show_ off, resting shows the
app's tip instead, and a press on a button of several windows and the keys
open the previews all the same. While they are open another button changes them at once, and
they close 0.3 seconds after the pointer left both. A press on a card
shows the window, its close button or a middle press closes it, and a
right press opens its menu. A card rested on for half a second shows its
window, and the others as outlines, unless _previews.peek_ is off. A layout group with a window of the
app has one more card, which brings back all of it. More than 12 windows,
or more than fit across the screen, are a list of titles. With the
keyboard, *Up* or *Down* on a button opens them, the arrows move, *Enter*
shows, *Delete* closes, *Menu* or *Shift+F10* opens the window's menu and
*Esc* goes back to the button.

A right press on a button, or a drag upward from it, opens its menu, which
begins with the app's own tasks.

A button is dragged to another place among the pins. A running app
dropped among the pins is pinned. A pinned app that runs, dropped past
the pins, is unpinned. An app is dragged from the Super menu onto the
taskbar to pin it there. When the buttons have no room, they become
smaller, and then a button with an arrow lists those that do not show.

The notification area is on one screen, the main one (*desktop.json*(5),
_main_screen_). It shows, where there is something to show, the mark of
the apps that see the screen or a window of it, which opens a list of them
with *Stop* for each (*dukovo-capture*(7), *THE SIGN*); the mark of the AI
clients that act (*windowd*(1), *AI CLIENTS*), a sign for the
sticks, cards and discs that can be pulled out (*STICKS, CARDS AND
DISCS*), a mark for the network, one for the volume on a machine with a
sound output, and one for the battery on a machine that has one; and
always a bell, with the number of notifications not yet seen, or a moon
while do not disturb is on. A press on the network, the volume, the
battery, the bell or the clock opens the center (*THE CENTER*). On the
volume's mark the wheel changes the volume by 2 in a hundred and the middle
button mutes. The clock is on every screen, the time over the date in the
person's formats. A pointer resting on a
button, a mark or the clock, or the keyboard staying on it, shows a tip
that says it in words: a pinned app's name and keys, "Connected by
cable, 192.168.1.20", "Volume 60%", or the whole date and the week.

After a press on the taskbar the window worked in has the keyboard again,
as soon as the menu or the panel that the press opened has closed.

An icon that _taskbar.hidden_icons_ lists (*desktop.json*(5)), of those of
the network, the volume and the battery, does not show among the marks. An
arrow then stands before the others, and shows the hidden ones while it is
pressed in; the clock cannot be hidden. *Choose which icons show...*, in the
menu of an empty part of the taskbar and in those of these marks and of the
arrow, opens the Taskbar page of *settings*(1).

The strip at the end does what *Super+D* does (*KEYS*), and is not there
where _taskbar.show_desktop_ is off. Where _taskbar.look_through_ is on,
which it is not as built, a pointer resting on it for half a second shows
the desktop through the windows until it leaves.

The button of the desktops, before the notification area, is there once a
screen has two desktops, or as _taskbar.desktops_button_ says.

The taskbar is locked until *Lock the taskbar* is taken off in the menu
of an empty part of it. It is then dragged by an empty part to another
edge of the screen, where an outline shows its place before it is
dropped, and by its inner edge to another size; a column with titles has
one width, and is not sized this way. With *Hide it until I need it* it
slides away, and comes when the pointer rests at its edge or
*Super+B* gives it the keyboard. How clear it is, whether its buttons
have titles and which screens have one are in *desktop.json*(5).

# THE SUPER MENU

The Super button at the start of the taskbar, or the *Super* key alone,
opens the Super menu over it, and closes it again. So does a press
anywhere else. It opens at the top, with an empty search field.

At the left are the person's picture and name, which open a menu of
*Lock*, *Switch user* and *Sign out*; the places; and at the foot *Lock*
and the power button with an arrow. The power button does what *super_menu.power_button* says
(*desktop.json*(5)), *Shut down* as built, and the arrow lists *Lock*,
*Switch user*, *Sign out*, *Sleep*, *Restart* and *Shut down*. While a
system update waits, it lists *Update and restart* for an administrator,
over *Restart*, unless the computer installs it by itself tonight.

The places as built are *Home*, *Documents*, *Pictures*, *Music*,
*Downloads* and *Computer*, which open there in the file manager, then
*Settings* and *Help*, the manual. They can have *Run*, which opens the
Run box, and any other folder. They are the person's to choose, on the
Super menu's page of *settings*(1). In the menu a place is dragged onto
another to take its place in the order, and a right press takes it out.
More of them than there is room for scroll.

At the right are the search field and:

- *Pinned*: the apps the person pinned here, as tiles.
- *Recent*: the four apps and files used last, whatever app a file was
  opened with. *More* opens the page Recent of *atlas*(1).
- *All apps*: a button to the list of every app, by name, with the letters
  to jump by. An app that came in the last 3 days and was not opened is
  marked *New*. *Back* returns.

The person may hide each of these (*desktop.json*(5)). With *Pinned*
and *Recent* hidden, the panel is the list of all apps. An app is
dragged to a place among the pins, from *Pinned* itself, from *Recent*,
from *All apps* or from the results of a search, or onto *Back*, which
pins it at the end.

On a narrow screen the places are a row of icons over the search field,
and on a low one the menu takes the whole height and its panel scrolls.

# SEARCH

Typing anywhere in the Super menu searches. It looks at this computer
only (ADR 1204): at apps and their tasks, at the titles of the open
windows, at files by their names and by what is in them (*findd*(8)), at the pages of *settings*(1) and the settings on
them, and at what the session does, which is *Lock*, *Switch user*,
*Sign out*, *Sleep*, *Restart*, *Shut down*, *Dark theme*, *Do not
disturb* and *Run*. A text such as _18\*24_ is also worked out, with
_+_, _-_, _\*_, _/_, _%_, _^_ and parentheses, and *Enter* copies the
result.

Every word typed must match, in any order: at the start of a word of the
name or of a keyword, or as initials, as _sm_ for _System monitor_;
failing that, anywhere in a word; and failing that, for a word of four
letters or more, with one letter wrong, missing or swapped with the next.
Case and accents do not matter. Results come by how they match, then by
what the person opened after typing the same text, then by what they
open often and lately.

Files come a moment after the rest, once the typing rests. Three show, or
five when nothing else matches, those whose name matches first. A file found
by its text alone says what it has inside, and the others say the folder
they are in. *All files with* what was typed opens the search in Atlas, which
goes on through every place. Words such as _kind:picture_ narrow the files
here as they do there (*atlas*(1)).

Of Settings, what is called by the words comes first, then what has all of
them in one sentence, and last what has them here and there; in each the pages
come before the settings. A setting has the name of its page under it, and
*Enter* opens Settings there, with the setting lit. Settings are looked for once
a word of three letters is typed that does not begin _settings_, which asks for
the app. Five of these results show beside others, and all under the button
*Settings* or when nothing else matches. A setting that this computer does not
have is found too: its page then says that it is not there.

The best match comes first and larger, and the others stand under *Apps*,
*Open windows*, *Files*, *Settings* and *Actions*. A page of Settings, a
setting or a file is never the best match while an app matches as well. Buttons over the
results show one group alone when there is more than one. Where there is
room, the chosen app or file is shown large beside the list, with what its
right press offers, and a folder with how much it holds. When nothing
matches, the menu says *Nothing here is called that.* and offers to run the
text as a command, which *Enter* does as the Run box would, or to run it in
a terminal.

# THE DESKTOP

Under the windows, icons stand on the main screen, or on every screen
(*desktop.json*(5), _icons_). At first they are the Trash, Settings and
Terminal, and what is in the person's Desktop folder. Computer, Home and the
drives that are plugged in stand there too where *settings*(1), page _Desktop_,
says so.
An icon is a picture over its name, in a cell of a grid that fills from
the top corner where reading starts, down and then across. A name over a
bright part of the wallpaper has a dark shade behind it.

A press chooses an icon, *Ctrl* adds or takes away one, and *Shift*
takes those between. Two presses open it, or one where _icons.one_press_
says so. A drag from an empty place draws a frame that chooses what it
touches, and a press on an empty place chooses nothing. What is chosen
shows fainter while a window has the keyboard. A dragged icon takes the
other chosen ones with it, and *Esc* puts them back. An app is dragged
from the Super menu or the taskbar to where it is to stand, and an icon
of an app dragged onto the taskbar is pinned there.

The files of the Desktop folder are files as in Atlas (*atlas*(1)): what is done
to them is *docd*(8)'s work, and *Ctrl+Z* undoes it. Each stands in the next
free place when it comes, and keeps its place through a new name. They are
dragged and pasted between the desktop, Atlas and the windows of apps. A file
dropped on an app's icon, or on its button on the taskbar, opens with that app; on
a folder or a drive it goes there, and on the Trash into it. When not all fit,
the last place says how many more there are, and opens the folder. A drag that
rests on a button of the taskbar for 600 ms brings the app's window to the
front, or shows the previews of several, and one that rests on a preview brings
that window.

*Super+D* gives the desktop of the screen the keyboard. The arrows move
by the grid, *Home* and *End* go to the first and last icon, and typed
letters go to the name that starts with them. *Ctrl* with an arrow moves
the keyboard and leaves what is chosen. *Space*, or *Ctrl+Space*, chooses
or lets go the one with the keyboard, and *Ctrl+A* chooses all. *Alt* with
an arrow moves that icon, with the other chosen ones if it is chosen, one
place at a time. *Enter* opens, *F2* types a new name in place, which *Enter*
keeps and *Esc* leaves, an empty one giving the app's own back. *Delete*
moves chosen files to the Trash and
takes the other chosen icons off the desktop, where the app stays installed;
for 10 seconds a line offers *Undo*, as *Ctrl+Z* does. *Alt+Enter* shows
*App details*. A screen without icons hands *Super+D*'s keyboard to the one
that has them.

A program is added from its menu in the Super menu, by dragging it, or
with *New*, *App or program...* in the menu of the empty desktop, which
lists the apps to type in.

# MENUS

A right press, or the *Menu* key or *Shift+F10* on what has the
keyboard, shows a menu. A line that cannot be done is left out.

- The Super button, as *Super+X*: *All apps*; *Power options*, *Logs*,
  *Network*, *Disks*; *Terminal*, *Terminal as administrator*; *Settings*,
  *Super menu settings*, *Search*, *Run...*; *Shut down or sign out*,
  *Desktop*.
- A button of the taskbar: the app's tasks, under *Tasks*; its name, for
  a new window; *Run as administrator*, unless a task of the app's says the
  same; *Pin to the taskbar* or *Unpin from the taskbar*; *App details*, or
  for a launcher of the person's own *Change...*; *Close window*, or
  *Close all* _N_ *windows*.
- The button of Atlas, the file manager: up to ten of the person's
  favorites that are folders, under *Pinned*; the last five folders they
  opened, under *Recent folders*; *Show running work* and *Empty the
  Trash...*, under *Tasks*; and *New window* with the other lines of a
  button. The favorites are the sidebar's of its windows
  (*files.json*(5)).
- The button of an app that opens files: the last files that it had, under
  *Recent*, each with *Remove from this list* in a menu of its own, unless
  _super_menu.show_recent_ of *desktop.json*(5) is *false*.
- An empty part of the taskbar: *See every window*; *Show the desktop*;
  *Arrange the windows*, with the layouts that suit the screen
  (*SNAPPING*). One lays the windows that show there into its zones, the
  one used last first, and those there is no zone for stay beneath. *Put
  them back* gives them the places they had, until one is moved by hand.
  Then whether to *Lock the taskbar* and to *Hide it until I need it*;
  *Choose which icons show...*, *Taskbar settings*.
- The taskbar's button of the desktops: the desktops by their names; *New
  desktop*; *Name this one...*; *Close this one*; *See every desktop*.
- The sign for sticks, cards and discs: *Open* and *Eject* for each.
- The network: how it is connected; *Copy the address*; *Network status*;
  *Choose which icons show...*, as in the next two and in the menu of the
  arrow before hidden marks.
- The volume: *Mute*; the outputs, to choose the one that plays.
- The battery: the power modes, for who may change them
  (*session.toml*(5)); *What uses power*.
- The bell: *Do not disturb* for an hour, until tomorrow morning or until
  it is turned off; *Clear all*; *Notification settings*, which is also the
  last line of the menu of a notification and of a banner.
- The clock: whether to *Show the date* and to *Show seconds*; *Copy the
  date and time*, *Taskbar settings*.
- The strip at the taskbar's end: *Show the desktop*; *Rest here to look
  through*, ticked while it does; *Desktop settings*.
- A desktop in the overview: *Go to it*; *Name it...*; *Change its
  wallpaper...*; *Move it left*, *Move it right*; *Close it*.
- An app in the Super menu: *Open*; *Run as administrator*; its tasks;
  *Pin to* or *Unpin from* the Super menu and the taskbar, *Add to* or
  *Remove from the desktop*, and whether to *Start it when I sign in*;
  *App details*, *Uninstall...*, or *Remove it...* for what another app added
  (*dukovo-launchers*(7)), or for a launcher of the person's own *Change...*,
  *Remove*.
- An app that runs from its developer's folder (*APPS*), in either place:
  *Open*, and on the taskbar *New window* while it is open; its tasks;
  the pins, and *Add to* or *Remove from the desktop*; *Remove it...*;
  *Close window*.
- An app in *Recent*: *Open*, *Pin to Super menu*, *Remove from this
  list*, *Clear the list*, which clears the files too.
- A file in *Recent* or found by a search: *Open its folder*, and what its
  right press offers in Atlas but for what makes a file beside it. *Move to
  the Trash* leaves the menu open, with *Undo*.
- A place: *Open*, for a folder *Open in Terminal*, *Remove from Super
  menu*, *Choose places...*.
- An empty part of the Super menu: whether to show *Pinned*, *Recent* and
  *All apps*; in the list of all apps, *Add a program...*, which opens an
  empty row on the page Added by you of *settings*(1); *Super menu
  settings*.
- An icon on the desktop: *Open*; *Run as administrator*; its tasks;
  *Pin to* or *Unpin from* the taskbar and the Super menu; *Rename*;
  *Remove from the desktop*; *App details*. With several chosen: *Open*,
  the pins, and *Remove from the desktop*. A file has the menu that it has in
  Atlas, and so has a drive. The Trash has *Open*, *Empty the Trash...* and
  *Remove from the desktop*.
- The empty desktop: *View*, with *Large icons*, *Medium icons*, *Small
  icons*, *Line up on a grid*, *Arrange by itself* and *Show icons on the
  desktop*; *Sort by*, with *Name*, *Date changed*, *Kind* and *Size*; *New*,
  with *Folder*, the templates and *App or program...*; *Paste*; *Undo*;
  *Open in Terminal*; *Change wallpaper...*, *Display
  settings*, *Desktop settings*.

*Edit this menu* is the last line of the menus of the Super button, of an
app in the Super menu or on the taskbar, of an empty part of the taskbar
and of the empty desktop. It lists every line of the menu with a box that
says whether it shows, where the menu was opened. A change shows at once;
*Put back* shows every line again, and *Done*, which has the keyboard at
first, *Escape* or a press beside the list ends it. Where the system's
*desktop.json*(5) fixes *menus.hidden*, there is no such line.

*App details* shows the app's publisher and version, whom it is installed
for, what it takes on disk and what it may do. For what another app added it
shows that app and whom it is for.

# DIALOGS AND NOTICES

*Restart* and *Shut down* ask first, wherever they are chosen: *Restart
this computer?* or *Shut down this computer?*, with *Open my apps again*
(*STARTUP APPS*) and *Cancel*. The other
lines of the power menu act at once. When *sessiond*(8) refuses one, as
while others are signed in, a notice says why.

*Uninstall...* asks before it removes an app. For an app of the person's
own it asks whether to keep the app's settings and data or delete them.
An app that everyone has goes for all of them, takes an administrator,
whose password is asked for at the system's own prompt (*PASSWORDS AND
QUESTIONS*), and leaves each person's settings and data. An app that is
open is asked to close first, and is removed once it has. A guest
removes no apps. *Remove it...* takes an app that runs from its
developer's folder out of the menus, with its own data and the answers to
its questions, and leaves the folder as it is. For what another app added, such
as a web app of a browser, it closes that one's windows and takes it alone out
of the menus, and the app that added it lets go of it too. A guest may do this.

The desktop's own notice shows over the Super button, on the main screen.
The first time it says how to begin, or, to a person who used the
desktop before it had a taskbar, what moved, with *See every key*, which
opens this page. It goes when it is closed or the Super menu opens, and
how to begin also goes when a window opens. When something asked for was
not done, it says *That did not work* and why, for 15 seconds. A question
that waits for an answer comes back once another notice that took its
place is gone. After a program of the person's own is removed, it says
that the program was removed and no longer is in the Super menu or on the
taskbar, with *Undo*, for 10 seconds. It never takes the keyboard by
itself.

# APPS

The desktop has who a program is from the kernel, by the program's
connection, and never from the program (ADR 0840):

- A program of the person's own, as _command_ and what it starts, runs
  with all the person can reach. It shows windows, and may watch the
  clipboard (*CLIPBOARD*).
- A bundle's program runs in its sandbox, which holds nothing of the
  desktop (*bundle*(1)). If its bundle was given the permission
  *display*, _Show windows_, which is given at install, and it is
  started where the environment names a desktop, bundle gives it a way
  to that desktop which is the bundle's alone (ADR 0841). The desktop
  then knows its windows as that bundle's, whatever the program says of
  itself: the bundle's choice of title bar and the places of its named
  windows go by the bundle's ID. Without *display* the program runs and
  finds no desktop.
- A program run through *elevate*(8) is root's, and its windows are
  kept apart (*ELEVATED WINDOWS*).

A program of any other account is turned away.

An app that runs from its developer's folder (*bundle*(1), DEVELOPING)
stands beside the installed one of its name, and the desktop marks it
wherever it shows: a wrench on its icon, *(developing)* behind its name and
in the titles of its windows, and in the Super menu its folder as the
second line. A package that somebody else made has *(package)* in the place
of that word. The ID that *bundled*(8) gave it says what it is, so no app
leaves the mark out or takes it. *System*, *For developers* in
*settings*(1) lists these apps.

A bundle's command is started in the desktop as anywhere: by its name,
or with *bundle run*. The programs of at most 64 runs have a way to a
desktop at one time; a run past that goes on without windows, and
bundle says why.

The desktop's terminal, *terminal*(1), is a program of the system,
which runs with the person's access, as the shell it starts has to:
here it is a program of the person's own (ADR 1063).

# ELEVATED WINDOWS

A command run through *elevate*(8) by a program in the desktop finds
that desktop, and its windows show there. The program is root's, and
the desktop keeps its windows apart from every other program's
(ADR 0843):

- An elevated window's frame is amber on every side, with a shield
  where the icon is and the word *Administrator* before the title. The
  frame is the desktop's to draw. An elevated window always has the
  desktop's whole title bar, of which its program draws no part, and no
  other program's window is given that frame. It keeps its color
  whatever window color the person chose, and is violet while that
  color is itself near amber (*windowd*(1), *LOOKS*). The list of windows and the
  tiles after a snap show the shield and the word.
- What an elevated program copies is offered to elevated programs
  alone (*CLIPBOARD*).
- The desktop offers no program a way to send another program keys or
  pointer events, to take the keyboard from it, or to read its
  windows.

In root's own desktop every program is root's, and none is marked.

The desktop runs as the person (ADR 0713). A bundle's program cannot
reach the desktop's process from its sandbox, so against a bundle the
separation holds. A program that runs with the person's own access can
do to the desktop's process what the person can: against such a
program the separation is as strong as the desktop's interfaces, and
no stronger. No password is typed into a window: elevate has it asked
for at the system's own prompt (*PASSWORDS AND QUESTIONS*).

# CLIPBOARD

The desktop has one clipboard, which holds what a program last copied
(ADR 0844):

- A program copies while one of its windows has the keyboard. Its copy
  takes the place of the one before.
- The program whose window has the keyboard is told what the clipboard
  holds, when it gets the keyboard and at each copy, and may paste it.
- A program that watches the clipboard is told of every copy, and may
  paste and copy while another program's window has the keyboard, as a
  clipboard manager does. The person's own programs and elevated ones
  may watch; a bundle's may if the person gave it the permission
  *clipboard.read*, which is asked about on first use (*bundle*(1)).
- What an elevated program copied is told to elevated programs alone.
  Every other program is told that the clipboard is empty, and has
  nothing left of what was copied before.

A copy is its program's own data until another pastes it: the desktop
hands the pasting program's pipe to the program that copied.

The last copy stays when the program that made it ends: the desktop
(*desktopd*(8)) reads it as it is made, and offers it from then on
(ADR 1206). It reads text, text with a layout, a picture and a list of
files, of at most 32 MiB together. A program has 10 seconds to write
them; what it has not finished by then is left out.

With *Super+V* the person picks one of the copies before. That history
is off until it is turned on, in the panel that *Super+V* opens or on
the page Clipboard of Settings (*settings*(1)). It keeps the last 50
copies, of at most 64 MiB together, each for as many hours as
*clipboard.hours* says (*desktop.json*(5)). A copy that is pinned stays
until the person signs out; at most 49 can be, so that what is copied
next is kept. Turning the history off empties it at once.

The panel opens beside the text cursor, or in the middle of the screen
when the window does not say where that is:

- Typing finds the copies with these words in them, or from the app of
  that name. The arrows go through them.
- *Enter*, or a press on a copy, pastes it into the window that had the
  keyboard. *Ctrl+Enter* pastes its text without the layout.
- *Ctrl+P* pins the chosen copy or unpins it. Once an arrow chose the
  copy, so does *P*, and *Delete* removes it; *Delete* removes it too while
  nothing is typed. A search can begin with any letter.
- A right press on a copy, or the Menu key, opens the menu with all of
  that, and with Copy, which makes it the last copy and pastes nothing.
- "Clear all" removes every copy but the pinned ones.

Removing a copy that is the last one also takes it off the clipboard,
if the program that made it has ended.

What is kept is in memory only. It is never written to a disk or to the
log, and it is gone when the person signs out. Two kinds of copies are
never kept, and the desktop is told no more of them than that they were
made:

- What a program marks as a secret, as password managers do and as the
  programs of the system do for a password.
- What an elevated program copied.

Such a copy also ends the one before it, so that nothing comes back in
its place. While the screen is locked, nothing is read and nothing is
pasted.

The desktop presses no key in an elevated window. The copy that was
picked is made, a notice says so, and *Ctrl+V* pastes it there. The
same goes where no window has the keyboard.

There is one clipboard: what is selected is not pasted with the middle
button. A program drags between its own windows. A drag carries nothing
to another program's window, which hears nothing of it.

# NOTIFICATIONS

The desktop shows the notifications *notifyd*(8) passes on, as those of
*notify-send*(1), as banners over the windows (ADR 0845): a box with an
icon, the name of the program that sent it, its title in bold and up
to three lines of its body.

In a graphical session with its taskbar the shell, *desktopd*(8), shows
them and keeps them in its center (*THE CENTER*). Its banners stand
beside the notification area, at the bottom right, or at the bottom left
in a language written from right to left: at most three, the newest
lowest. One whose sender asked for no time stays 6 seconds, or what
*notifications.timeout_seconds* says (*windowd.json*(5)), longer with
larger text or more time to react, and while the pointer or the keyboard
is in it. A critical one stays until it is answered. A banner has its
sender's buttons and its field for a reply, which has the keyboard from
a press in it. Its ✕, or a swipe, puts it into the center. While the
center is open none shows, and over a window that fills a screen only a
critical one does, unless that is switched off on the Notifications page
of *settings*(1). The first notifications of an app also ask *Keep
these?*: *Keep*, *Quietly*, which keeps them to the center, or *Turn
off* (ADR 1208). A right press on one offers its buttons, the same three
choices, *Remove* and *Remove all from this app*.

What follows is how the desktop shows them itself while no shell does, or
one that hangs.

Banners stack from a corner of the screen the pointer was on when the
first of them came, the newest nearest the corner: the top right corner
unless the person's settings name another (*windowd.json*(5)). At most
four notifications show at a time, fewer on a screen too low for four.
The others wait their turn, a critical one first. Of more than 64 that
wait, the one that waited longest and is not critical is dropped.

A banner goes when its time is over, when it is pressed on with the
pointer, or with *Super+Shift+N*, which closes all that show. Its time
is what its sender asked for, and 5 seconds, or what the settings say,
for one whose sender asked for none. A critical one, and one whose
sender asked for 0 seconds, stays until it is closed. Which show at all, by
the person's choices and do not disturb, is *notifyd*(8)'s to say;
*notifications*(1) lists them all.

A banner is not a window. It never has the keyboard, and a press on it
reaches no program. While one shows over a full-screen window, the
screen is drawn as always (*windowd*(1), *FULL SCREEN*).

A desktop shows its own person's notifications and the system's: those
whose sender the kernel says acted for the person's account or for
root's. Another person's program puts no words on this person's
screens. Those sent before the desktop started do not show.

# FILES BEING WORKED ON

*docd*(8) copies, moves and deletes for the person, whether or not a window
of Atlas is open. While it does, Atlas has a button on the taskbar, which
shows how far all of the work is. The desktop sends the person a
notification, unless a window of Atlas is in front and says it already,
when

- work that took 10 seconds or longer has ended, with *Open*, and with *Eject*
  for a drive that nothing uses any more;
- work has waited for 5 seconds for the person, as a drive is gone or a
  name is taken, until it goes on;
- work was cut off by a crash or a power cut, with *Go on* and *Leave it*.

Once a day for as long as the main disk is almost full, a notification says
how much room it has left and how much the Trash would give back, with *See
what uses space* and *Empty the Trash...*. The desktop deletes nothing by
itself.

# DRIVES AND PHONES

A drive, a disc, a phone or a camera that is plugged in is told of in a
notification, with *Open*, and for a phone with *Bring in photos*. On the page
_Drives and phones_ of *settings*(1) each kind can open in Atlas by itself
instead, a phone's photos can be offered to bring in, or nothing happens.
Nothing on them is ever run.

A window that opens by itself takes no keys: it opens behind the one that is
worked in, and its button on the taskbar calls until the person goes there.
While the screen is locked, the person is away or a window fills the screen,
nothing opens, and the notification is there afterwards.

# THE CENTER

The center stands beside the screen's edge over the taskbar, as high as the
screen. *Super+N*, a tap of four fingers, the clock, the bell and the marks
of the network, the volume and the battery open it; the same, *Esc*, a
press elsewhere or the Super menu closes it. From the top it has the quick
settings, the notifications and the month.

The notifications are listed by sender, the one with the newest first.
More than three of a sender are folded into one line with their number,
which a press unfolds. Over them a line says how many reminders passed
while you were away, until the center was closed or cleared. The ✕ of
one, or *Delete*, is done with it, and *Clear all* with all of them. The
month shows today's date; its arrows and the wheel go to other months,
and its menu goes back to today, copies the date and shows the week
numbers.

# QUICK SETTINGS

The tiles at the top of the center, which its gear chooses and orders; under
that choice *Notification settings* opens their page of *settings*(1):

*Do not disturb*
	On or off. Its arrow offers *On*, *For an hour*, *Until tomorrow
	morning* and *Off*.

*Night light*
	The screen tint, on or off (*SCREEN TINT*). While it is on and outside
	its hours, the tile says when it comes. Its arrow has how warm it is,
	and says its hours.

*Dark theme*
	The dark or the light scheme.

*Accessibility*
	Lists the magnifier, high contrast, large text, sticky keys and color
	filters. Turning high contrast or large text back gives the theme or
	the size that it took the place of. Where no color filter is chosen,
	the switch chooses the one for weak green and says so.

*Power mode*
	A press goes to the next of saver, balanced and full speed. Its arrow
	lists them and what uses the most power. Who may change it is
	*power-mode* of *session.toml*(5).

*Network*
	Lists each network card and WireGuard tunnel with its state and
	address. An administrator changes them with *network*(8).

A switch of a setting that the system's *windowd.json*(5) lists as fixed is
dimmed: "Set by this computer's administrator".

A tile that the computer cannot have does not show. The gear, or a tile's
menu, chooses the tiles and their order (*center.tiles*,
*desktop.json*(5)). Under the tiles are the volume, with its output, the
brightness where there is a backlight, and the battery with the time it has
left. The volume, the power mode and the eject of a volume are asked of
*sessiond*(8), which does them for the person in front alone (ADR 1209).

# STICKS, CARDS AND DISCS

A USB stick or disk, a memory card or a disc that is put in is mounted and
told of in a notification with *Open* and *Eject* (*volumed*(8)). While one
is there, its sign in the notification area lists them, each with its free
room, *Open*, which opens its folder in Atlas, and *Eject*. A
notification says when it can be pulled out, which programs still use it,
or that it is still being written, where that takes longer. A USB disk
with several volumes is ejected whole, from any of them.

# SCREEN READER

While the screen reader is on (*reader*(1)) or a braille display is
plugged in (*braille*(1)), the desktop is read to the person: the
window that takes the keyboard, the thing in it the keyboard is on,
what programs write in a terminal, the desktop's own lists and menus,
and each notification (ADR 0883). The desktop starts its reader,
*desktop-reader*(8), by itself and ends it when nothing reads.

The reader key, *Caps Lock* or *Insert*, makes the keys pressed while
it is held the reader's, which no program receives (*reader*(1),
*KEYS*). Pressed twice, it is the key itself.

A program's window is read by what the program says it holds
(*dukovo-accessibility*(7)). Of a window whose program says nothing,
its title is said.

# LARGER

Two things make what the desktop shows larger, and stay (ADR 0888).
The magnifier, below, shows a part of a screen larger for a while.

*look.size* in the person's settings (*windowd.json*(5), *LOOK*)
makes larger what the desktop draws itself: the title bars with their
buttons, the menus, the lists, the notifications and the tips, and the
words in them, by a third or by two thirds. What a program shows in
its window stays as large.

*Ctrl+Alt+Plus* and *Ctrl+Alt+Minus*, the keys that change the size of
a console's text, make everything on the screen the pointer is on
larger or smaller, the programs' windows too: the screen's scale goes
a quarter up or down, from 1 to 3. A window is as far across and down
the screen as it was and takes more of it, a window that filled the
screen fills it still, and a program is told the scale to draw for.
A window that was not moved meanwhile is where it was, to the point,
when the screen has the scale it had.
The scale is kept in the person's settings for that monitor, at
whatever plug it is. With the screen reader on, the scale is said.

# COLOR FILTERS

A color filter changes the colors of everything the desktop shows, on
every screen, and of the pointer (ADR 0887). The person chooses one in
their settings (*windowd.json*(5), *COLORS*): inverted, grayscale, both
together, or one of three that move apart the colors a person with
weak green, weak red or weak blue tells apart poorly. *Super+Ctrl+C*
turns the chosen filter on and off, and the choice is kept for the next
start. With the screen reader on, what the key did is said. With no
filter chosen the key changes nothing, and a notice says so.

The consoles are not filtered.

# SCREEN TINT

The screen tint makes the whites of every screen warmer, as a lamp's
light is, for the evening (ADR 1171). The person turns it on and sets
how warm it is in their settings (*windowd.json*(5), *TINT*), and may
give it hours, such as from nine in the evening to seven in the
morning, outside which it does not show. With a color filter on, the
tint is laid over what the filter shows.

# FINDING THE POINTER

With *pointer.locate* on in the person's settings (*windowd.json*(5),
*POINTER*), Ctrl pressed and let go with no other key shows where the
pointer is: rings close in on its tip for a little over half a second
(ADR 1172). They are drawn over everything else on the screen, and
with motion reduced one ring stays still around the tip instead. Ctrl
held for another key, a click, the wheel or a scroll on the touchpad
shows nothing. With sticky keys on, the tap shows the rings and holds
Ctrl for the next key as it does.

# MAGNIFIER

The magnifier shows a part of the screen larger, from a little more
than its size to sixteen times (ADRs 0886 and 0894). *Super+Plus*
turns it on, and then makes it larger a step at a time; *Super+Minus*
makes it smaller; Super held while the wheel turns does both; and
*Super+Esc* turns it off. How large it was is kept for the next time
and the next start. With the screen reader on, what a key did is said.

As the whole screen, it enlarges the screen the pointer is on about
the pointer, and that screen shows a part of itself. The part moves
when the pointer nears its edge, and goes to the thing the keyboard is
on, to the text cursor and to what the screen reader reads when one of
those moves; it then stays there until the pointer moves. The windows
are where they were and as large: only what shows of them changes. The
desktop's own frames, menus and notifications are drawn anew for the
size they show at, up to four times; what a program drew is enlarged.

*Super+Ctrl+M* makes the magnifier a lens, and the whole screen again.
The lens is a box around the pointer that shows what is under it
larger, while the rest of the screen stays as it is. It enlarges about
the pointer's tip: the thing under the tip in the lens is the thing a
press reaches. The lens follows the pointer alone.

The step, the lens's size, what the whole screen's part follows and
whether the enlarged picture is smoothed are the person's to set
(*windowd.json*(5), *MAGNIFIER*). A terminal says where its text cursor
is, and so does every app made with DukUI, which says where the
control with the keyboard is too (ADR 1170); a program that says
neither where the keyboard nor where the cursor is in its window
(*dukovo-accessibility*(7)) is followed by the pointer.

The consoles are not magnified.

# STICKY AND SLOW KEYS

Sticky keys are for a person who cannot hold two keys at once (ADR
0889). Shift, Ctrl, Alt or Super, pressed and let go alone, holds for
the next key: Ctrl and then C is Ctrl+C, and Super and then the left
arrow snaps the window to the left. Pressed twice, it holds until it
is pressed a third time, for several keys in a row. Shift pressed five
times turns sticky keys on, and off again; a notification says which,
and the choice is kept for the next start. With the screen reader on,
what a modifier does is said: "control", "control locked", "control
off".

With sticky keys on, Super pressed three times shows the list of
windows, as Super alone does without them: the three presses hold it,
lock it and let it go.

Slow keys are for a person who brushes keys on the way to the one
they mean. A key counts only once it has been held for a delay, 300
milliseconds unless set otherwise, and a key let go before that is
none, for a program and for the desktop's own keys alike.

Both go by the consoles' rules, and are on in the desktop when they
are on at the consoles (*accessibility.toml*(5)), unless the person's
settings say otherwise (*windowd.json*(5), *KEYBOARD*). The screen
reader's key is not sticky.

# MOUSE KEYS

With mouse keys the number pad moves the pointer and presses its
buttons, for a person who uses no mouse (ADR 0893). *Alt+Left
Shift+Num Lock* turns them on and off; a notification says which, and
the choice is kept for the next start. While they are on the pad's keys
reach no program, whatever Num Lock says, and numbers are typed on the
row above the letters.

*1* to *4*, *6* to *9*
	Move the pointer the way the key lies from the *5*. A tap moves it
	one point. A key held moves it on, slowly at first and faster the
	longer it is held; with Shift it stays slow, for fine work. Two
	keys held together move it along both.

*5*
	Clicks: presses the chosen button and lets it go.

*Plus*
	Clicks twice.

*0*
	Presses the chosen button and holds it, to drag.

*Period*
	Lets the held button go. So does *5*.

*Slash*, *Star*, *Minus*
	Choose the left, the middle or the right button. The left is
	chosen at first.

With the screen reader on, the button chosen is said, and "held" and
"let go". With Ctrl, Alt or Super held a key of the pad is a key like
any other, so *Super+Plus* of the pad still enlarges. How fast the
pointer goes is set in *windowd.json*(5), *KEYBOARD*.

# PASSWORDS AND QUESTIONS

No password is typed into a window, and no question about an app's
permission is answered in one (ADR 0846). When *elevate*(8) needs the
person's password for a command run in the desktop, or *bundled*(8)
asks whether an app may have a permission, *consoled*(8) asks, as it
does at a console: on the bottom line of the console the desktop
stands in, which the desktop covers.

consoled tells the desktop that a prompt waits there, and the desktop
shows a notice of its own, nearest the corner the notifications stack
from, in colors no notification has:

```
A password is asked for
Press [Ctrl] [Alt] [Delete] to type it at the system's own prompt.
```

For a question it says *An answer is asked for*, and *to give it at the
system's own prompt*. The notice is the desktop's: no program can send
it, a press on it does nothing, and it stays for as long as the prompt
waits.

*Ctrl+Alt+Delete* then shows the console with its prompt. No program is
told of that key, and none can keep the console from showing, so what
is typed next goes to consoled alone. When the prompt is answered, or
closed with *Esc*, the desktop shows again as it was, the notice gone.

What is asked for on a terminal that a program in the desktop made, as
a terminal window does, is asked for the same way. *elevate -v* asks
for the password once and unlocks elevate for that terminal, as at a
console.

An administrator may have consoled take no character of a password
until the key was pressed (*prompt.toml*(5)). In the desktop the key
is how the prompt is reached, so nothing changes there.

# THE SESSION

desktop draws nothing itself. It makes the sockets programs find the
desktop at, starts the window server, and starts _command_ once the
window server says the desktop is up (ADR 0847). It keeps what has to
outlast a window server: the sockets, and _command_.

When the window server ends and the person did not end the desktop,
desktop starts another in its place: when the window server is asked to
make way for a new one, as after an update (*SIGNALS*), and when a
signal or a fault of its own ended it, which desktop says on its
standard error. The sockets stayed open throughout, so a program finds
the new window server where the old one was. A program's connection
went with the old window server: one that connects again shows its
windows again, as *terminal*(1) does, whose shells run on meanwhile. A
bundle's program in its sandbox finds the new window server where it
found the old one too: *bundle*(1) brings its way to the desktop there.

The new window server puts back what the old one kept (ADR 0848): each
screen's row of desktops and which of them showed, where the snapped
windows' zones meet, both only while *windows.keep_desktops* is on
(*windowd.json*(5)), and, for 30 seconds from its start, the named
windows that were open (*windowd*(1), *WINDOWS' PLACES*). Such a window
shows on its desktop, at its place and size, maximized, snapped or
minimized as it was. A window that shows later is one the person
opened, and shows where they are. The old window server's last picture
stays on the screens until the new one's first, with no console
between.

A window server is started at most 3 times within 60 seconds. One that
ends again within them is not replaced: the desktop ends with status
1, and desktop says why.

Why a window server ended, and why the desktop did, are kept in the
system's log as well as said, and a fault of the window server's own
with them: *log desktop windowd* shows them to the person whose desktop
it was (*log*(1)).

When _command_ ends, desktop asks the window server to end, ends it
after 5 seconds if it has not, and ends with the command's status. A
desktop whose keeper is ended by SIGKILL leaves its window server
running, with nothing to start another.

The desktop also goes on while a service it depends on is away
(ADR 0849). When *consoled*(8) is started again under it, the desktop
keeps the screens and the keys, and asks the new consoled to stand in
its console again: *Ctrl+Alt+F1* to *F12* then work as before. When
*inputd*(8) is started again, the desktop hears the keyboards and
pointers it had until the new inputd hands them out anew, and devices
plugged in later are heard too. While *notifyd*(8) is away no
notification shows. Each is asked again a short time after it went,
and then at longer and longer times, up to a minute.

# THE GRAPHICAL SIGN-IN

Where *sessiond*(8) runs, which its socket,
_/system/live/sessiond/socket_, says (ADR 1137), *desktop* typed at a text
console without *--here* sends *sessiond* the line *show* and reads its
answer, a line. If *sessiond* shows the graphical sign-in, where the
person signs in or unlocks their session, desktop says

```
The graphical sign-in shows on the screen.
```

and ends with 0. If *sessiond* refuses, as for a program that is not in a
console's login session, desktop says why and ends with 1. A _command_
given without *--here* is not started: the person's graphical session
starts its own, as *--at-sign-in* has kept it.

*desktop --here* [_command_ [_argument_...]] stands in this console as
*desktop* does where *sessiond* does not run (ADR 0713), for development
and for a machine that has no *sessiond*. Where *sessiond* does not run,
*--here* changes nothing.

*desktop --signed-in* starts nothing and says nothing where *sessiond*
runs, as the person's graphical session starts their command.

# STARTUP APPS

When the desktop is up, the apps of *Open my apps again* start and then
your startup apps, one every 200 ms, behind the windows and without
taking the keyboard, none twice. An app that is gone or may not be
started is passed over. Where the list of the installed apps does not
come within 10 seconds, the startup apps of the system start, and the
others once it has come. An app that is uninstalled is taken from the
startup apps.

*Start it when I sign in* in an app's menu, or *Apps*, *Startup apps*
in *settings*(1), says which apps start. An app whose manifest says that it
can start by itself (*manifest.json*(5), *start*) is on that page with its
switch off, and on its own page; no app turns itself on. An installed app that
starts here gets the arguments that *start* has, such as for one that shows no
window at first. One that starts because it was open gets the arguments that it
always gets.

*Open my apps again* is on as built, and the dialogs that shut down and
start again show it. When the session signs out, from the desktop, from
the secure screen or as the computer restarts or shuts down, it notes
which apps have windows before any of them is asked to close, and starts
them at your next sign-in. A sign-out that you cancel counts for nothing,
and the next one notes what is open then. After a session that ended
without a sign-out, as when the computer lost its power, it asks first,
with *Open them* and *Not now*, so that an app that ends the desktop is
not started again and again.

A window server that is started again within your session, after a crash
or an update, is no sign-in, and no startup app starts a second time. Most
apps come back to it with their windows by themselves. Four seconds after
the desktop started, it asks in the same way about those that were open and
did not. An app that comes later leaves the question, which goes with the
last of them; where all are back, nothing is asked.

# AT SIGN-IN

A person may have their desktop start whenever they sign in at a
console of the machine (ADR 0850):

```
desktop --at-sign-in /users/ada/apps/editor
```

keeps the command, word by word, as *at_sign_in* in the person's own
settings file (*windowd.json*(5)), and says what is kept:

```
When you sign in at a console, the desktop starts with: /users/ada/apps/editor
```

*desktop --at-sign-in off* keeps none, and *desktop --at-sign-in* with
nothing after it only says what is kept. A command named *off* is given
by its path.

From then on the person's shell starts the desktop when they sign in
at a console, before its first prompt, by running *desktop --signed-in*
(*nukesh*(1)). When the desktop ends, the shell's prompt is there, and
*exit* signs the person out. The desktop is not started for a sign-in
elsewhere, as over *ssh*(1) or on a serial line, nor in a shell
started in the session later, nor in a desktop.

Whether a desktop starts is each person's own to say: *at_sign_in* in
the system's settings file sets it for nobody. It is off until a person
turns it on.

A desktop that starts at sign-in stands between a person and their
prompt, so it is not started where it would not show (ADR 0891), and
the person is told in a line, at their prompt:

- On a start without the desktop: the start menu's Troubleshooting
  entry *Start without the desktop (text consoles only)* starts the
  computer once with the kernel's word *no-desktop*
  (*dukovo-boot*(7)).
- After a sign-in at which the desktop did not come up. The window
  server tells desktop when its first frame is on a screen. When a
  desktop that a sign-in started ends because its window server was
  started 3 times and ended each time (*THE SESSION*), and none had
  shown a frame, desktop leaves a note,
  _~/.local/state/windowd/did-not-come-up_, and says so. While the
  note is there, the person's sign-in starts no desktop.

*desktop*, typed by hand, starts the desktop in both cases. Once a
desktop shows a frame, however it was started, the note is taken away,
and the next sign-in starts the desktop again. Removing the file does
the same.

# KEYS

These keys are the desktop's own and reach no program. They are as built:
*keys.changed* in *windowd.json*(5) gives one another key or none, and
*keys.own* gives keys to apps. The page *Shortcuts* of *settings*(1)
writes both. *Ctrl+Alt+Delete*, *Ctrl+Alt+F1* to
*Ctrl+Alt+F12*, *Super+Esc*, *Super+Shift+Esc*, *Ctrl+Alt+Shift+R* and the screen reader's
keys stay as they are,
and *Super* alone can only be turned off. A letter is the key that types it
in the keyboard's layout, or in the layout *us* where the layout has no such
letter.

*Alt+Tab*, *Alt+Shift+Tab*
	Goes to the window used before the one worked in, or with Shift to
	the one used longest ago, a minimized one too. As built it has the
	windows of the desktop that shows on each screen; _switcher_ in
	*desktop.json*(5) adds those of the other desktops, each named on its
	card, keeps to the screen the pointer is on, or leaves out the
	minimized ones. While Alt stays down
	the windows show, and each further press goes to the next, or with
	Shift to the one before. Letting go of Alt brings the chosen window to
	the front, on its desktop, and *Esc* changes nothing. As built these are
	the windows of the desktops that show, on every screen, with the
	minimized ones last; *switcher* in *desktop.json*(5) says which.

*Alt* with the key above Tab
	Does the same with the windows of the app worked in alone, in a
	graphical session with its shell. In any other the key is the
	program's that has the keyboard, and so are *Super+W*, *Super+Tab* and
	*Super+Space*.

*Super+W*, *Super+Shift+W*
	Shows every window side by side to choose from, or puts them back.
	With Shift held too, shows those of the app worked in. _spread_ in
	*desktop.json*(5) adds the minimized windows, dimmed, and takes the
	titles away.

*Super+Tab*
	Shows the desktops of the screen and the windows on the one that
	shows, or puts them back.

*Super+Space*
	Held, shows every window as an outline, so that the desktop is seen
	through them, until either key is let go.

*Super*
	Pressed and let go by itself, shows the Super menu in a graphical
	session. In one without its shell (*windowd.json*(5),
	*session.shell*), in a desktop started at a console, and while the
	shell does not answer, shows the list of windows to stay: the arrow
	keys choose, *Enter* takes the choice, and *Esc* or Super again puts
	the list away.

*Super+S*
	Shows the Super menu, or closes it.

*Super+X*
	Shows the menu of the Super button.

*Super+R*
	Shows the Run box, where a command is typed to run it.

*Super+I*
	Opens Settings, on the page used last (*settings*(1)).

*Super+V*
	Shows what was copied before, to paste it again (*CLIPBOARD*).

*Super+1* to *Super+9*
	Does what a press on the button of that number in the taskbar does.
	The keys are the digits' by their place in the row, whatever the
	layout types with them; the number pad's are not.

*Super+Shift+1* to *Super+Shift+9*
	Opens a new window of that button's app.

*Super+E*
	Opens a window of Atlas, the file manager, another one each time.

*Super+T*, *Super+B*
	Gives the keyboard to the taskbar's buttons; to the desktop's own
	notice, while one shows, and else to the notification area. These,
	*Super+S*, *Super+X*, *Super+R*, *Super+E*, *Super+I*, *Super+V*,
	*Super+N* and the digits are the program's that has the keyboard while
	no shell takes them.

*Super+D*
	Clears the desk: each window that shows, on every screen, slides past
	the nearest edge of its screen, leaves 12 points of itself there, and
	counts as minimized. A press on one of these edges brings all of them
	back, in the order they were and with the keyboard where it was, and
	so does *Super+D* while no window shows. A window that opens meanwhile
	leaves the others where they are, and the next *Super+D* clears it
	away too.

*Alt+F4*
	Asks the window worked in to close. In a graphical session with its
	taskbar, while no window has the keyboard, asks whether to shut the
	computer down.

*Alt+Space*
	Shows that window's menu. The arrow keys, or a line's first letter,
	choose a line, *Enter* takes it, and *Esc* puts the menu away. *Right*
	opens the menu of a line that has one, and *Left* closes that.

*Ctrl+`*
	Gives the keyboard to the terminal that shows in a window of an app,
	from that app. From the terminal it gives the app the keyboard back,
	and the terminal shows there no more: what runs in it goes on. In a
	window with no terminal in it the key is the app's own.

*Ctrl+F6*
	Gives the keyboard to that terminal, and back, and closes nothing.

*Print*, *Super+Shift+S*
	Has the screens stand still for you to mark what a picture is taken
	of: a part, a window or a whole screen (*windowd*(1), *PICTURES OF THE
	SCREEN*).

*Alt+Print*, *Super+Print*
	Takes a picture of the window worked in; of the screen the pointer is
	on.

*Super+Left*, *Super+Right*
	Snaps the window worked in to that half of its screen, and a window
	in a quarter to the same quarter of the other side. A window in a
	third goes to the next third that way.

*Super+Up*, *Super+Down*
	Go through a side's parts: from a half to its upper or lower
	quarter, and from a quarter back to the half. Up from an upper
	quarter maximizes the window, and down from a lower one has it as it
	was before it was snapped. A window that is not snapped is maximized
	by Up and minimized by Down; a maximized or a full-screen one is as
	it was at Down. A window in a third is maximized by Up and as it was
	at Down.

*Super+Z*
	Shows the layouts to snap the window worked in into (*SNAPPING*).

*Super+Shift+Left*, *Super+Shift+Right*
	Carries the window worked in to the screen before or after its own.

*Super+Ctrl+D*
	Makes a desktop after the one that shows on the screen the pointer
	is on, and shows it.

*Super+Ctrl+Left*, *Super+Ctrl+Right*, *Super+Ctrl+Shift+Left*, *Super+Ctrl+Shift+Right*
	Shows the desktop before or after it: its windows slide in from that
	side as the others go out at the other. With Shift held too, the
	window worked in goes along.

*Super+Ctrl+F4*
	Closes the desktop that shows: its windows go to the one before it,
	or to the one after for the first.

*Super+L*
	Asks for the screen to lock. Only a graphical session acts on it
	(*sessiond*(8)).

*Ctrl+Alt+T*
	Starts a terminal in the desktop.

The brightness keys
	Ask *sessiond*(8) for a step brighter or darker.

The volume keys, louder, quieter and mute
	Ask *sessiond*(8) to change the volume by 5 in a hundred, or to mute
	or unmute, in a graphical session, which shows the level on the
	screen. Elsewhere they are *audiod*(8)'s.

The sleep key
	Asks *sessiond*(8) to put the machine to sleep.

The touchpad key, *Super+Ctrl+F24*
	Turns the touchpads off, or on again (*windowd*(1), *TOUCHPADS*).

*Super+Ctrl+C*
	Turns the chosen color filter on, or off if it is on (*COLOR
	FILTERS*).

*Super+Ctrl+S*
	Turns the screen reader on, or off if it is on, in a session signed in
	at the screen (*session reader*, *session*(1)). In a desktop started
	at a console it does nothing: *reader*(1) turns the reader on there.

*Ctrl+Alt+Plus*, *Ctrl+Alt+Minus*
	Makes everything on the screen the pointer is on larger; smaller
	(*LARGER*). The plus and the minus of the number pad do the same.

*Super+Plus*, *Super+Minus*
	Turns the magnifier on, or makes it larger if it is on; makes it
	smaller (*MAGNIFIER*). The plus and the minus of the number pad do
	the same, and so does Super held while the wheel turns.

*Super+Esc*
	Turns the magnifier off.

*Ctrl+Alt+Shift+R*
	Puts the screens back as they were before the last change of the
	session, for a screen that shows nothing (*windowd.json*(5),
	*SCREENS*). With no change to put back, every screen shows as it is
	built: turned no way, and at its own size and scale. For five seconds
	after the screens went back, while a monitor may not show it yet, the
	keys do nothing more. While a change waits to be kept, *Esc* does the
	same as the first.

*Super+N*
	Opens the center with the notifications, or puts it away. So does a
	tap of four fingers on the touchpad.

*Super+Shift+N*
	Closes the notifications that the desktop shows itself
	(*NOTIFICATIONS*).

*Super+A*
	Sends the keyboard to the card that asks you something, and back
	(*windowd*(1), *CARDS*). With no card, sends it to the small picture of
	the screen that was just taken, and back (*windowd*(1), *PICTURES OF THE
	SCREEN*). With neither, lists what AI clients do now, as a press on the
	mark that names one does (*windowd*(1), *AI CLIENTS*).

*Super+Shift+Esc*
	Stops all that AI clients do for you, and has them do nothing more
	until you let them go on (*windowd*(1), *AI CLIENTS*). It works in
	every program and on a locked screen, and cannot be changed.

*Shift* five times
	Turns sticky keys on, or off if they are on (*STICKY AND SLOW
	KEYS*).

*Alt+Left Shift+Num Lock*
	Turns mouse keys on, or off if they are on (*MOUSE KEYS*).

*Super+Ctrl+M*
	Makes the magnifier a lens around the pointer, or the whole screen
	again, while it is on.

*Ctrl+Alt+F1* to *Ctrl+Alt+F12*
	Shows the console of that number, as Alt and the key do at a console
	(*consoled*(8)). The desktop stands in the console it was started
	at, and that console's key shows the desktop again, as it was. The
	programs in it go on meanwhile and read no key.

*Ctrl+Alt+Backspace*
	Ends the desktop. _command_ is asked to end (SIGTERM).

*Ctrl+Alt+Delete*
	The secure attention key, which the kernel gives to consoled alone
	(*consoled*(8)). When a password or a question waits, consoled's
	prompt shows over the desktop, and the desktop shows again once it
	is answered or closed (*PASSWORDS AND QUESTIONS*). Otherwise
	consoled's menu shows, and *Esc* there shows the desktop again.

While the Super menu is open, these are its own:

*Up*, *Down*, *Page Up*, *Page Down*
	Move through what the menu shows or what a search found.

*Left*, *Right*, *Home*, *End*
	Move within a row, where the keyboard is not in the search field.

*Tab*, *Shift+Tab*
	Go to the next part of the menu, or the one before: the search
	field, the apps, what can be done with the app shown large, the
	places and, in a search, the groups.

*Enter*
	Opens what is chosen, or copies the result of a sum.

*Ctrl+Enter*
	Opens a new window of the app.

*Ctrl+Shift+Enter*
	Starts the app as the administrator, where it can be.

*Esc*
	Goes one step back, from a search, *All apps* or *App details*, and
	at the top closes the menu.

The keys type in the layout of the consoles (*keymap*(1)).

# OPTIONS

*--here*
	Stands in this console, with _command_ if one follows, even where
	*sessiond* runs (*THE GRAPHICAL SIGN-IN*).

*--at-sign-in* [_command_ [_argument_...] | *off*]
	Keeps _command_ as what the person's desktop starts with when they
	sign in at a console, or with *off* keeps none, and says what is
	kept. With nothing after it, only says it (*AT SIGN-IN*).

*--signed-in*
	Starts the desktop with the command *--at-sign-in* kept, and stays
	until it ends, as the person's shell does when they sign in at a
	console. It starts nothing, says nothing and ends with 0 where
	*sessiond* runs, where no command is kept, away from a console's session (_XDG_VTNR_ is not
	set), and in a desktop (_WAYLAND_DISPLAY_ is set). On a start
	without the desktop, and after a sign-in at which the desktop did
	not come up, it starts nothing, says so in a line and ends with 0
	(*AT SIGN-IN*).

*--*
	What follows is _command_, though it start with a dash.

*-h*, *--help*
	Says how desktop is used.

*--version*
	Says which release of Dukovo this desktop is of.

# ENVIRONMENT

desktop starts _command_ with its own environment and two variables
set:

*WAYLAND_DISPLAY*
	The name of the desktop's socket, _wayland-0_ for a person's first
	desktop.

*XDG_RUNTIME_DIR*
	The folder the socket is in. It is the folder desktop's own
	environment names with this variable, if it is the person's own and
	no one else can open it, and otherwise _/tmp/runtime-N_ for the
	person of number _N_, which desktop makes.

# FILES

_~/.config/windowd.json_
	The person's settings, the command at sign-in among them
	(*windowd.json*(5)).

_~/.local/state/windowd/did-not-come-up_
	The note of a desktop that a sign-in started and that did not come
	up. While it is there, a sign-in starts no desktop (*AT SIGN-IN*).

# SIGNALS

Sent to desktop, as by *pkill*(1) with its name:

*SIGUSR1*
	The desktop reads its settings again (*windowd.json*(5)), which it
	does by itself when a settings file changes, and the theme and the
	pointers they name.

*SIGUSR2*
	The window server ends and another is started in its place, which
	puts the windows back (*THE SESSION*): as after an update of
	windowd.

*SIGTERM*, *SIGHUP*, *SIGINT*
	End the desktop.

# EXIT STATUS

The exit status of _command_ if the desktop ended because it did, and
128 more than a signal's number if a signal ended it, as a shell says
it. 0 if Ctrl+Alt+Backspace or a signal (SIGTERM, SIGHUP, SIGINT) ended
the desktop. 1, with the reason, if the desktop could not start or go
on: the screens were not lent, _command_ could not be started, no
screen is left, or the window server did not stay up (*THE SESSION*).
Where *sessiond* runs and *--here* is not given, 0 once *sessiond* shows
the graphical sign-in, and 1 with its reason if it refuses or cannot be
reached.

With *--at-sign-in*, 0, or 1 with the reason if the settings file could
not be read or written. With *--signed-in*, the status of the desktop
it started, and 0 if it started none.

# EXAMPLES

The desktop with one program in it, which ends when the program does:

```
desktop /users/ada/apps/editor notes.txt
```

Have the desktop start with a program at every sign-in at a console,
see what is set, and turn it off again:

```
desktop --at-sign-in /users/ada/apps/editor
desktop --at-sign-in
desktop --at-sign-in off
```

Start the window server again, as after an update, with the windows
put back:

```
pkill -USR2 -x desktop
```

The desktop with the terminal in it:

```
desktop terminal
```

# SEE ALSO

*windowd*(1), *windowd.json*(5), *windowd-theme*(5), *desktopd*(8),
*desktop.json*(5), *launchers*(5), *session*(1), *terminal*(1),
*bundle*(1), *manifest.json*(5), *reader*(1), *braille*(1),
*desktop-reader*(8), *dukovo-accessibility*(7),
*notify-send*(1), *notifications*(1), *nukesh*(1), *elevate*(8),
*consoled*(8), *sessiond*(8), *prompt.toml*(5), *inputd*(8), *notifyd*(8), *keymap*(1),
*log*(1), *dukovo-boot*(7), *radix-display*(2)
