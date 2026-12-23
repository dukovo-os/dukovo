# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

### What Settings says. Each page has a part of its own at the end, in the
### order of the tree.

app-name = Settings
settings = Settings

## The frame around the pages

back = Back
forward = Forward
no-page = There is no page that way
search = Search settings
found-row = { $row } ({ $page })
pages = Pages
go-to-page = Go to page

group-system = System
group-personalize = Personalize
group-devices = Devices
group-apps = Apps
group-date-and-time = Date and time
group-accessibility = Accessibility

shows-at-once = Changes show at once.
put-page-back = Put this page back as it was built
put-back = Put back.
undo = Undo
put-back-question = Put { $page } back as it was built?
put-back-content = What you changed on this page goes back to how it was built. You can undo that until you leave the page.
pins-too = And the pins too
put-back-so = Put back

## What a row says

fixed = Set by this computer's administrator
as-built = { $value }, as built
type-number = Type a number
number = { $value }
percent = { NUMBER($value, style: "percent") }

not-saved = This change was not saved. { $why }
not-followed = What changes elsewhere does not show here until this window opens again. { $why }
dismiss = Close

## Clipboard

clipboard = Clipboard
clipboard-words = copy paste history copied
copies = What was copied
copies-history = History
copies-keep = Keep what you copy, to paste it again with Super+V
copies-hours = Hours a copy stays
copies-shortest = 1 hour
copies-longest = 3 days
copies-off = Nothing is kept while the history is off
copies-stay = The history is in memory only: it is gone when you sign out. A copy that you pin stays until then.
copies-never = What never gets into it
copies-secret = What a program marks as a secret when it is copied, such as a password.
copies-elevated = What is copied in a program that runs as the administrator.

## Wallpaper

wallpaper = Wallpaper
wallpaper-words = background picture desktop
picture = Picture
picture-words = photo color image
picture-twilight = Twilight
picture-daybreak = Daybreak
picture-aurora = Aurora
picture-ember = Ember
picture-ridgeline = Ridgeline
picture-tide = Tide
your-picture = Your picture
chosen = Chosen
choose-picture = Choose a picture...
choose-picture-title = Choose a picture for the wallpaper
choose-color = Choose a color...
color-code = Color as #rrggbb
color-placeholder = #rrggbb
color-wrong = A color is written as # and six digits or letters a to f
picture-unnamed = This picture cannot be used, as its name is not text.
ground-night = Night
ground-day = Day
fit = How it fits
fit-fill = Fill the screen
fit-fit = Show all of it
fit-stretch = Stretch
fit-center = Center
fit-tile = Tile
match-theme = Follow the light and the dark theme
screens-words = monitor every screen
span = One picture across all screens
screen-number = Screen { $number }
screen-named = Screen { $number }, { $monitor }
as-all = The same as all
slide-show = Slide show
slide-words = change rotate folder
slide-every = Change the picture
slide-off = Never
slide-day = Every day
slide-hours = { $hours ->
    [one] Every hour
   *[other] Every { $hours } hours
  }
slide-minutes = Every { $minutes } minutes
slide-from = Pictures from
slide-system = The Dukovo pictures
slide-folder = A folder...
slide-folder-title = Choose a folder of pictures

## Colors

colors = Colors and theme
colors-words = dark light mode accent appearance
theme = Theme
theme-dark = Dark
theme-light = Light
theme-high-contrast = High contrast
window-color = Window color
no-color-in-contrast = High contrast has its own colors
color-sky = Sky
color-twilight = Twilight
color-steel = Steel
color-lagoon = Lagoon
color-fern = Fern
color-duke = Duke
color-orchid = Orchid
color-graphite = Graphite
strength = Strength
faint = Faint
strong = Strong
transparency-full = Full
transparency-reduced = Less
colors-heading = Colors
windows-heading = Windows
size-and-motion = Size and motion
bars-and-words = Bars and words
size-normal = Normal
size-larger = Larger
size-largest = Largest
motion = Motion
motion-full = Full
motion-reduced = Less

## What is the computer's

computer-silent = The computer did not answer. { $why }
computer-failed = { $program } did not answer.
computer-unread = The computer's answer could not be read.
computer-refused = The computer did not make the change.
not-changed = This was not changed. { $why }
asking = A change is being made
never = Never

## Power and lock

power = Power and lock
power-words = sleep suspend screen off blank battery lid password
power-search = turn the screen off sleep lid power button battery
lock-heading = Lock
lock-screen = Lock the screen
lock-on-lid = Lock when I close the lid, and whenever it sleeps
lock-most = At most { $minutes ->
    [one] 1 minute
   *[other] { $minutes } minutes
} on this computer
after-minutes = { $minutes ->
    [one] After 1 minute
   *[other] After { $minutes } minutes
}
after-hours = { $hours ->
    [one] After 1 hour
   *[other] After { $hours } hours
}
after-seconds = After { $seconds } seconds
nobody-uses-it = When nobody uses it
plugged-in = Plugged in
on-battery = On battery
turn-screen-off = Turn the screen off
when-lid-closes = When the lid closes
screen-off = Turn the screen off, plugged in
screen-off-on-battery = Turn the screen off, on battery
sleeps = Sleep, plugged in
sleeps-on-battery = Sleep, on battery
lid-closes = When the lid closes, plugged in
lid-closes-on-battery = When the lid closes, on battery
sleep-locks = Sleep locks as well
buttons-and-battery = Buttons and battery
the-power-button = The power button
battery-almost-empty = When the battery is almost empty
when-left = When { NUMBER($percent, style: "percent") } is left
button-shuts-down = Shuts down
button-sleeps = Sleeps
button-nothing = Does nothing
do-nothing = Do nothing
shield-note = Rows under a shield are the same for everyone on this computer, so a change asks for an administrator's password.

## For developers

developers = For developers
developers-words = developer mode sideload unsigned sdk signing key own apps folder
dev-and = { $first } · { $then }
# Two sentences, the second on a line of its own.
dev-lines =
    { $first }
    { $then }

dev-key = Your developer key
dev-key-note = It signs the apps you make, so that people and this computer know an update is yours.
dev-key-none = You have none yet. It signs the apps you make, so that people and this computer know an update is yours.
dev-key-since = On this computer since { $day }
dev-key-here = On this computer
dev-no-copy = There is no copy of it. If this computer is lost, nobody gets your updates any more.
dev-copy = Copy
dev-copy-key = Copy the public key
dev-copy-sdk = Copy the command
dev-make-key = Make a key
dev-save-copy = Save a copy...
dev-use-another = Use another...
dev-key-copied = The public key was copied
dev-sdk-copied = The command was copied
dev-key-made = Your developer key was made

dev-copy-title = Save a copy of your key
dev-copy-note = A password locks the copy, and nobody can open it without that. Keep the copy away from this computer.
dev-password = Password
dev-password-if-any = Password, if the file has one
dev-again = The same again
dev-unlike = The two are not the same
dev-needs-password = A copy needs a password
dev-save-it = Save the copy
dev-copy-saved = The copy is in { $file }
dev-use-title = Use another developer key
dev-use-note = Apps that you published are updated only with the key that signed them. The key you have now is kept in the same folder.
dev-use-note-first = It signs the apps you make from now on.
dev-use-it = Use this key
dev-key-used = This is your developer key now
dev-file-unnamed = This file cannot be used, as its name is not text.

dev-machines = Other computers whose apps run here as yours
dev-machines-none = None. On another computer, `dukovo machine add` with this one's address adds it.
dev-added-on = added on { $day }
dev-added = added by you
dev-folders-only = runs from folders only
dev-remove-machine = What it runs here ends, and none of its apps starts here again until you add it. Their data stays.

dev-apps = Apps you are developing
dev-apps-none = None. `dukovo new` begins an app, and `dukovo run` in its folder shows it here.
dev-folder-gone = Its folder { $folder } is gone
dev-data = { $size } of its own data
dev-network = may use the network
dev-remove = Remove...
dev-remove-named = Remove... { $name }
dev-remove-question = Remove { $name }?
dev-goes = Its own data ({ $size }) and your answers to its questions go.
dev-goes-unmeasured = Its own data and your answers to its questions go.
dev-stays = The folder { $folder } stays as it is, and `dukovo run` brings the app back.
dev-folder-gone-full = Its folder { $folder } is gone already.
dev-remove-it = Remove it
dev-removed = { $name } was removed

dev-this-computer = This computer
dev-allowed-here = Developing apps here
dev-allowed = Allowed for everyone
dev-not-allowed = Not allowed
dev-now-allowed = Apps run from their folders on this computer
dev-now-not-allowed = No app starts from its folder on this computer any more
dev-sdk = The SDK
dev-sdk-here = SDK { $version }
dev-sdk-none = Not on this computer. In a terminal:

## Taskbar

taskbar = Taskbar
taskbar-words = panel dock bar bottom of the screen
place-and-look = Place and look
screen-edge = Screen edge
edge-bottom = Bottom
edge-left = Left
edge-right = Right
edge-top = Top
bar-size = Size
small = Small
large = Large
transparency = Transparency
solid = Solid
clear = Clear
bar-locked = Lock the taskbar
bar-hide = Hide it until I need it
bar-screens = Show it on
screens-all = Every screen
screens-main = The main screen
other-screens = On other screens
windows-this-screen = That screen's windows
windows-every = Every screen's windows
one-bar = The taskbar shows on the main screen only
buttons = Buttons
titles = Titles
labels-never = Never, one button for each app
labels-when-room = While there is room
labels-always = Always
notification-area = Notification area
clock = Clock
clock-date = Show the date
clock-seconds = Show seconds
battery = Battery
battery-percent = Show how full it is

## Super menu

super-menu = Super menu
super-menu-words = start menu launcher apps
layout = Layout
show = Show
show-pinned = Pinned
show-recent = Recent
show-all = All apps
show-person = My name and picture
power-button = Power button
power-shut-down = Shut down
power-restart = Restart
power-sleep = Sleep
power-sign-out = Sign out
power-lock = Lock
places = Places
places-words = folders shortcuts
places-note = The column on the left of the Super menu. Turn a place on or off, or drag it to where you want it.
place-settings = Settings
place-help = Help
place-run = Run
place-show = Show in the Super menu
place-shown = Shown
place-hidden = Not shown
place-up = Move up
place-down = Move down
place-none = Select a place first

## Startup apps

startup-apps = Startup apps
startup-apps-words = autostart sign in log on boot launch open again
startup-apps-note = These start when you sign in. An app cannot add itself.
startup-none = No app starts when you sign in.
startup-add = Add an app...
startup-search = Search apps
startup-remove = Remove
# What the screen reader calls the button of one app.
startup-remove-app = Remove { $name }
startup-took = Took { $seconds } s
startup-full = No more than { $most } apps start when you sign in.
open-again = Open my apps again
sign-in = At sign-in

## Added by you

own-programs = Added by you
folder-unnamed = This folder cannot be added, as its name is not text.
own-programs-words = own programs scripts commands launchers custom
own-programs-note = Your own programs and scripts. They stand in the Super menu with the other apps, and only you see them.
own-add = Add a program...
own-new = New program
own-name = Name
own-command = Command
own-folder = Folder
own-home = Your home folder
own-choose = Choose...
own-folder-title = Choose the folder it starts in
own-icon = Icon
own-more = More...
own-picture-title = Choose a picture for its icon
own-terminal = Run it in a terminal window
own-starts = Start it when I sign in
own-also-on = Also on
own-taskbar = The taskbar
own-try = Try it
own-remove = Remove
own-removed = { $name } was removed
own-not-yet = It is not saved yet
own-no-name = It needs a name.
own-no-command = It needs a command.
own-open-quote = The command has a quote mark { $quote } that is not closed.
own-shell = This needs a shell. Put it in a script, and add that.
own-no-folder = There is no such folder.
own-not-there = There is no program { $program } there.
own-not-started = It did not start: { $why }
own-full = No more than { $most } launchers of your own are kept.
icon-terminal = Terminal
icon-backup = Backup
icon-pictures = Pictures
icon-disk = Disk
icon-server = Server

## Units of a slider

unit-percent = %
unit-seconds = s
unit-a-second = a s
seconds = { $value } s
times-a-second = { $value } a second

## Mouse and touchpad

mouse = Mouse and touchpad
mouse-words = pointer cursor trackpad trackpoint click
pointer = Pointer
speed = Speed
slow = Slow
fast = Fast
double-press = Double press
pointer-size = Size
pointer-color = Color
color-white = White
color-black = Black
color-yellow = Yellow
main-button = Main button
button-left = Left
button-right = Right
locate-pointer = Show where it is when I tap Ctrl
middle-paste = Middle press pastes what I selected
touchpad = Touchpad
touchpad-speed = Touchpad speed
stick-speed = Pointing stick speed
touchpad-use = Use it
touchpad-on = Always
touchpad-off-with-mouse = Not while a mouse is plugged in
touchpad-off = Never
scrolling = Scrolling
tap-to-press = Tap to press
natural-scroll = Pages follow my fingers
swipes = Swipe with three or four fingers
palm = Ignore my palm
palm-normal = Normal
palm-strict = Strictly
palm-off = Not at all
pressing = Pressing it
press-both = By fingers and by side
press-fingers = By fingers
press-areas = By side
pointing-stick = Pointing stick
middle-scroll = Scroll while the middle button is held

## Keyboard

keyboard = Keyboard
keyboard-words = keys typing language repeat shortcuts
typing = Typing
layout-label = Layout
layout-words = language keymap
layout-note = It is the same for everyone on this computer, so a change asks for an administrator's password.
layout-asking = The last change waits for the password
layout-not-asked = The layout is not changed: an administrator could not be asked ({ $why })
layout-refused = The layout is not changed
repeat-delay = Wait before repeating
short = Short
long = Long
repeat-rate = Repeat
try-it = Try it here
keys-worth-knowing = Keys worth knowing
super-key-note = Super is the key with a logo on it, between Ctrl and Alt.
key-super-menu = Super menu
key-switch = Switch windows
key-half = Half of the screen
key-notices = Notifications
key-lock = Lock
every-key = See and change every key...
hard-to-press = If keys are hard to press
hard-to-press-note = Sticky keys, slow keys and moving the pointer by keyboard are under


## Accessibility

accessibility = Accessibility
accessibility-words = a11y vision hearing disability ease of access
seeing = Seeing
less-transparency = Less transparency
less-motion = Less motion
color-filter = Colors I tell apart poorly
filter-none = None
filter-weak-green = Red and green, weak green
filter-weak-red = Red and green, weak red
filter-weak-blue = Blue and yellow
filter-grayscale = Gray only
filter-inverted = Inverted
filter-inverted-grayscale = Inverted gray
filter-strength = Filter strength
no-strength = This filter has no strength
magnifier = Magnifier
magnify = Magnify the screen
magnify-keys = { $larger } makes the screen larger, { $smaller } smaller.
magnify-percent = Size in percent
magnify-shape = Shape
shape-screen = Whole screen
shape-lens = Lens
magnify-pointer = With the pointer
pointer-edge = Moves at the edge
pointer-centered = Keeps it centered
follows = Follows
follow-pointer = The pointer
follow-focus = The keyboard's place
follow-caret = The text cursor
follow-reader = What is being read
screen-reader = Screen reader
reader-on = Read the screen aloud
reader-words = speech voice speak narrator
reader-mark = Mark what is being read
reader-voice = Voice
reader-speed = Speed
reader-save = Save voice and speed
keys-and = { $held } and { $key }
reader-failed = The screen reader was not changed. { $why }
for-everyone = For everyone on this computer
nothing-to-save = Voice and speed are as saved
saving = Saving
words-a-minute = { $rate } words a minute
voice-en = English
voice-en-us = English, American
voice-de = German
voice-es = Spanish
voice-fr = French
voice-it = Italian
voice-pt = Portuguese
voice-cs = Czech
keys = Keys
sticky-keys = Sticky keys: press one at a time
slow-keys = Slow keys: ignore quick presses
slow-keys-wait = Slow keys wait, ms
slow-keys-off = Slow keys are off
short = Short
long = Long
slow = Slow
fast = Fast
mouse-keys = Move the pointer with the number pad
mouse-keys-by = { $keys } turns this on and off.
mouse-keys-speed = Pointer speed
mouse-keys-ramp = Time to full speed, ms
mouse-keys-off = The number pad does not move the pointer

## Date and time

date-and-time = Date and time
date-words = clock calendar time zone 12 24 hour
time-zone = Time zone
time-zone-words = city country region
find-zone = Find a city, a country or a zone
date-and-city = { $date } · { $city }
over-network = Set the clock over the network
by-hand = Date and time by hand
by-hand-like = 2026-12-22 21:41
by-hand-none = Type a date and time first
set-clock = Set the clock
how-i-read-it = How I read it
reading-words = dates week first day format
hours = Hours
hours-12 = 12 hours, 9:41 PM
hours-24 = 24 hours, 21:41
dates = Dates
week-starts = The week starts on
follow-country = These follow the country of your time zone until you change them. Every app uses them.
seconds-on-taskbar = The date and seconds on the taskbar are on the Taskbar page
