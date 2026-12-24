# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### What the desktop's panels say.

## The taskbar

super-menu = Super menu
# What a tip names, with the keys that do it, such as Super+D.
with-keys = { $name }, { $keys }
more-apps = More apps
show-desktop = Show the desktop

# The button of an app that runs as the administrator.
app-elevated = { $app } as administrator
app-windows = { $count ->
    [one] { $app }, 1 window
   *[other] { $app }, { $count } windows
}
app-starting = { $app }, starting
# The button of one window, where each has its own.
app-window = { $title }, { $app }
app-attention = { $app }, wants your attention
# A program that gave itself no name.
a-program = Program
# The menu of an empty part of it.
lock-taskbar = Lock the taskbar
hide-taskbar = Hide it until I need it
taskbar-settings = Taskbar settings
choose-icons = Choose which icons show...
hidden-icons = Hidden icons
settings = Settings
super-menu-settings = Super menu settings

## The notification area

network-on = Connected by cable, { $address }
network-waits = Cable plugged in, no address yet
network-off = Not connected
volume = Volume { $percent }%
volume-muted = Sound muted

## The clock

# What the screen reader calls it: "9:41 AM, Wednesday, December 23, 2026".
clock = { $time }, { $date }
clock-tip = { $date }, week { $week }
# Its menu.
show-date = Show the date
show-seconds = Show seconds
copy-time = Copy the date and time

## The Super menu

search = Search
search-hint = Type to search apps, settings and windows
search-stays = Searching only this computer. Nothing leaves it.
all-apps = All apps
back = Back
pinned = Pinned
pinned-empty = Drag an app here to keep it.
recent = Recent
recent-empty = Apps you open show here.
new = New
# What the screen reader calls an app that came since the menu last was open,
# and one in "Recent" with how long ago that was.
app-new = { $app }, new
app-recent = { $app }, { $when }
# What the screen reader calls a letter that goes to its apps.
jump-to = Apps under { $letter }
account = { $name }, account
help = Help
lock = Lock
switch-user = Switch user
sign-out = Sign out
sleep = Sleep
restart = Restart
shut-down = Shut down
# The arrow beside the power button.
power-menu = More ways to leave

# The results of a search, by kind. The headings are in capitals.
all-groups = All
apps = Apps
windows = Windows
actions = Actions
best-match = Best match
open-windows = Open windows
apps-heading = APPS
actions-heading = ACTIONS
best-match-heading = BEST MATCH
open-windows-heading = OPEN WINDOWS
nothing-found = Nothing here is called that.
result = { $name }, { $kind }
an-app = App
an-app-of-version = App · { $version }
a-window = Window
dark-on = On. Enter turns it off
dark-off = Off. Enter turns it on
sum-hint = Enter copies it
copied = Copied

# What is known of an app.
app-details = App details
# What the screen reader says as the details of an app come to show.
details-of = { $app }, app details
publisher = Publisher
the-system = The system
version = Version
installed-for = Installed for
for-everyone = Everyone on this computer
for-you = You
size = Size
permissions = What it can do
no-permissions = Nothing outside its own folder

## The menus of a right press

open = Open
run-as-administrator = Run as administrator
pin-to-menu = Pin to Super menu
unpin-from-menu = Unpin from Super menu
pin-to-taskbar = Pin to the taskbar
unpin-from-taskbar = Unpin from the taskbar
uninstall-line = Uninstall...
# The line of an app that runs from its developer's folder and was never
# installed.
remove-developed-line = Remove it...
new-window = New window
forget = Remove from this list
clear-list = Clear the list
show-pinned = Show pinned
show-recent = Show recent
show-all = Show all apps
add-program = Add a program...
show-window = Show
close-windows = { $count ->
    [one] Close window
    [2] Close both windows
   *[other] Close all { $count } windows
}
logs = Logs
network = Network
disks = Disks
terminal = Terminal
terminal-as-administrator = Terminal as administrator
desktop = Desktop
leave = Shut down or sign out

power-options = Power options
run-line = Run...
change = Change...
remove = Remove

## The Run box

run = Run
# What the screen reader calls its field, and what is in it while it is empty.
run-field = Command
run-hint = Type a command, an app or a folder
run-in-terminal = Run in a terminal
add-to-menu = Add to Super menu
added = Added.
change-it = Change it
run-not-there = There is no program called { $program }.
run-not-elevated = { $app } cannot run as administrator.
run-own-window = { $app } opens its own window, and does not run in a terminal.
run-open = A { $quote } is not closed.
run-shell = This box starts one program, and gives it the words behind its name. For |, >, $ and the like, open a terminal.

## What was copied

copies-field = Find a copy
copies-paste = Paste
copies-paste-plain = Paste as plain text
copies-copy = Copy
copies-pin = Pin
copies-unpin = Unpin
copies-remove = Remove
copies-clear = Clear all
copies-keys = Enter pastes · Ctrl+Enter as plain text · Ctrl+P pins · Delete removes
copies-pinned = Pinned until you sign out
copies-left-out = Something was left out: it is secret
copies-left-out-why = It was marked secret, as a password is, or was copied in a program that runs as the administrator.
# Under a copy: the app it is from, or what it is, and when.
copies-from = { $app } · { $when }
copies-rich = Text with a layout
copies-picture = Picture, { $width } × { $height }
copies-unseen = This picture cannot be shown.
copies-files = { $more ->
    [0] Files: { $names }
   *[other] Files: { $names } and { $more } more
}
copies-more = and { $count } more
# What the screen reader says of a copy.
copies-row = { $what }, from { $app }, { $when }
copies-row-plain = { $what }, { $when }
copies-row-pinned = { $row }, pinned
copies-is-pinned = Pinned
copies-is-unpinned = Unpinned
copies-is-removed = Removed
copies-none = What you copy from now on shows here.
copies-not-found = No copy has these words.
copies-first = Paste what you copied before
copies-first-says = This desktop can keep a list of what you copy, for you to pick from here.
copies-first-stays = The list is in memory only. It is gone when you sign out, it is never written to the disk and never sent. What is marked secret, such as a password, never gets into it.
copies-turn-on = Turn it on
copies-fixed = It is turned off for everyone on this computer.
copies-elevated = The copy is made, but nothing is pasted for you into a window of the administrator. Press Ctrl+V to paste it there.
copies-no-window = The copy is made. Press Ctrl+V where you want it.

## The dialogs

cancel = Cancel
close = Close

# Before everyone's work ends.
shut-down-asks = Shut down this computer?
restart-asks = Restart this computer?
leave-says = Your apps are asked to save first. Nothing is lost without asking you.

uninstall = Uninstall
uninstall-asks = Uninstall { $app }?
others-go = This also removes { $apps }.
app-takes = It takes { $size } with your settings and data.
data-asks = Your settings and data of it
data-keep = Keep its settings and data
data-delete = Delete them too. This cannot be undone.
everyones-goes = Everyone on this computer has it, and it goes for all of them. Each person's settings and data stay.
again = To have it again, run: bundle install { $bundle }
still-open = { $app } is still open. It is removed once you have closed it.
removing = Removing it…
administrator-asked = An administrator's password is asked for first.
removed = { $app } was removed

# The same for an app that runs from its developer's folder. Without the size
# of its data, or the folder, the words leave it out.
remove-developed-asks = Remove { $app }?
remove-it = Remove it
developed-goes = Its own data ({ $size }) and your answers to its questions go.
developed-goes-unmeasured = Its own data and your answers to its questions go.
developed-stays = The folder { $folder } stays as it is, and `dukovo run` brings the app back.
developed-stays-somewhere = Its folder stays as it is, and `dukovo run` brings the app back.

## The notices

notice-of = Dukovo
begin = Press the Super key to begin
begin-says = It is between Ctrl and Alt. The round button in the corner opens the same menu.
# For who has no Super key that opens the menu.
begin-button = Press the round button in the corner to begin
key-control = Ctrl
key-alt = Alt
moved = Your desktop has a taskbar and a menu now
moved-super = opens the Super menu. It used to list your windows.
moved-switch = lists your windows, as before.
moved-overview = shows every window side by side.
moved-rest = Everything you set is as it was.
see-keys = See every key
not-done = That did not work
own-removed = It is no longer in the Super menu or on the taskbar.
undo = Undo
# What the screen reader says after a notice: what gives it the keyboard.
notice-key = { $keys } goes to this notice.

## Why something was not done

session-refused = { $what }: { $why }
session-closed = { $what }: the sign-in service closed without an answer.
session-silent = { $what }: the sign-in service did not answer.
session-gone = { $what }: the sign-in service is not running.
apps-silent = The app service did not answer: { $why }.
apps-unread = The app service gave no answer that can be read.
administrator-not-asked = The administrator could not be asked: { $why }.
administrator-refused = The administrator did not allow it.
setting-fixed = { $name } is set for everyone in { $file } and cannot be changed.
no-pin = This app cannot be pinned.
own-full = No more than { $most } launchers of your own are kept.
pins-full = No more than { $most } apps can be pinned there.

## What starts at a sign-in

# A line of an app's menu, ticked when it is so.
start-at-sign-in = Start it when I sign in
startup-full = No more than { $most } apps start when you sign in.
# A switch of the dialogs that shut down and start again.
open-again-switch = Open my apps again
# The notice after a session that ended without a sign-out.
open-again-asks = Open your apps again?
open-again-says = The desktop ended before you signed out. These apps were open: { $apps }.
open-them = Open them
not-now = Not now

## Places of the Super menu, and what Settings has in its search

remove-from-menu = Remove from Super menu
choose-places = Choose places...
settings-heading = SETTINGS
# What the screen reader calls a page of Settings that a search found.
result-setting = { $name }, in Settings

## Edit this menu

edit-menu = Edit this menu
# One line that stands for the tasks of whichever app.
own-tasks = The app's own tasks
line-shown = shown
line-hidden = hidden
put-back = Put back
done = Done
