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
search-none = Nothing is called that.
found-row = { $row } ({ $page })
found-beside = { $first } ▸ { $second }
found-also = { $at } · also called { $also }
found-open = Open { $name }
found-open-short = Open
found-headed = { $heading }: { $row }
search-in-help = Answers in Help
search-results = Results for “{ $asked }”
search-count =
    { $count ->
        [one] One result
       *[other] { $count } results
    }
also-text-size = letters bigger, text size, font size, zoom
also-theme = night mode, dark mode, black background
also-transparency = see-through, glass
also-motion = animations, moving things
also-color-filter = color blindness, color blind, invert
also-magnifier = magnifying glass, zoom in, enlarge the screen
also-pointer-speed = mouse speed, cursor speed
also-double-press = double-click speed
also-pointer-size = bigger mouse pointer, cursor size
also-clipboard = clipboard history, paste what was copied before
also-warmth = blue light, orange screen
group-privacy = Privacy and security
permissions = Permissions
permissions-words = privacy apps allowed access rights camera screen files internet network take back revoke
permissions-what = What each app may do, by kind. Apps ask when they need something, and you can change your mind here.
kind-files = Files and folders
kind-files-says = An app reaches its own files. With this it reaches some of yours too, as each line says.
kind-screen = Your screen
kind-screen-says = An app with this may ask you to share a window or the screen. { $pick }, and a sign shows while it looks.
kind-screen-pick = You pick what it sees each time
kind-screen-never = Windows you mark “Keep out of recordings and sharing”, passwords, and Dukovo’s own questions are never in a picture, whatever is allowed here.
kind-input = Mouse and keys
kind-input-says = An app with this may ask to press and type for you. { $ask }, and Super+Shift+Esc ends it.
kind-input-ask = You are asked each time
kind-input-never = Nothing that presses and types for you can answer Dukovo’s own questions or unlock this computer, whatever is allowed here.
kind-git = Git’s settings
kind-git-says = An app with this may read your name, email address and signing key from Git’s settings, and the folders and servers that your rules there name. It cannot change the settings.
kind-git-after = It may remember what it has read.
kind-terminal = Terminal in its window
kind-terminal-says = An app with this may show Terminal in a part of its window, and put a line at the prompt, which runs when you press Enter. It cannot read what is there or type in it.
kind-terminal-after = A terminal in which something runs goes on in a window of its own.
kind-internet = Internet
kind-internet-says = An app with this may reach any computer on the internet and send there what it knows.
kind-home-network = Your home network
kind-home-network-says = An app with this may find printers, speakers and other computers near you, and talk to them.
kind-notifications = Notifications
kind-notifications-says = Every app may show notifications. Urgent ones come through while you are not to be disturbed.
kind-fonts = List of your fonts
kind-fonts-says = An app with this may see which fonts you installed. That alone can be enough to tell you from others.
kind-shortcuts = Keys from anywhere
kind-shortcuts-says = An app with this has keys of its own that work while another app is in front.
kind-shortcuts-after = The page Shortcuts gives an app other keys than it asks for.
kind-serial = Serial devices
kind-serial-says = An app with this may use what is plugged in at a serial port, such as a board or a measuring device.
kind-programs = Other programs
kind-programs-says = What has this can look into your other programs while they run, and change them.
kind-clipboard = What you copy
kind-clipboard-says = Every app gets what you paste into it. With this it may read what you copied at any time.
kind-keyring = Your keyring
kind-keyring-says = An app with this may read every password and key that you keep, those of other apps too.
kind-sign-in = Starting by itself
kind-sign-in-says = An app with this may start when you sign in. Whether it does is on the page Startup apps.
kind-your-access = Less protection
kind-your-access-says = Most apps run in a box of their own. These run without it, or make code as they run.
kind-windows = Showing windows
kind-windows-says = An app without this can only do its work unseen.
# The folders of a person's home, as Atlas calls them.
folder-documents = Documents
folder-downloads = Downloads
folder-desktop = Desktop
folder-development = Development
folder-music = Music
folder-pictures = Pictures
folder-videos = Videos
# What an app may use, on its page. $folders are folders: "Music and Pictures".
may-use-folders = { $folders } and what is in it
may-use-read = { $folders }, only to read
may-use-your-folders = Folders of yours
may-use-shared = Shared folders
may-use-volumes = Drives you plug in
may-use-home = All your files, and what starts with your terminal
may-use-in-place = Folders you let it work in
may-use-app-data = The files of other apps
may-use-screen = Your screen, what you pick each time
may-use-input = Your mouse and keys, asked each time
may-use-git = Your name, email and signing key from Git
may-use-terminal = Showing Terminal in its window
may-use-internet = The internet
may-use-listen = Being reached by other computers
may-use-home-network = Your home network
may-use-notifications = Notifications
may-use-critical = Urgent notifications
may-use-clipboard = What you copy, at any time
may-use-keyring = Every password and key in your keyring
may-use-serial = Serial devices
may-use-sign-in = Starting when you sign in
may-use-jit = Making code as it runs
may-use-windows = Showing windows
may-use-programs = Looking into your other programs
may-use-your-access = Everything you can reach, without a box around it
permissions-kind = Kind of permission
permissions-counted = { $count ->
    [0] nobody
    [one] 1 app
   *[other] { $count } apps
}
permissions-system-only = System only
permissions-system-only-says = Only parts of Dukovo have this. No app can be given it yet.
permissions-nobody-asks = No app asks for this.
permissions-asking = Asking what the apps may do…
permissions-silent = What your apps may do is not known now
# $why says what is wrong.
permissions-silent-why = What the app may do is not known now: { $why }
permissions-again = Try again
permissions-allowed = Allowed
# What the screen reader calls a box in a list of apps.
permissions-allowed-to = { $app }: allowed
permissions-allowed-what = { $app }, { $what }: allowed
permissions-locked = Cannot be changed here
permissions-asks-itself = The app asks when it needs this.
permissions-take-all = Take all of these back
permissions-nobody-has = No app has it.
permissions-closes-first = What you take back ends at once. An app that runs has to close for it first, and you say when.
permissions-all-apps = All apps
permissions-idle = Take back what an app asked for when it was not opened for 90 days
# Where an app stands with a permission. $day is "today", "Dec 20" or
# "December 20, 2025".
permissions-today = today
permissions-used = used { $day }
permissions-not-used = not used yet
permissions-opened = opened { $day }
permissions-asked = asked { $day }
permissions-said-no = you said no
permissions-not-asked = not asked yet
permissions-once = only this time
permissions-keeps = has it until it closes
# The question before something is taken back that an app has from its start.
permissions-app-closes = { $app } has to close for this
permissions-app-closes-says = It was given { $what } when it started. It can close now, or lose it the next time it closes.
permissions-apps-close = { $count } apps have to close for this
permissions-apps-close-says = They were given { $what } when they started. They can close now, or each loses it the next time it closes.
permissions-close-now = Close it now
permissions-as-it-closes = When it closes
open-another = Open in a new window
search-how = Change it right here, or press Enter to open the page with the setting lit.
# A setting with the page and the heading it is under, where the page has two
# of that name: "Speed (Mouse and touchpad, Pointer)".
found-under = { $row } ({ $page }, { $heading })
pages = Pages
go-to-page = Go to page

group-system = System
group-personalize = Personalize
group-devices = Devices
group-network = Network
group-apps = Apps
group-search = Search
group-date-and-time = Date and time
group-accessibility = Accessibility
# What ends a sentence whose last word is a link to a page.
sentence-end = .

shows-at-once = Changes show at once.
put-page-back = Put this page back as it was built
put-back = Put back.
undo = Undo
put-back-question = Put { $page } back as it was built?
put-back-content = What you changed on this page goes back to how it was built. You can undo that until you leave the page.
pins-too = And the pins too
apps-too = And the apps' choices too
put-back-so = Put back

## What a row says

fixed = Set by this computer's administrator
as-built = { $value }, as built
type-number = Type a number
number = { $value }
# What a switch is, on a card and in Changed lately: "Animations: on to off".
setting-on = on
setting-off = off
# What a setting is that nobody has set.
setting-unset = as built

## What an AI client asks for, on the card and in the answers it gets. A
## person reads the card, and a client's model the rest.

settings-set = Change settings
    .card = { $settings-count ->
        [one] Change a setting
       *[other] Change { $settings-count } settings
    }
    .arg-settings = Settings
settings-set-for-everyone = Change settings for everyone
    .card = { $settings-count ->
        [one] Change a setting for everyone on this computer
       *[other] Change { $settings-count } settings for everyone on this computer
    }
    .arg-settings = Settings
settings-show = Show a setting
    .card = Show a setting on its page
    .arg-setting = Setting
settings-undo = Take back changes to settings
    .card = Take back changes to settings
    .arg-changes = Changes
settings-query-find = Search the settings
    .card = the settings that { $words } finds
settings-query-get = Read settings
    .card = what these settings are
    .arg-settings = Settings

# What stands before each setting that a client wants to read, on the card:
# "Setting: Magnify the screen".
client-setting = Setting
# A line of the card after the setting's name: "Text size: 100% to 125%".
client-from-to = { $from } to { $to }
client-none = There is no such setting.
client-fixed = This cannot be changed here.
client-how-many = Give from 1 to { $most } settings in one call.
client-twice = { $setting } is there twice.
client-by-hand = Only the person sets { $title }. Show it to them with settings.show.
client-takes = { $setting } takes one of these: { $takes }.
client-is-so = That is what it is.
client-since = Somebody changed one of these since the person was asked. Nothing was changed.
client-failed = Nothing was changed: { $why }
client-no-change = There is no such change of yours that can be taken back, or somebody changed it since.
client-changed-since = Somebody changed that since, so it stays.
client-no-words = Say what to look for, such as "text size".
# { $setting } is the name that a client gives a setting, such as power.sleep.
client-for-everyone = { $setting } is for everyone on this computer: set it with settings.set-for-everyone.
client-for-one = { $setting } is this person's alone: set it with settings.set.

## The settings of the whole computer, as they are called away from their pages:
## in "Changed lately" and for an AI client.
whole-layout = Keyboard layout
whole-copies-daily = Copies of files kept from each day
whole-copies-weekly = Copies of files kept from each week
whole-reader-voice = The screen reader's voice
whole-reader-rate = Words a minute that the screen reader reads

## Changed lately

# Who changed something. The name of an AI client or an app stands for itself.
lately-person = You
page-home = Home
words-home = overview history recent changes undo put back computer name version free room
home-computer = This computer
home-room = { $free } free of { $total }
home-then = · { $part }
home-needs = Needs you
home-update = A system update is ready
home-update-more = It installs when you restart the computer.
home-restart = Restart now…
home-update-and-restart = Update and restart
home-restart-asks = Update and restart this computer?
home-restart-says = Your apps are asked to save first. Nothing is lost without asking you.
home-not-restarted = The computer was not restarted: { $why }
home-failing = The disk { $disk } is failing
home-failing-more = Copy what you want to keep to another disk now.
home-full = The disk is nearly full
home-full-more = Updates and new files need room.
home-show-storage = Show storage
home-changed = Changed lately
home-change = { $what }: { $words }
home-change-in = { $page }: { $what } { $words }
home-something = { $what }: changed
home-something-in = { $page }: { $what }: changed
home-and-more = { $change }, and { $count } more
home-stays = It was changed again since, or what it was is not known.
home-stays-of-computer = It is the whole computer's. An administrator changes it on its page.
home-put-back-of = Put back { $what }
home-all = All changes of the last 30 days
home-no-changes = Nothing was changed in the last 30 days.
home-recent = You were here last
home-forget = Forget what I did
lately-administrator = An administrator
lately-as-administrator = You, as administrator
lately-unknown = Not known
# Of a change that a program made and said to be the wish of this AI client.
lately-said = “{ $name }”, as a program said
lately-put-back = Put back
# Of a change whose values are too long or of a kind that only its page shows.
lately-something = changed
lately-stayed = { $count ->
    [one] One setting was changed since and stays as it is.
   *[other] { $count } settings were changed since and stay as they are.
}
lately-not-back = It was not put back: { $why }
percent = { NUMBER($value, style: "percent") }

not-saved = This change was not saved. { $why }
not-followed = What changes elsewhere does not show here until this window opens again. { $why }
dismiss = Close

## Notifications

notifications = Notifications
notifications-words = banner alert bell quiet focus do not disturb quick settings tiles
notifications-silent = Notifications cannot be asked for. { $why }
notifications-unread = Notifications gave an answer that cannot be read
do-not-disturb = Do not disturb
quiet-until = On until { $time }
quiet-without-end = On until you turn it off
quiet-by-schedule = On by its schedule, until { $time }
quiet-by-its-schedule = On by its schedule
quiet-while-full-screen = On while a window fills the screen
quiet-schedule = On a schedule
quiet-from = From
quiet-to = to
quiet-one-day = A schedule needs a day
quiet-full-screen = While a window fills the screen
kept-heading = Kept
keep-notifications = Keep notifications
keep-kept = For two weeks
keep-session = Until I sign out
keep-off = Not at all
sender-apps = Apps
sender-system = The system
senders-none = Apps that send notifications show here.
sender-shows = Notifications of { $name }
show-banner = Banner
show-center = Center only
show-off = Off
sender-critical = Even while I am not to be disturbed
quick-tiles = Quick settings
tile-quiet-spoken = Do not disturb, in the quick settings
dark-theme = Dark theme
tile-network = Network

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

## Display

display = Display
display-words = monitor screen resolution scale zoom rotate brightness night light
your-screens = Your screens
screens-page-words = resolution size of everything scale turn rotate main screen arrange
drag-screens = Drag them to match how they stand on your desk. Alt with an arrow key moves the chosen one.
screen-inches = Screen { $number }, { $inches } inch
screen-said-main = Screen { $number }, { $monitor }, main screen
monitor = Monitor
monitor-inches = { $monitor }, { $inches } inch
screen-main-badge = Main
screen-not-used = Not used
left-of = left of Screen { $number }
right-of = right of Screen { $number }
above = above Screen { $number }
below = below Screen { $number }
use-screen = Use this screen
use-only = The only screen in use stays in use
main-screen = It is my main screen
main-already = Tick this box on another screen to move it there
size-of-everything = Size of everything
resolution = Resolution
mode = { $size }, { $hz } Hz
mode-best = { $size }, { $hz } Hz (best)
turned = Turned
turn-none = Not turned
turn-right = A quarter to the right
turn-over = Upside down
turn-left = A quarter to the left
screen-tried = A change of the resolution, the turn or whether a screen is used is undone after 15 seconds unless you keep it.
screen-place-moves = { $place }. Alt with an arrow key moves it.
screens-unasked = The screens cannot be asked for. { $why }
screens-none = No screen was found.
show-numbers = Show the numbers
numbers-words = identify number
numbers-shown = Each screen shows its number.
numbers-failed = The numbers cannot be shown. { $why }
numbers-unoffered = The window server does not offer it.
window-server-silent = The window server does not answer.
comfort = Comfort
brightness = Brightness
dim = Dim
bright = Bright
night-light = Night light
night-words = warm blue light evening tint
warmer-from = Warmer colors from
warmer-start = Warmer colors begin
warmer-end = Warmer colors end
hours-to = to
all-day = All day
night-off = Turn on the night light first
warmth = Warmth
cool = Cool
warm = Warm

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
ground-colors = Color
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
as-the-screen = The same as its screen
desktop-number = Desktop { $number }
desktop-on-screen = { $desktop }, { $screen }
desktop-picture-note = Press a desktop in the overview ({ $keys }) with the right button to give it a picture of its own.
span-desktops = While one picture goes across all screens, no desktop shows its own.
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
slide-another = Another folder...
slide-unnamed = This folder cannot be used, as its name is not text.
slide-empty = No picture is in this folder.
slide-unread = This folder cannot be read.
slide-ended = The slide show is turned off, as this is not one of its pictures.
screen-picture = A picture...
screen-color = A color...
screen-color-of = Color of { $screen }
match-theme-none = This wallpaper looks the same in the light and the dark theme

## Colors

colors = Colors and theme
colors-words = dark light mode accent appearance
theme = Theme
theme-dark = Dark
theme-light = Light
theme-high-contrast = High contrast
theme-by-time = By the time of day
light-from = Light from
dark-from = Dark from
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
unlock-page = Change these settings...
lock-page = Lock now
page-locked = Locked. These settings are everyone's on this computer.
page-unlocked = Unlocked for this page. It locks again when you leave it, or five minutes after the last change.
page-is-locked = Press "Change these settings..." first
page-asks-each = The system asks an administrator about each change.
never = Never

## Storage

storage = Storage
storage-words = disk drive space room free full capacity usb stick eject recycle bin clean up
uses-space = See what uses space
drive-full = How full { $drive } is
drive-line = { $line }. { $note }
drive-leaves = Being ejected. Leave it in
eject-drive = Eject { $drive }
storage-keeps = What Atlas keeps
trash-empty = Empty...
trash-again = Try again
trash-nothing = Nothing is in it
trash-reading = Looking into it
trash-holds = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
trash-holds-on = { $items }, { $size } of it on { $drive }
trash-holds-on-some = { $items }, { $size } of it on { $count } other drives
trash-counting = { $items }. What the folders hold is still being counted
trash-at-least = At least { $size }
trash-emptying = Being emptied
trash-emptying-how = Being emptied. { $how }
trash-stop = Stop
trash-lost = The connection to the file service broke while the Trash was being emptied. What is still in it shows here once the service is back.
trash-ask = Empty the Trash?
trash-ask-count = { $count ->
    [one] { $count } item is deleted for good. This cannot be undone.
   *[other] { $count } items are deleted for good. This cannot be undone.
}
trash-empty-now = Empty the Trash
trash-keep = { $count ->
    [one] Keep it
   *[other] Keep them
}
trash-on-drive = The Trash of { $drive } holds { $size }
trash-on-drive-ask = Those files take space on the drive until its Trash is emptied.
eject-so = Eject
empty-and-eject = Empty it and eject
eject-not = Leave it in
trash-days = Delete for good after
trash-days-words = recycle bin empty by itself automatically days
storage-versions = Earlier versions of documents
trash-days-some = { $days ->
    [one] { $days } day
   *[other] { $days } days
}

keeps-words = thumbnails cache small pictures index what search knows clear free space
keeps-clear = Clear
keeps-nothing = Nothing is kept now
keeps-pictures = Small pictures of files
keeps-pictures-line = Made again when they are needed
keeps-clear-pictures = Clear the small pictures of files
keeps-index = What search knows
keeps-index-line = Built again when it is cleared
keeps-clear-index = Clear what search knows
earlier = Copies of earlier versions
earlier-words = previous versions file history backup snapshots restore
earlier-every-hour = Made every hour, kept for { $time }.
earlier-every-day = Made once a day, kept for { $time }.
earlier-none = None are made of your files.
earlier-unread = It is not known how long they are kept: { $why }
earlier-share = They take only the room of what was changed or deleted since.
earlier-week = a week
earlier-month = a month
earlier-quarter = three months
earlier-year = a year
earlier-hours = { $count ->
    [one] an hour
   *[other] { $count } hours
}
earlier-days = { $count ->
    [one] a day
   *[other] { $count } days
}
earlier-weeks = { $count ->
    [one] a week
   *[other] { $count } weeks
}
earlier-change = An administrator can change this
earlier-busy = An administrator is asked for
earlier-ask = How long are copies of earlier versions kept?
earlier-ask-line = The latest day keeps one of each hour, the latest week one of each day, and the time before that one of each week. Copies that are older are deleted, for everyone on this computer.
earlier-keep = For { $time }
earlier-so-now = They are kept so long now

## Drives and phones

drives = Drives and phones
drives-words = usb stick disk card reader camera phone photos disc dvd cd autoplay automount removable media eject everyone
plugged = When I plug something in
plugged-stick = Sticks and drives
plugged-phone = Phones and cameras
plugged-disc = Discs
plugged-notice = Show the notice
plugged-open = Open it in Atlas
plugged-photos = Bring in its photos
plugged-nothing = Do nothing
plugged-or = Or open it in Atlas, bring in its photos, or do nothing.
drives-never = Nothing on a drive or phone ever runs by itself. This cannot be turned off.
drives-everyone = Drives for everyone here
drives-yours = A drive you plug in is yours alone. An administrator can open one to all people of this computer.
drives-all-change = Everyone can change it
drives-take-back = Take back
drives-add = Add a drive...
drives-none-to-add = To add a drive, plug it in first.
drives-number = Drive { $number }
drives-away = Not plugged in
drives-plug-in = Plug it in to take it back

## Shared folders

shared = Shared folders
shared-words = network share smb samba nfs sftp ssh windows mac connect server nas map drive people family
shared-here = Shared from this computer
shared-nothing = Nothing is shared from this computer
shared-reading = Looking at what is shared
shared-look = { $who }, can look
shared-can-change = { $who }, can change
shared-network = Network
shared-share = Share a folder...
shared-share-title = Choose a folder to share
shared-change = Change
shared-end = End
shared-asks = An administrator is asked
shared-ended = { $folder } is no longer shared
shared-not-ended = { $folder } is still shared: { $why }
shared-places = Places on other computers
shared-no-places = No place on another computer is kept
shared-connect = Connect to one...
shared-forget = Forget
shared-place-guest = as a guest
shared-place-kept = as { $name }, password kept
shared-place-asks = as { $name }, asks each time
shared-place-asks-who = asks each time
shared-place-key = as { $name }, with your key
shared-place-own-key = with your key
shared-place-nobody = without a name
shared-forget-line = Forgetting a place also forgets its password. Nothing on the other computer changes.
shared-not-forgotten = The place on { $computer } was not forgotten: { $why }
shared-no-atlas = Atlas did not open: { $why }
shared-password = Set your sharing password...
shared-password-line = On another computer, sign in with your name, { $name }, and your sharing password.
shared-password-title = Your sharing password
shared-password-ask = Other computers use it with your name, { $name }, to open what is shared here. Choose another one than you sign in with.
shared-password-now = The password you sign in with
shared-password-new = New sharing password
shared-password-again = The same again
shared-password-set = Set password
shared-password-setting = It is being set
shared-password-empty = Type all three first
shared-password-not-same = This is not the same as the line above
shared-password-is-set = Your sharing password is set
shared-password-weak = Your sharing password is set. { $warning }
shared-password-not-set = It was not set, and nothing says why

## Power and lock

power = Power and lock
power-words = sleep suspend screen off blank battery lid password
power-search = turn the screen off sleep lid power button battery
lock-heading = Lock
lock-screen = Lock the screen
lock-on-lid = Lock when I close the lid, and whenever it sleeps
lock-on-sleep = Lock whenever it sleeps
lock-really = { $after } this computer locks, whatever longer time is chosen.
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

power-heading = Power
power-mode = Power mode
mode-saver = Saver
mode-balanced = Balanced
mode-full = Full speed
mode-denied = Only an administrator may change the power mode
what-uses-power = What uses power...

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
dev-copy-there = { $file } is there already, and a copy of a key takes no file's place. Save it under another name.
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
dev-show-folder = Show its folder
dev-show-folder-named = Show its folder { $name }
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
solid-in-contrast = In high contrast the taskbar is solid
solid-when-reduced = With reduced transparency the taskbar is solid
buttons = Buttons
titles = Titles
labels-never = Never, one button for each app
labels-when-room = While there is room
labels-always = Always
notification-area = Notification area
icons = Icons
icons-words = tray hide show network volume battery hidden arrow
icon-network = Network
icon-volume = Volume
clock = Clock
clock-date = Show the date
clock-seconds = Show seconds
battery = Battery
battery-percent = Show how full it is

previews = Previews
previews-show = Show the windows of an app when I rest on its button
previews-off = Turn on the previews first
preview-size = Size
preview-size-spoken = Size of previews
preview-medium = Medium
preview-wait = Wait
preview-peek = Show a window in its place when I rest on its preview
desktops-button = Desktops button
desktops-button-used = Once there are two desktops
desktops-button-always = Always
desktops-button-never = Never

## Desktop

desktop-page = Desktop
desktop-page-words = icons shortcuts virtual desktops workspaces corner show desktop
desktop-icons = Icons
icons-show = Show icons on the desktop
icons-hidden = Icons do not show
icons-files = What is in the Desktop folder
icons-files-words = files shortcuts usb stick drive
icons-drives = Drives plugged in
desktop-apps = Which icons the desktop has
desktop-apps-words = this pc my computer home recycle bin trash settings help terminal icon
desktop-terminal = Terminal
icon-order = Order
order-mine = Where I put them
order-name = Name
order-changed = Date changed
order-kind = Kind
order-size = Size
icons-grid = Line up on a grid
icons-arrange = Arrange by itself
icons-one-press = Open with one press, here and in Atlas
icons-on = On
icons-drag = Drag an app from the Super menu or a file from Atlas to put it on the desktop.
desktops-heading = Desktops
desktops-together = Switch all screens together
desktops-keep = Keep my desktops when I sign out
# In a language written from the right this is the top right corner.
corner = Top left corner
corner-off = Does nothing
corner-spread = Shows every window side by side
corner-overview = Shows every desktop
corner-desktop = Shows the desktop
showing-desktop = Showing the desktop
strip-shows = The end of the taskbar shows the desktop
strip-look = Look through the windows by resting there
strip-off = The end of the taskbar does not show the desktop
change-the-wallpaper = Change the wallpaper...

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
places-words = folders shortcuts home documents pictures music downloads computer
places-note = The column on the left of the Super menu. Turn a place on or off, or drag it to where you want it.
place-settings = Settings
place-help = Help
place-run = Run
place-show = Show in the Super menu
place-shown = Shown
place-hidden = Not shown
place-own-shown = Shown, added by you
place-own-hidden = Not shown, added by you
place-up = Move up
place-down = Move down
place-none = Select a place first
# At the end of the row of a folder.
place-own = Added by you
place-add = Add a folder...
place-add-title = Choose a folder for the Super menu
place-remove = Take out of the list
place-none-own = Select a folder that you added first
places-full = No more than { $most } folders can be added.

## Window layouts

layouts = Window layouts
layouts-words = snap tile arrange windows alt tab switcher overview side by side
snapping = Snapping
snap-bar = Show the layouts at the top while I drag a window
snap-picker = Show the layouts when I rest on the maximize button
snap-assist = Offer my other windows for the free places
snap-groups = Keep windows that lie side by side together
snap-shake = Shake a window to minimize the others
layouts-keys = { $keys } opens the layouts for the window in front.
switching = Switching windows
switch-windows-of = Windows of
switch-this-desktop = This desktop
switch-all-desktops = Every desktop
switch-on = On
switch-this-screen = The screen I am on
show-minimized = Show minimized windows too
side-by-side = Every window side by side
show-minimized-side-by-side = Show minimized windows too, side by side
show-titles = Show their titles

## Atlas

atlas = Atlas
atlas-words = file manager file explorer finder files folders nautilus dolphin
atlas-opening = Opening
open-at = A new window shows
open-at-words = start home this pc
open-at-home = Home
open-at-last = The folder that was open last
open-at-choose = Choose a folder...
open-at-title = Choose the folder that a new window shows
new-in = Folders from other programs
new-in-words = open links in a tab or a window
new-in-tab = In a new tab
new-in-window = In a new window
press = Open things with
press-words = single click double click
press-two = Two presses
press-one = One press
tab-row = Show the row of tabs with one tab too
ask-trash = Ask before moving to the Trash
ask-trash-words = recycle bin delete confirm tab bar
atlas-folders = Folders
view-default = Start in
view-words = default view icons list details tiles columns
view-same = Use one view for every folder
folders-first = Folders first
endings = Show endings of names
hidden-files = Show hidden files
shown-words = file name extensions file types dot files
folder-sizes = Sizes of folders
folder-sizes-here = On this computer's drives
folder-sizes-always = Always
folder-sizes-never = Never
small-pictures = Show small pictures
small-pictures-words = thumbnails preview photos icons network
folder-branches = Show the Git branch of folders
folder-branches-words = repository version control HEAD commit network
check-boxes = Boxes to tick on items
check-boxes-words = item check boxes select
check-boxes-touch = With a touch screen
check-boxes-always = Always
check-boxes-never = Never
units = Sizes count in
units-words = kilobytes megabytes gigabytes binary decimal
units-1000 = 1,000s (MB)
units-1024 = 1,024s (MiB)
views-forget = Forget every folder's own view
views-words = reset folders templates new file
views-forgotten = Every folder starts in the same view again, but Pictures, Videos and Downloads, which have one that fits them.
views-not-forgotten = The views were not forgotten: { $why }
templates-open = Open the templates folder
atlas-not-opened = Atlas did not open the folder: { $why }
atlas-lists = Sidebar and menus
lists-words = favorites quick access navigation pane right click context menu
sidebar = Sidebar
sidebar-order = Sidebar, drag to order
sidebar-join = New folders of Home join the sidebar
sidebar-reading = Your home is being read
favorites = Favorites
favorite-remove = Remove from Favorites
favorite-none = Select a favorite first
folder-show = Show in the sidebar
menu-of = Menu of
line-show = Show in the menu

## Default apps

default-apps = Default apps
default-apps-words = open with file associations file types always browser viewer editor
defaults-for = For
defaults-web = Web pages
defaults-mail = Mail
defaults-pictures = Pictures
defaults-music = Music
defaults-videos = Videos
defaults-text = Text
defaults-archives = Archives
defaults-folders = Folders
defaults-kinds = By kind of file
defaults-find = Find a kind or an ending, such as .md
defaults-none-found = No kind of file is called that
defaults-more-kinds =
    { $more ->
        [one] { $more } more is called that. Type more of its name.
       *[other] { $more } more are called that. Type more of the name.
    }
defaults-by-app = By app
defaults-nothing = Nothing yet
defaults-several = Several apps
defaults-systems = Use the system's
defaults-install = Install
defaults-no-app = No app here opens it
# The app runs in a window of Terminal.
defaults-in-terminal = { $app } in Terminal
defaults-part-of-dukovo = { $app }, part of Dukovo
defaults-web-links = Links to the web
defaults-mail-links = Links that write a mail
defaults-links = Links that begin with { $scheme }:
defaults-opens = Opens { $kind }.
defaults-opens-more = Opens { $kind } and { $more } more.
defaults-change = Change...
defaults-has = Can use { $file }.
defaults-has-more =
    { $more ->
        [one] Can use { $file } and { $more } more file.
       *[other] Can use { $file } and { $more } more files.
    }
defaults-files-more = { $files } and { $more } more
defaults-take-back = Take back...
defaults-take-back-ask =
    { $count ->
        [one] Take the file back from { $app }?
       *[other] Take { $count } files back from { $app }?
    }
defaults-take-back-note = { $files }. What { $app } has open now it can read until it is closed.
# The app works in one of the folders at its own place.
defaults-take-back-closes = { $files }. { $app } works in a folder of these, so it closes first.
defaults-take-back-so = Take back
defaults-leave = Leave them
defaults-silent = What opens files is not known: { $why }
defaults-held-silent = Which files the apps can use is not known: { $why }

## Documents

documents = Documents
documents-words = save autosave versions history backup draft paper letter a4 print
documents-saving = Saving
documents-save = Documents save
documents-by-themselves = By themselves
documents-when-asked = When I press Save
documents-when-leaving = Also when I go to another window
documents-saved-already = They save by themselves
documents-versions = Earlier versions
documents-keep = Keep them
documents-keep-spoken = Keep earlier versions
documents-keep-fewer = Fewer as they get older
documents-keep-none = No new ones
documents-room = Room, at the most
documents-keeps-none = No new versions are kept
documents-room-now = Now
documents-room-none = None yet, and { $most } at the most for each app
documents-room-taken = { $size }, and { $most } at the most for each app
# What the screen reader calls the bar beside an app's name.
documents-share = { $app }, of all earlier versions
# The row of the versions that were found again on a drive without saying whose
# they are, and the same in the lines below: "Clear the earlier versions of …".
documents-unknown-app = Unknown app
documents-of-unknown-app = an unknown app
documents-clear = Clear
documents-clear-of = Clear the earlier versions of { $app }
documents-clear-ask = Clear the earlier versions of { $app }?
documents-clear-note =
    { $count ->
        [one] One version, { $size }, goes for good. The documents stay as they are.
       *[other] { $count } versions, { $size }, go for good. The documents stay as they are.
    }
documents-clear-leave = Leave them
documents-never-saved = Never saved
documents-none-unsaved = What you write and do not save is listed here until you save or delete it.
# After what it begins with: "Markdown, today", "Paint, December 11".
documents-draft =
    { $when ->
        [today] { $app }, today
        [yesterday] { $app }, yesterday
       *[before] { $app }, { $day }
    }
# With how much it holds: "Markdown, today, 46 words".
documents-draft-holds =
    { $when ->
        [today] { $app }, today, { $holds }
        [yesterday] { $app }, yesterday, { $holds }
       *[before] { $app }, { $day }, { $holds }
    }
documents-open = Open
documents-open-of = Open { $title }
documents-delete = Delete
documents-delete-of = Delete { $title }
documents-delete-ask = Delete { $title }?
documents-delete-note = It was never saved, so you cannot get it back. The app deletes it the next time you use it.
documents-delete-leave = Keep it
documents-no-app = The app is not on this computer any more
documents-not-opened = The app did not start: { $why }
documents-paper = Paper
documents-paper-size = Size
documents-paper-spoken = Paper size
documents-letter = Letter
documents-a4 = A4

## Installed apps, and their own settings

installed-apps = Installed apps
installed-apps-words = programs applications software app settings preferences options
installed-note = The apps you installed. Settings that an app has of its own are on its page.
installed-none = No app is installed.
installed-version = Version { $version }
installed-of = { $name } { $version }
installed-by-since = { $maker } · installed { $day }
installed-since = Installed { $day }
installed-and-opened = { $said } · { $opened }
installed-may-use = May use
# Why the app asks, in its own words.
installed-why = “{ $why }”
installed-asks-nothing = This app asks for nothing.
installed-ends = What you take back ends at once. For the internet and folders the app closes first.
# The folders of the person's that the app works in at their own places.
installed-works-in = Folders it works in
installed-take-back = Take back…
installed-takes-back = The app is being closed
installed-take-back-asks = Take “{ $folder }” back from { $app }?
installed-take-back-says = { $app } closes first, with all that it started. What it changed in the folder stays as it is.
installed-take-back-so = Take back
installed-take-back-not = Leave it
installed-taken-back = { $app } does not have “{ $folder }” any more
installed-not-taken-back = The folder was not taken back: { $why }
installed-places-unread = Which folders the app works in is not known: { $why }
installed-keeps = What it keeps
installed-own-files = Its own files
installed-files-count = { $count ->
    [one] 1 file
   *[other] { $count } files
}
installed-at-least = at least { $size }
installed-clear = Clear…
installed-clearing = They are being deleted
installed-keeps-nothing = It keeps no files here
installed-clear-asks = Delete what { $app } keeps?
# $size is with its unit, and may say "at least".
installed-clear-says = { $count ->
    [one] 1 file, { $size }, is deleted: all that { $app } keeps for you, such as its settings and what you made in it and saved nowhere else. If { $app } is open, it closes first. What it may use stays as it is.
   *[other] { $count } files, { $size }, are deleted: all that { $app } keeps for you, such as its settings and what you made in it and saved nowhere else. If { $app } is open, it closes first. What it may use stays as it is.
}
installed-keyring-too = Delete its passwords in your keyring too
installed-clear-so = Delete
installed-cleared = What { $app } kept is deleted
installed-not-cleared = Not all that it keeps is deleted: { $why }
installed-keyring-stays = Its files are deleted. Its passwords stay in your keyring: { $why }
# What an app adds to the system, on its page. The person has a say in each.
installed-also = Also
installed-notices-banner = With a banner
installed-notices-quiet = Quietly, in the center only
installed-notices-off = Not at all
installed-starts = Starts by itself
installed-at-sign-in = When I sign in
installed-keys = Keys that work everywhere
installed-key = { $keys }: { $does }
# $why says what has the keys, or why no app can have them.
installed-key-taken = { $why } The page Shortcuts gives this other keys.
installed-settings = Its own settings
installed-no-settings = This app has no settings here. It may have some in its own window.
installed-fixed = Its settings cannot be changed here now. Open the app, or open Settings from the desktop.
installed-unread = What the app says of itself could not be read: { $why }
installed-not-run = The app does not do it: { $why }
found-of-app = { $what } - { $app }

## Startup apps

startup-apps = Startup apps
startup-apps-words = autostart sign in log on boot launch open again
startup-apps-note = These start when you sign in. No app can turn itself on.
startup-none = No app starts when you sign in.
startup-add = Add an app...
startup-search = Search apps
startup-remove = Remove
# What the screen reader calls the button of one app.
startup-remove-app = Remove { $name }
startup-took = Took { $seconds } s
startup-gone = Not on this computer any more
startup-none-called = No app is called that.
startup-all-added = Every app is in the list already.
startup-unknown = The installed apps are not known.
startup-full = No more than { $most } apps start when you sign in.
open-again = Open my apps again
sign-in = At sign-in

## Added by you

own-programs = Added by you
folder-unnamed = This folder cannot be added, as its name is not text.
own-programs-words = own programs scripts commands launchers custom
own-programs-note = Your own programs and scripts. They stand in the Super menu with the other apps, and only you see them.
own-add = Add a program...
own-none = Programs you add yourself show here.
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
own-desktop = The desktop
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

# The heading over what the person's apps added, such as web apps.
added-by-apps = Added by your apps
added-by-apps-words = web apps sites pwa remove uninstall
added-by-apps-note = What you let an app add to the Super menu, such as a web app of your browser. Only you see it.
added-by-apps-by = Added by { $app }
added-by-apps-remove = Remove...
# What the screen reader calls the button of one.
added-by-apps-remove-named = Remove... { $name }
added-by-apps-question = Remove { $name }?
added-by-apps-goes = It goes out of the Super menu, and { $app } lets go of it too. What it saved in { $app } stays until you clear it there.
added-by-apps-stayed = It was not removed: { $why }
added-by-apps-remove-it = Remove it
added-by-apps-removing = It is being removed.

## Screen capture

screen-capture = Screen capture
screen-capture-words = screenshot screenshots print screen picture of the screen snip frame bar
screen-capture-note = Pictures of a part of the screen, a window or a whole screen. Each is saved as PNG and copied, ready to paste.
shot-folder = Pictures go to
shot-folder-words = folder save location where screenshots
shot-folder-title = Choose the folder for pictures of the screen
shot-folder-gone = This folder is not there now. If it is on a drive, plug that in before you take a picture.
shot-begins = The bar begins with
shot-an-area = An area
shot-as-last = What I took last
shot-area = An area
shot-stays = The frame stays until I press Enter
shot-stays-note = You can then move it and change its size before the picture is taken.
shot-window = A window
shot-shadow = Its shadow is in the picture
shot-pointer-label = The pointer
shot-pointer = It is in the picture
shot-keys = Its keys are on

## Units of a slider

unit-percent = %
unit-seconds = { " " }s
unit-a-second = { " " }a s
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
keyboard-words = keys typing language repeat
typing = Typing
layout-label = Layout
layout-words = language keymap
layout-note = It is the same for everyone on this computer, so a change asks for an administrator's password.
layout-asking = The last change waits for the password
repeat-delay = Wait before repeating
short = Short
long = Long
repeat-rate = Repeat
try-it = Try it here
keys-worth-knowing = Keys worth knowing
super-key-note = Super is the key with a logo on it, between Ctrl and Alt.
key-super-menu = Super menu
key-switch = Switch windows
key-every-window = See every window
key-desktops = Desktops
key-clipboard = Clipboard history
key-half = Half of the screen
key-center = Notifications
key-lock = Lock
every-key = See and change every key...
hard-to-press = If keys are hard to press
hard-to-press-note = Sticky keys, slow keys and moving the pointer by keyboard are under

## Shortcuts

shortcuts = Shortcuts
shortcuts-words = keys hotkeys keyboard bindings chords change
shortcuts-find = Find a shortcut
shortcuts-how = Press a key on the right to change it.
shortcuts-none-found = No shortcut has these words or keys.
shortcuts-windows = Windows
shortcuts-desktops = Desktops
shortcuts-panels = The Super menu and the panels
shortcuts-pictures = Pictures of the screen
shortcuts-aids = Seeing, typing and brightness
shortcuts-own = Yours
shortcuts-apps = Given to apps
shortcut-press = Press the new keys...
shortcut-press-hint = Backspace leaves it with no key. Escape keeps the one it had.
shortcut-none = No key
shortcut-never = Cannot be changed
shortcut-as-built = As built
shortcut-turn-off = Turn off
shortcut-remove = Remove
# What the screen reader calls the links of one row.
shortcut-as-built-of = As built: { $name }
shortcut-turn-off-of = Turn off: { $name }
shortcut-remove-of = Remove: { $name }
shortcut-of = { $app }: { $does }
shortcut-and = { $before }, { $next }
shortcut-taken = { $keys } is taken: { $by }.
shortcut-instead = Use it here instead
shortcut-adds = Add a shortcut...
shortcut-new = Add a shortcut
shortcut-opens = What it opens
shortcut-seeks = Search apps, tasks and pages of Settings
shortcut-own-note = A program of your own is here once it is on the page Added by you.
shortcut-choose-again = Choose another...
shortcut-keys = Its keys
shortcut-press-here = Press here, then the keys
shortcut-new-hint = Escape stops waiting.
shortcut-waits = { $press } { $hint }
shortcut-stays = Stays as it was: { $keys }
shortcut-add = Add
shortcut-cancel = Cancel
shortcut-no-app = Choose what it opens first
shortcut-no-keys = Press its keys first
shortcut-full = No more than { $most } shortcuts of your own are kept.
keys-type = { $keys } types. Hold Ctrl, Alt or Super with it.
keys-reader = { $keys } is the screen reader's, as is every key with Insert.
keys-desktop = { $keys } is kept for the desktop. Hold Ctrl or Alt with it too.
keys-never = { $keys } cannot be changed: { $by }.
keys-not-first = { $keys } cannot be here, as these are several keys: press a digit or a function key.
keys-none-such = { $keys } cannot be here.
keys-no-key = No shortcut can have this key.
keys-of-reader = Caps Lock or Insert with a key

does-switch = Switch windows
does-switch-back = Switch windows, the other way
does-switch-app = Switch the windows of this app
does-switch-app-back = Switch the windows of this app, the other way
does-spread = See every window
does-spread-app = See the windows of this app
does-look-through = See the desktop through the windows, while held
does-close = Close the window
does-window-menu = The window's menu
does-pane = Into the terminal in an app's window, and back, which closes it there
does-pane-switch = Between the terminal in an app's window and the app
does-layouts = Snap the window into a layout
does-snap-left = Window to the left half
does-snap-right = Window to the right half
does-snap-up = Window up, then maximized
does-snap-down = Window down, then minimized
does-screen-before = Window to the screen before
does-screen-after = Window to the screen after
does-clear = Show the desktop, and the windows again
does-overview = Every desktop with its windows
does-desktop-new = New desktop
does-desktop-close = Close this desktop
does-desktop-before = The desktop before
does-desktop-after = The desktop after
does-carry-before = Window to the desktop before
does-carry-after = Window to the desktop after
does-super-menu = Super menu
does-search = Search in the Super menu
does-orb-menu = The Super button's menu
does-run = Run a command
does-files = Your files
does-settings = Settings
does-clipboard = Clipboard history
does-app = An app of the taskbar, by its place
does-new-window = A new window of that app
does-taskbar = To the taskbar's buttons
does-area = To the notification area
does-center = The notifications
does-notices-close = Close the notifications that show
does-card = To the question that waits, and back
does-stop-clients = Stop all AI clients
does-terminal = Terminal
does-lock = Lock the screen
does-sleep = Sleep
does-end = End the desktop at once
does-secure = The computer's own menu and passwords
does-console = The consoles
does-picture-part = Picture of what you mark
does-picture-window = Picture of the window
does-picture-screen = Picture of the screen
does-magnify = Magnify the screen, and more
does-magnify-less = Magnify it less
does-magnify-off = Turn the magnifier off
does-screens-back = The screens as they were before a change
does-lens = Magnify in a lens, or the whole screen
does-colors = The color filter
does-larger = Everything larger
does-smaller = Everything smaller
does-mouse-keys = Move the pointer with the number pad
does-turn-reader = Screen reader on or off
does-touchpad = Touchpad on or off
does-brighter = Brighter screen
does-darker = Darker screen
does-brightness-next = The next brightness
does-darkest = The least brightness
does-louder = Louder
does-quieter = Quieter
does-mute = Sound off or on
does-reader = The screen reader, while it is on

## AI assistants

ai-assistants = AI assistants
ai-assistants-words = ai clients agents chatbot stop take back allow box log model context protocol mcp what was done
ai-about = An AI assistant of your choice can use this computer’s apps through their own commands. You say yes to each one.
ai-none-built-in = None is built in.
ai-how = How to connect one
ai-none = No AI assistant uses your apps
ai-stop-all = Stop all AI clients
ai-stopped = All AI clients are stopped, and nothing is taken from any of them. To let them go on, press the mark “AI clients are stopped” on the screen and choose “Let AI clients go on”.
# $what names one thing or more, such as "what Notes Helper may do in Mail".
ai-not-kept = Taken back, but this computer’s disk did not take that yet: { $what }. If the desktop starts again before it does, it may be done again. Freeing some room helps.
ai-asking = Asking what AI clients may do…
ai-silent = the service for AI clients does not answer
ai-clients = Clients
# The name of a line of the list for the screen reader.
ai-choose = What { $name } may do
ai-works-in = works now, in { $app }
ai-is-app = an app
ai-is-plugin = plug-in of { $app }
ai-is-terminal = what you type in a terminal
ai-is-program = a program outside any box
ai-is-box = { $count ->
    [one] a box with { $folder }
   *[other] a box with { $folder } and { $more } more
}
ai-may-use-more = { $apps }, and { $count } more
ai-may-use-none = No app yet
ai-today = { $count ->
    [one] 1 action today
   *[other] { $count } actions today
}
ai-used-today = last used today
ai-used = last used { $day }
ai-not-used = not used yet
ai-stop = Stop
ai-stop-of = Stop { $name }
ai-take-back = Take back...
ai-take-back-of = Take back what { $name } may do
ai-take-back-question = Take back what { $name } may do?
ai-take-back-note = What it does now ends. It may use no app of yours until it asks again and you say yes.
ai-take-back-all = Take it all back
ai-take-back-in = Only in { $app }
ai-outside = { $name } runs outside a box: it can reach all your files without asking.
ai-start-in-box = Start it in a box...
ai-box-title = Start { $name } in a box
ai-box-note = In a box it has the folders you pick and nothing else of yours. For everything more it asks you. A program that runs already cannot be put into one: end it, and type this in a terminal, with your folder in place of ~/Code and the program’s own name at the end.
ai-box-writes = What it writes in these folders is run by you, if you build or start it later.
ai-box-copy = Copy the command
ai-box-copied = The command is copied
ai-box-help = More about boxes
ai-in = { $name } in { $app }
ai-app = The app
ai-offers-nothing = { $app } offers AI clients nothing now.
ai-looks = Looks: no question
ai-asks = Asks each time
ai-not-again = Don’t ask again
ai-never = Never
ai-why = Why
ai-fixed = cannot be loosened
ai-conversation = Asks in each conversation
ai-administrator = An administrator’s yes, each time
ai-class-looks = Show or look something up
ai-class-reads = Read what is yours in it
ai-class-changes = Change something in it
ai-class-conversation = Read what says most about you
ai-class-asked = What cannot be undone, or what others see
ai-class-never = What only you do
ai-settings-looks = Look a setting up
ai-settings-reads = Read what you set
ai-settings-changes = Change how things look and move
ai-settings-asked = Change what is for everyone here
ai-settings-never = Permissions, accounts, passwords, this page
ai-desktop-looks = See which apps and windows are open
ai-desktop-reads = Read window titles and desktop names
ai-desktop-conversation = Read your notifications
ai-desktop-changes = Open apps, arrange windows, turn quick settings
ai-desktop-asked = Close windows, shut down, answer notifications
ai-desktop-never = Press and type anywhere, unlock the screen
# $what is one of the lines above; what the screen reader calls the choice.
ai-choice-of = { $what }, for { $name }
# What of an app is asked about, by the titles of its commands.
ai-titles-more = { $titles }, and { $count } more
# $since is one of ai-since-*, and $until one of ai-until-*.
ai-loosened = { $since }, { $until }
ai-loosened-some = { $some } of { $all }, { $since }, { $until }
ai-since-today = since today
ai-since-day = since { $day }
ai-until-back = until you take it back
ai-until-ends = until it ends
ai-until-conversation = until its conversation ends
ai-until-locks = until you lock the screen, or { $time }
ai-each-holds = You have AI clients ask about every change. That holds until you turn it off below.
ai-done = What was done
ai-not-done = Asked for: { $what }
ai-more-done = { $count ->
    [one] 1 more thing that changed nothing
   *[other] { $count } more things that changed nothing
}
ai-said-yes = you said yes
ai-said-no = you said no
ai-not-answered = nobody answered
ai-not-asked = no question
ai-failed = it did not work
ai-not-allowed = not offered to AI clients
ai-put-back = Put back
ai-log = The whole log
ai-log-less = Only the last
ai-log-reading = Reading the log…
ai-log-most = These are the last { $most }. “actions log” in a terminal has every one.
ai-ask-each = Ask about every change, also those I loosened
ai-why-title = What no AI client may ever do
ai-why-lock = Sign-in, lock and secure screen
ai-why-lock-is = They prove that you are there.
ai-why-questions = Dukovo’s own questions
ai-why-questions-is = A client that answers its own question has no question.
ai-why-clients = What clients may do, and Stop
ai-why-clients-is = It could give itself more.
ai-why-permissions = Permissions and startup apps
ai-why-permissions-is = They would stay after the conversation.
ai-why-accounts = Accounts and managers
ai-why-accounts-is = They decide who you are.
ai-why-passwords = Passwords, keys and codes
ai-why-passwords-is = What was read cannot be taken back. It can have one filled in without seeing it.
ai-why-capture = Starting a capture
ai-why-capture-is = A picture of the screen holds everything at once.
ai-why-pressing = Pressing and typing anywhere
ai-why-pressing-is = No question could say what such a press will do. Clients use named commands.
ai-why-windows = Private and administrator windows
ai-why-windows-is = They are marked as not for others.
ai-why-clipboard = Clipboard history
ai-why-clipboard-is = It holds what you copied long ago.

## Overview and Security check
overview = Overview
overview-words = privacy kept promises internet tracking telemetry sent spying account ai remembers history clear
overview-says = What Dukovo keeps to, and where you can see that it does.
promise-kept = kept
promise-kept-spoken = Kept. { $says }
promise-is-built = Dukovo is built so.
promise-is-looked-at = Looked at just now.
promise-reading = Reading…
promise-sent = Nothing about you is sent
promise-went = This month Dukovo itself went to the internet { $count ->
    [one] once
   *[other] { $count } times
}, { $what }.
promise-went-since = Since { $day } Dukovo itself went to the internet { $count ->
    [one] once
   *[other] { $count } times
}, { $what }.
promise-what = { $what ->
    [time] for the time
    [updates] for updates
    [apps] for apps
    [time-updates] for the time and for updates
    [time-apps] for the time and for apps
    [updates-apps] for updates and for apps
   *[all] for the time, for updates and for apps
}
promise-went-none = No time is noted this month at which Dukovo itself went to the internet.
promise-went-unknown = How often Dukovo itself went to the internet is not known: { $why }
promise-each = See each
promise-each-spoken = See each time that Dukovo went to the internet
promise-each-title = When Dukovo itself went to the internet
promise-each-says = The clock asks a time server, and the updater asks the update server. For updates and known flaws of your apps, their catalogs and makers are asked. None is told anything about you. A line stays for 90 days.
promise-each-apps = A maker’s server sees that somebody at your address has the app. Only you see which makers were asked for the apps that you alone have.
promise-each-not = Not in this list: a time or update server that did not answer, what your apps do, what you ask for yourself, a report of a problem that you send, the names of servers that are looked up, what stays in your own network, and alerts, logs, backups, certificates and key servers that an administrator set up.
promise-for-time = For the time
promise-for-updates = For updates
promise-for-apps = For apps
promise-times = { $count ->
    [one] once, at { $time }
   *[other] { $count } times, the last at { $time }
}
promise-search = What you search here stays here
promise-search-why = The search has no connection of its own.
promise-search-rules = See its rules
promise-account = No account with anybody is needed
promise-account-here = Yours, { $name }, is on this computer only.
promise-account-not-here = Yours is not in this computer’s list of accounts.
promise-account-unknown = Where yours is could not be read: { $why }
promise-ai = No AI is on unless you connected one
promise-ai-count = { $count ->
    [0] No AI client was let in.
    [one] 1 AI client was let in by you.
   *[other] { $count } AI clients were let in by you.
}
promise-ai-asking = Asking which AI clients were let in…
promise-ai-unknown = Which AI clients were let in is not known: { $why }
remembers = What this computer remembers
remembers-files = Files you opened
remembers-copies = What you copied
remembers-copies-gone = Gone when you sign out
remembers-searches = What you looked for in Atlas
remembers-30-days = For 30 days
remembers-last = The last { $count }
remembers-hours = { $count ->
    [one] For 1 hour
   *[other] For { $count } hours
}
remembers-not = Not at all
remembers-clear = Clear
remembers-clear-files = Clear the files you opened
remembers-clear-searches = Clear what you looked for in Atlas
remembers-cleared = It is empty
remembers-none = Nothing is remembered
remembers-files-cleared = The list of files you opened is empty. The files are where they were.
remembers-searches-cleared = What you looked for in Atlas is forgotten.
remembers-not-cleared = It was not cleared: { $why }
remembers-docd-silent = the service for files did not answer
security-check = Security check
security-check-words = safe safety firewall updates password virus hacked points check fix ssh accounts clock snapshots alerts
points-says = Dukovo looks at these points each morning. Nothing of it leaves this computer.
points-all = All points
points-heading = { $count ->
    [0] Security check, nothing open
    [one] Security check, 1 point open
   *[other] Security check, { $count } points open
}
points-open = { $count ->
    [0] No point is open
    [one] 1 point is open
   *[other] { $count } points are open
}
points-more = { $count ->
    [one] 1 more point is open
   *[other] { $count } more points are open
}
points-in-order = { $count ->
    [0] No point is in order
    [one] 1 point is in order
   *[other] { $count } points are in order
}
points-among = Among them { $names }. { $checked }
points-of-network = the firewall
points-of-updates = updates
points-of-accounts = accounts
points-of-time = the clock
points-of-services = services
points-of-backups = copies of earlier files
# $day is one of the three words.
points-checked = { $day ->
    [today] Checked today at { $time }.
    [yesterday] Checked yesterday at { $time }.
   *[other] Checked { $date }.
}
points-kept = { $count ->
    [one] You keep 1 as it is.
   *[other] You keep { $count } as they are.
}
points-skipped = { $count ->
    [one] 1 could not be looked at.
   *[other] { $count } could not be looked at.
}
points-are-open = Open
points-are-kept = You keep these as they are
points-are-in-order = In order
points-are-skipped = Could not be looked at
points-again = Check again
points-now = Check now
points-looking = Dukovo is looking now
points-looked = This computer was checked just now.
points-not-looked = This computer was not checked: { $why }
points-never = This computer was not checked yet
points-never-more = Dukovo looks each morning, about five, or after the computer starts.
points-administrators = Only an administrator of this computer can see what the check found
points-administrators-more = What is open would show others where the computer is weak.
points-unread = What the check found cannot be read
points-odd = Its file is not one that this version of Settings reads.
points-keep = Keep it
points-keep-of = Keep it: { $point }
points-take-up = Take it up again
points-take-up-of = Take it up again: { $point }
points-what = What to do
points-what-of = What to do: { $point }
points-turn-on = Turn it on
points-turned-on = The firewall is on. Check again to see it here.
points-help = More in Help
points-found = Found: { $found }
points-in-a-terminal = With commands, in a terminal:
point-reachable = What other computers reach
point-reachable-why = Each open port is a way in, so it should be one you know of.
point-rules = The firewall’s rules
point-rules-why = A rule that lets everything in opens what no service asked to open, such as a program you run yourself.
point-firewall = The firewall
point-firewall-why = Without it, every computer in the network reaches what listens on this one.
point-ssh-passwords = Passwords over SSH
point-ssh-passwords-why = Machines on the internet guess passwords all day. A key cannot be guessed.
point-ssh-who = Who may sign in over SSH
point-ssh-who-why = Each account that may is one more password to guess, a forgotten account’s too.
point-blocking = Blocking of those who guess passwords
point-blocking-why = Who guesses passwords may otherwise go on for as long as they like.
point-passwords = The accounts’ passwords
point-passwords-why = Anyone at the keyboard can sign in to an account without one.
point-administrators = The administrators
point-administrators-why = Without one, nobody can repair, update or set up this computer.
point-updates = Updates
point-updates-why = An update mends flaws that others know of.
point-update-check = The look for updates
point-update-check-why = While nobody looks, nobody hears of an update that mends a flaw.
point-clock = The clock
point-clock-why = With a wrong clock, websites, mail and updates are refused, and files have wrong times.
point-services = Services
point-services-why = What a service did before it gave up, such as a backup, is not being done.
point-warnings = Early signs of trouble
point-warnings-why = What runs full or hot is easier to mend before it fails.
point-hardware = The last test of the hardware
point-hardware-why = A part that fails can take your files with it.
point-processor = Flaws of the processor
point-processor-why = Through one, a program may read what another has in memory.
point-alerts = Alerts
point-alerts-why = An alert that reaches nobody warns nobody.
point-snapshots = Copies of earlier files
point-snapshots-why = They bring back a file that was deleted or overwritten by mistake.
sec-101 = The firewall lets everything in from everywhere
sec-101-do = Remove the rule that lets everything in, and open only what others have to reach.
sec-102 = The firewall is off
sec-102-do = Turn it on. If it goes off again, its service says why.
sec-110 = Passwords sign in over SSH
sec-110-do = Put your key on this computer, see that it signs in, and then turn passwords off in the settings of SSH.
sec-111 = Any account may sign in over SSH with its password
sec-111-do = Name the people who may in the settings of SSH, or let only keys sign in.
sec-112 = Those who guess passwords are not blocked
sec-112-do = Turn blocking on again. A network that you trust can be left out of it.
sec-120 = An account has no password
sec-120-do = Have its person sign in and set one. If nobody uses the account, disable it.
sec-121 = No account is an administrator
sec-121-do = Make an account an administrator. While there is none, that goes only from the computer’s boot menu.
sec-130 = An update is waiting
sec-130-do = Install it and restart when it suits you. If it does not start well, the computer goes back to the version before.
sec-131 = Nobody looked for updates in a long time
sec-131-do = See that this computer is connected to the internet, and look for updates. The answer says what is in the way.
sec-140 = The clock was not set by a time server
sec-140-do = See that this computer is connected to the internet, and that “Date and time” takes the time from there.
sec-150 = A service gave up
sec-150-do = Have it explain why, mend the cause, and start it again.
sec-160 = No copies of earlier files are made
sec-160-do = Turn on the service that makes them, for the home folders and the shared ones.
sec-170 = No alert reached anybody for a day
sec-170-do = See why each way out failed, mend it, and send a test.
sec-180 = The processor has a flaw that is not closed
sec-180-do = Install the firmware that waits, or the newest one of the computer’s maker. Until then, run only programs you trust.

## Accessibility

accessibility = Accessibility
accessibility-words = a11y vision hearing disability ease of access
seeing = Seeing
less-transparency = Less transparency
less-motion = Less motion
more-time = More time to read messages that go away
logical-cursor = Arrow keys follow the order of mixed-direction text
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
no-filter = There is no filter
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
slow-keys-wait = Slow keys wait
slow-keys-off = Slow keys are off
mouse-keys = Move the pointer with the number pad
mouse-keys-by = { $keys } turns this on and off.
mouse-keys-speed = Pointer speed
mouse-keys-ramp = Time to full speed
mouse-keys-off = The number pad does not move the pointer

## Search

index-words = find files index folders content inside spotlight locate windows search
index-files-heading = Files
index-files = Find files as well as apps
index-files-words = super menu index
index-off = Files are not in search now
index-inside = Look at what is inside files
index-remember = Remember my searches
index-remember-words = history privacy recent searches battery power
index-battery = Work on battery too
index-ready = Ready
index-unknown = It is not known now how far search is
index-nothing = No files are in search for this account
index-names-some = Names: { $count } files so far
index-names-all = Names: all { $count } files
index-inside-some = Inside files: { $read } of { $all }
index-inside-all = Inside files: all { $count }
index-goes-on = It goes on when you are not busy.
index-stays-here = Nothing leaves this computer.
index-notes = { $first } { $then }
index-broken = What search knew could not be read, and is built again.
index-unwatched = { $count ->
    [one] One folder more than can be watched is looked at every 15 minutes.
   *[other] { $count } folders more than can be watched are looked at every 15 minutes.
}
index-in = Where it looks
index-out = What it leaves out
index-lists-words = exclude include add folder rebuild
index-all-but = Everything but what is below
index-names-inside = Names and inside
index-names-only = Names only
index-folder-in = { $name }, in { $folder }
index-built = Build folders in { $folder }
index-made-again = Made again by programs
index-away = Sticks, phones and other computers
index-when-asked = Looked through when you ask
index-you-left = You left it out
index-put-in = Add
index-add = Add a folder...
index-add-title = Choose a folder to have in search
index-leave-out = Leave out a folder...
index-leave-out-title = Choose a folder to leave out of search
index-again = Build it again
index-takes = It takes { $size } on { $drive }.
index-list-full = Not more than { $most } folders can be here
index-is-in = It is in search already.
index-is-out = It is not in search.
index-in-left-out = It is in { $folder }, which is left out. Remove that first.
index-is-away = What can be taken out or is on another computer is looked through when you ask.
index-not-this = This folder cannot be in search as a whole.
index-not-home = Your home cannot be left out. Search can be turned off for files above.
index-not-done = It could not be done: { $why }

## Date and time

date-and-time = Date and time
date-words = clock calendar time zone 12 24 hour
time-zone = Time zone
time-zone-words = city country region
find-zone = Find a city, a country or a zone
date-and-city = { $date } · { $city }
over-network = Set the clock over the network
no-place = No place is called that.
on-the-taskbar = On the taskbar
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
no-such-page = Settings has no page “{ $page }”.
# Settings was opened at one of its settings, which the page does not have.
no-such-setting = This page has no setting “{ $setting }”.
# As above, and the page has it on another computer or while another setting is on.
setting-not-here = “{ $setting }” is not here: this computer does not have it, or another setting turns it off.
