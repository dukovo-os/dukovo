# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### What the desktop's panels say.

## The taskbar

super-menu = Super menu
super-menu-tip = { super-menu }, Super
more-apps = More apps
show-desktop = Show the desktop
show-desktop-tip = { show-desktop }, Super+D

# The button of an app that runs as the administrator.
app-elevated = { $app } as administrator
app-windows = { $count ->
    [one] { $app }, 1 window
   *[other] { $app }, { $count } windows
}
app-starting = { $app }, starting
app-attention = { $app }, wants your attention
app-progress = { $app }, { $percent } percent done
app-paused = { $app }, paused at { $percent } percent
app-failed = { $app }, failed at { $percent } percent
app-busy = { $app }, busy
app-badge = { $app }, { $count } waiting
badge-more = { $most }+
# Windows that were laid side by side, by the names of their apps.
group-two = { $first } and { $second }
group-more = { $first }, { $second } and { $count } more
window-group = { $count ->
    [one] { $names }, group of { $count } window
   *[other] { $names }, group of { $count } windows
}
# Its tip, with the keys that press it.
app-tip = { $app }, Super+{ $number }
# A program that gave itself no name.
a-program = Program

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

## The Super menu

search = Search
search-hint = Type to search apps and windows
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
forget = Remove from this list
clear-list = Clear the list
show-pinned = Show pinned
show-recent = Show recent
show-all = Show all apps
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

## The notices

notice-of = Dukovo
begin = Press the Super key to begin
begin-says = It is between Ctrl and Alt. The round button in the corner opens the same menu.
key-control = Ctrl
key-alt = Alt
moved = Your desktop has a taskbar and a menu now
moved-super = opens the Super menu. It used to list your windows.
moved-switch = lists your windows, as before.
moved-overview = shows every window side by side.
moved-rest = Everything you set is as it was.
see-keys = See every key
not-done = That did not work
# What the screen reader says after a notice: what gives it the keyboard.
notice-key = Super+B goes to this notice.

## Alt+Tab and Spread

windows-list = Windows
# What the screen reader calls a window, with its app.
window-name = { $title }, { $app }
window-minimized = { $name }, minimized
window-stuck = { $name }, not answering
window-stuck-title = { $title } (not answering)
window-private = { $name }, contents hidden
# What stands in place of a window's picture.
minimized = Minimized
contents-hidden = Contents hidden
spread-field = Type to find a window
spread-count = { $found } of { $all }
spread-found = { $count ->
    [one] 1 window
   *[other] { $count } windows
}
# What the screen reader says of what is typed in Spread: how many windows it
# finds, and which one Enter would show.
spread-chosen = { $found }, Enter shows { $window }
no-windows = No windows are open
# Over what an app offers, in the menu of its button on the taskbar.
tasks = Tasks

## The overview of the desktops

desktops-list = Desktops
desktop-number = Desktop { $number }
new-desktop = New desktop
close-desktop = Close desktop
# What the screen reader calls a desktop.
desktop-item = { $name }, { $count ->
    [one] 1 window
   *[other] { $count } windows
}
desktop-present = { $desktop }, present
desktop-name-field = Name of the desktop
go-to-it = Go to it
name-it = Name it...
move-left = Move it left
move-right = Move it right
close-it = Close it
# The taskbar's desktops button and its menu.
desktops-tip = { $name }, Super+Tab
desktops-of = { $shown } of { $count }
name-this-one = Name this one...
close-this-one = Close this one
every-desktop = See every desktop
every-window = See every window
arrange-windows = Arrange the windows
lay-halves = Side by side
lay-two-thirds = Two thirds and one third
lay-columns = Three columns
lay-quarters = Quarters
lay-stacked = One large, two stacked
lay-middle = A quarter, a half and a quarter
put-them-back = Put them back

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
pins-full = No more than { $most } apps can be pinned there.
icons-full = No more than { $most } apps can be on the desktop.

## The icons on the desktop and their menus.

add-to-desktop = Add to the desktop
remove-from-desktop = Remove from the desktop
rename = Rename
view = View
icons-large = Large icons
icons-medium = Medium icons
icons-small = Small icons
line-up = Line up on a grid
arrange-by-itself = Arrange by itself
show-icons = Show icons on the desktop
sort-by = Sort by
sort-by-name = Name
sort-by-kind = Kind
new-on-desktop = New
app-or-program = App or program...
open-in-terminal = Open in Terminal
desktop-list = Desktop
removed-from-desktop = Removed from the desktop
removed-said = Removed from the desktop. Press Ctrl+Z to undo.
undo = Undo
choose-an-app = Choose an app
type-to-find-an-app = Type to find an app
on-the-desktop = On the desktop
add = Add
name-of-icon = Name
app-on-the-desktop = { $app }, on the desktop
