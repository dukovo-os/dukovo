# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### What the desktop's panels say.

## The taskbar

super-menu = Super menu
# What the screen reader calls the taskbar.
taskbar = Taskbar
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
# A program that gave itself no name.
a-program = Program
# The menu of an empty part of it.
lock-taskbar = Lock the taskbar
hide-taskbar = Hide it until I need it
taskbar-settings = Taskbar settings
choose-icons = Choose which icons show...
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

## The signs' menus

address-copy = Copy the address
network-status = Network status
play-on = Play sound on
what-uses-power = What uses power
hidden-signs = Hidden icons
only-says = This line says how it is.

## The Super menu

search = Search
search-hint = Type to search apps, files, settings and windows
search-stays = Searching only this computer. Nothing leaves it.
all-apps = All apps
back = Back
pinned = Pinned
pinned-empty = Drag an app here to keep it.
recent = Recent
recent-empty = What you open shows here.
# Beside "Recent", which goes to the files that were used lately in Atlas.
more = More
more-recent = More recent files
new = New
# What the screen reader calls an app that came since the menu last was open,
# and one in "Recent" with how long ago that was.
app-new = { $app }, new
app-recent = { $app }, { $when }
file-recent = { $file }, { $when }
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
files = Files
actions = Actions
best-match = Best match
open-windows = Open windows
apps-heading = APPS
files-heading = FILES
actions-heading = ACTIONS
best-match-heading = BEST MATCH
open-windows-heading = OPEN WINDOWS
nothing-found = Nothing here is called that.
result = { $name }, { $kind }
an-app = App
an-app-of-version = App · { $version }
a-window = Window
# Under the name of a file that a search found: a folder in a folder, why it was
# found if not by its name, and for the best match what it is and where.
way = { $above } › { $below }
has-inside = has “{ $words }” inside
kind-in = { $kind } in { $folder }
# The last line of the files that were found, which opens Atlas's search.
all-files-with = All files with “{ $words }”
in-atlas = in Atlas
# The same where the search did not look at everything that may fit.
in-atlas-not-all = Not everything was looked at · in Atlas
# What is said of a file or folder that shows large.
folder-holds = { $count ->
    [1] { $kind } · 1 item, { $size }
   *[other] { $kind } · { $count } items, { $size }
}
file-of-size = { $kind } · { $size }
changed-when = Changed { $when }
dark-on = On. Enter turns it off
dark-off = Off. Enter turns it on
sum-hint = Enter copies it
run-as-command = Run it as a command
in-a-terminal = In a terminal
copied = Copied

# What is known of an app.
app-details = App details
# What the screen reader says as the details of an app come to show.
details-of = { $app }, app details
publisher = Publisher
# The app that added this one, such as the browser a web app is of.
added-by = Added by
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
# The lines of an app that runs from its developer's folder and was never
# installed. The first opens that folder in Atlas.
show-its-folder = Show its folder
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

# What the screen reader calls the list.
copies-list = What you copied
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
copies-pins-full = No more can be pinned: nothing new would be kept. Unpin one first.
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
update-and-restart = Update and restart
update-restart-asks = Update and restart this computer?
leave-says = Your apps are asked to save first. Nothing is lost without asking you.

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

## Alt+Tab and Spread

windows-list = Windows
# What the screen reader calls a window, with its app.
window-name = { $title }, { $app }
window-minimized = { $name }, minimized
window-paused = { $name }, paused
window-paused-title = { $title } (paused)
window-stuck = { $name }, not answering
window-stuck-title = { $title } (not answering)
window-private = { $name }, contents hidden
window-edited = { $name }, not saved yet
# What the previews say of a window that shows something not saved: the dot
# before its title, and the words under its picture.
window-edited-title = • { $title }
not-saved-yet = Not saved yet
# What stands in place of a window's picture.
minimized = Minimized
window-on-desktop = { $window }, { $desktop }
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
# A file in the menu of an app that had two of the same name lately.
recent-file-in = { $file } in { $folder }
# The list of the file manager's button on the taskbar.
pinned-folders = Pinned
recent-folders = Recent folders
show-running-work = Show running work
# Asks before it does.
empty-the-trash = Empty the Trash...
new-window = New window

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
change-its-wallpaper = Change its wallpaper...
move-left = Move it left
move-right = Move it right
close-it = Close it
# The taskbar's desktops button and its menu.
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
setting-fixed = { $name } is set for everyone in { $file } and cannot be changed.
no-pin = This app cannot be pinned.
own-full = No more than { $most } launchers of your own are kept.
pins-full = No more than { $most } apps can be pinned there.
icons-full = No more than { $most } apps can be on the desktop.

## The icons on the desktop and their menus.

add-to-desktop = Add to the desktop
remove-from-desktop = Remove from the desktop
rename-the-drive = Rename the drive...
properties = Properties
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
sort-by-changed = Date changed
sort-by-kind = Kind
sort-by-size = Size
new-on-desktop = New
app-or-program = App or program...
open-in-terminal = Open in Terminal
open-in-atlas = Open in Atlas
open-with-app = Open with { $app }
pin-to-atlas = Pin to Atlas
change-wallpaper = Change wallpaper...
display-settings = Display settings
desktop-settings = Desktop settings
theme-settings = Theme settings
accessibility-settings = Accessibility settings
look-through = Rest here to look through
notification-settings = Notification settings
desktop-list = Desktop
removed-from-desktop = Removed from the desktop
atlas-not-started = Atlas could not be started: { $why }
removed-said = Removed from the desktop. Press Ctrl+Z to undo.
choose-an-app = Choose an app
type-to-find-an-app = Type to find an app
on-the-desktop = On the desktop
add = Add
name-of-icon = Name
app-on-the-desktop = { $app }, on the desktop

## The quick settings

do-not-disturb = Do not disturb
night-light = Night light
night-light-at = At { $time }
dark-theme = Dark theme
accessibility = Accessibility
options = Options
power-mode = Power mode
power-saver = Saver
power-balanced = Balanced
power-full = Full speed
power-managed = An administrator chose { $profile }.
high-contrast = High contrast
larger-text = Larger text
sticky-keys = Sticky keys
magnifier = Magnifier
color-filters = Color filters
filter-weak-green = Red and green, weak green
filter-chosen = Color filter: { $name }.
fixed = Set by this computer's administrator
on = On
off = Off
connected = Connected
not-connected = Not connected
sound-volume = Volume
brightness = Brightness
mute = Mute
output = Output
network-change = Changes are made in the terminal, with: network
warmth = Warmth
warmth-less = Less
warmth-medium = Medium
warmth-more = More
night-hours = From { $from } to { $to }
night-no-hours = On until you turn it off
reader-change = The screen reader is turned on with: reader on
choose-tiles = Choose tiles...
tiles-title = Choose tiles
take-tile-off = Take this tile off
move-up = Move { $name } up
move-down = Move { $name } down
more-of = { $name }: more
card-up = Connected
card-down = Not connected
tunnel-name = WireGuard { $name }
using-power = Using the most power
using-power-in = { $name } in { $folder }
counting = Counting...
copy-date = Copy the date
show-week-numbers = Show week numbers
go-to-today-line = Go to today
week-of-year = Week { $week }

## Volumes

usb = Sticks and cards
eject = Eject
volume-room = { $free } free of { $all }

## The mark of the apps that see the screen

captures = { $count ->
    [one] An app sees your screen
   *[other] { $count } apps see your screen
}
# One app in the list that the mark opens. The title is a window's.
capture-window = { $app } sees “{ $title }”
capture-untitled = { $app } sees a window
capture-whole-screen = { $app } sees the whole screen
# Of several screens, by its number.
capture-screen = { $app } sees screen { $place }
# Several windows or screens.
capture-things = { $count ->
    [one] { $app } sees one thing
   *[other] { $app } sees { $count } things
}
captures-list = What apps see of the screen
capture-stop = Stop
capture-stop-of = Stop: { $says }

## The bar of a picture of the screen

# What the screen reader says as the bar opens.
shot-bar = Take a picture of the screen
shot-of = What the picture is of
shot-area = Area
shot-window = Window
shot-screen = Screen
shot-how = How it is taken
shot-at-once = At once
shot-after = { $seconds ->
    [one] After one second
   *[other] After { $seconds } seconds
}
# Whether the pointer is in the picture.
shot-pointer = Pointer
# Whether a window has its shadow in the picture.
shot-shadow = Shadow
shot-take = Take it
shot-settings = Settings for pictures of the screen
shot-area-hint = { $seconds ->
    [0] Letting go takes it. Hold Alt to set the edges first · Arrows move by one dot · Esc leaves
   *[other] Letting go takes it after { $seconds } seconds. Hold Alt to set the edges first · Arrows move by one dot · Esc leaves
}
shot-area-stays-hint = Drag a frame and pull its edges, then press Enter · Arrows move by one dot · Esc leaves
shot-window-hint = { $seconds ->
    [0] A press takes the window under the pointer · Esc leaves
   *[other] A press takes the window under the pointer after { $seconds } seconds · Esc leaves
}
shot-screen-hint = { $seconds ->
    [0] A press takes the screen with the pointer · Esc leaves
   *[other] A press takes the screen with the pointer after { $seconds } seconds · Esc leaves
}

## The small picture of the one that was taken

# What the screen reader calls the panel that it stands in.
shot-small = The last picture of the screen
shot-copied = On the clipboard
# The folder is the one that the person saves these pictures in.
shot-then = Press to open it, or drag it anywhere. Then it goes to { $folder }.
# What the screen reader says of the small picture.
shot-taken = Picture of the screen, { $width } by { $height } pixels
shot-open = Open the picture
shot-open-with = Open with
shot-open-with-other = Choose another app...
shot-save-as = Save as...
shot-trash = Move to Trash

## The AI clients' mark

ai-acting = { $count ->
    [one] { $name } is acting
   *[other] { $name } and others are acting, { $count } in all
}
output-is = Output: { $name }
percent = { $percent }%
go-to-today = { $month }, back to today
month-before = The month before
month-after = The month after
unmute = Unmute
list-open = Open
# What the screen reader calls the list of drives and sticks.
volumes = Drives
open-volume = Open { $name }
eject-volume = Eject { $name }

# The banners and the center.
notifications = Notifications
keep-asks = Keep these?
keep = Keep
quietly = Quietly
turn-off = Turn off
from-app = From { $app }
from-system = From the system
show-banners = Show banners
show-quietly = Quietly, in the center only
remove-note = Remove
remove-all-of-app = Remove all from this app
clear-all = Clear all
no-new = No new notifications
dismiss = Dismiss
dismiss-of = Dismiss { $title }
send = Send
reply-to = Reply
and-more = and { $count } more
reminders-passed = { $count ->
    [one] 1 reminder passed while you were away
   *[other] { $count } reminders passed while you were away
}
quiet-over = { $count ->
    [one] One notification came while you were not to be disturbed
   *[other] { $count } notifications came while you were not to be disturbed
}
notes-not-there = The notifications cannot be reached just now. Nothing was changed.
notes-no-answer = The notifications did not answer, so this may not have happened.
notes-refused = This was not done: { $why }.
when-now = now
when-minutes = { $count } min
when-hours = { $count } h
when-yesterday = Yesterday
group-folded = { $app } · { $count }
quiet-hour = For an hour
quiet-tomorrow = Until tomorrow morning
quiet-on = Until I turn it off
quiet-off = Turn it off
quiet-until = On until { $time }
quiet-without-end = On until you turn it off
quiet-by-schedule = On by its schedule, until { $time }
quiet-full-screen = On while a window fills the screen
quiet-schedule = Comes on by itself from { $from } to { $to } on { $days }
quiet-days = { $before }, { $day }
quiet-schedule-daily = Comes on by itself every day from { $from } to { $to }
bell = { $count ->
    [0] Notifications
    [one] Notifications, one not seen
   *[other] Notifications, { $count } not seen
}
bell-quiet = { $bell }, do not disturb is on
work-take-it-out = You can take it out.
work-copy-cut-off = A copy to { $to } was cut off
work-move-cut-off = A move to { $to } was cut off
work-whole = { $done } of { $of } files are there and whole.
work-go-on = Go on
work-leave-it = Leave it
work-app-not-started = { $app } could not be started: { $why }
work-app-not-chosen = { $app } was not chosen, and the link is not open: { $why }
disk-almost-full = Main disk has { $free } left
disk-almost-full-trash = The Trash uses { $size }.
see-what-uses-space = See what uses space
eject-gone = The drive could not be ejected.

## The card that asks which app opens links

which-title = Open links
which-web = Open links to web pages with
which-mail = Write mail from links with
# $scheme is the first word of such links, such as "magnet".
which-links = Open links that begin with { $scheme }: with
# $name is what the app calls itself, and $id its ID, which no other app has.
which-app = { $name } ({ $id })
which-later = You can change this in Settings, under Default apps.
which-choose = Choose an app first.
which-open = Open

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
# And one setting on a page of Settings, such as "Screen edge, on the page Taskbar of Settings".
result-setting-on = { $name }, on the page { $page } of Settings

## Edit this menu

edit-menu = Edit this menu
# One line that stands for the files that whichever app had last.
recent-files = Recent files
# One line that stands for the tasks of whichever app.
own-tasks = The app's own tasks
line-shown = shown
line-hidden = hidden
put-back = Put back
done = Done

## What AI clients ask of the desktop

desktop-open-app = Open an app
    .card = Open { $app }
desktop-show-window = Show a window
desktop-minimize-window = Minimize a window
desktop-move-window = Move a window
desktop-arrange-windows = Arrange windows
desktop-new-desktop = Add a desktop
desktop-switch-desktop = Go to a desktop
desktop-name-desktop = Name a desktop
desktop-lock = Lock the screen
desktop-close-window = Close a window
desktop-restart = Restart
desktop-shut-down = Shut down
desktop-sign-out = Sign out
desktop-ask-for-picture = Ask for a picture
    .card = Ask you for a picture of the screen
desktop-put-on-clipboard = Put a text on the clipboard
desktop-set-volume = Set the volume
    .card = Set the volume to { $percent } percent
desktop-set-brightness = Set the brightness
    .card = Set the brightness to { $percent } percent
desktop-set-power-mode = Set the power mode
    .card = Set the power mode to { $mode }
desktop-set-dark = Dark theme
    .card = { $on ->
        [true] Turn the dark theme on
       *[false] Turn the dark theme off
    }
desktop-set-do-not-disturb = Do not disturb
    .card = { $on ->
        [true] Turn do not disturb on
       *[false] Turn do not disturb off
    }
desktop-answer-notification = Reply to a notification
    .card = Reply to a notification with: { $text }
desktop-press-notification-button = Press a button of a notification
    .card = Press a button of a notification
desktop-clear-notifications = Remove notifications
    .card = Remove these notifications for good
desktop-query-windows = The open windows
    .card = See which windows are open
desktop-query-window-titles = The windows' titles
    .card = Read the titles of the open windows
desktop-query-apps = The apps
    .card = See which apps are installed
desktop-query-quick-settings = The quick settings
    .card = See how the quick settings stand
desktop-query-layouts = The layouts for windows
    .card = See the layouts for windows
desktop-query-desktops = The desktops
    .card = Read the names of the desktops
desktop-query-notifications = The notifications
    .card = Read your notifications

client-layout-halves = Halves
client-layout-two-thirds = Two thirds
client-layout-columns = Columns
client-layout-quarters = Quarters
client-layout-stacked = Stacked
client-layout-middle = Middle
client-mode-saver = Saver
client-mode-balanced = Balanced
client-mode-full = Full
for-clients-private = A private window
for-clients-locked = The screen is locked.
for-clients-refused = The system does not allow this.
for-clients-not-opened = It did not open.
for-clients-no-picture = The person gave no picture.
for-clients-busy = Busy: the person is using the mouse or touchpad, and nothing was done. Try again in a few seconds.
for-clients-reason = A picture is asked for with a reason that the person reads, of { $most } bytes at the most.
for-clients-clipboard = A text for the clipboard has 1 to { $most } bytes.
for-clients-percent = The volume is from 0 to 100 percent.
for-clients-brightness = The brightness is from { $least } to 100 percent.
for-clients-no-note = There is no such notification.
for-clients-asks-person = The person is asked once more before it happens.
for-clients-card-to = Goes to
for-clients-card-note = Notification
for-clients-card-note-text = Its text
for-clients-card-button = Button
for-clients-card-notes = Removed
for-clients-card-back = To put it back
for-clients-card-ends = Is turned off by this
for-clients-card-by-hand = You change it yourself. “Changed lately” does not list it.
for-clients-left-out-label = Left out
for-clients-left-out = { $count ->
        [one] One notification with a code or of a kind that is not for this
       *[other] { $count } notifications with codes or of kinds that are not for this
    }
