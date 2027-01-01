# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

## The window

preview-window-title = { $name }: preview
preview-list-name = Previews
preview-list-waits = The previews show here once the app is built.
preview-list-empty = The app has no previews yet.
preview-list-no-match = No preview has this name.
preview-find = Find a preview
preview-count =
    { $count ->
        [one] { $count } preview
       *[other] { $count } previews
    }
preview-is-broken = It does not build
preview-to-look-at =
    { $count ->
        [one] { $count } thing to look at
       *[other] { $count } things to look at
    }
preview-shown-with = Shown with

## The menus

bar-file = File
bar-view = View
bar-differences = Differences { $count }

## Commands

preview-open-another = Open another app…
preview-save-picture = Save the picture…
preview-save-all-pictures = Save all pictures…
preview-save-pictures = Save its pictures…
preview-copy-picture = Copy the picture
preview-open-in-editor = Open in the editor
preview-show-code = Open it in the editor
preview-look-at-element = Look at it in the inspector
preview-show-element-code = Show its line in the editor
preview-copy-element-path = Copy its place in the tree
preview-show-printed = What it printed
preview-hide-printed = Close
preview-follow = Follow the code
preview-start-again = Start it again
preview-play-game = Play
preview-next-frame = Step
preview-frame-before = Step back
preview-show-frame = Show a frame
preview-pace-game = Pace
preview-begin-game = Start the game again
preview-larger = Larger
preview-smaller = Smaller
preview-real-size = Real size
preview-set-search = Find a preview
preview-choose = Show a preview
preview-copy-name = Copy its name
preview-show-panel = What it is shown with
preview-open-variant = Open this one
preview-only-this-theme = Only this theme
preview-copy-example = Copy
preview-read-more = More about previews
preview-take = Take the new one
preview-take-chosen = Take the new one
preview-leave = Leave it
preview-leave-chosen = Leave it
preview-take-all-of-preview = Take all of this preview
preview-take-all = Take all
preview-allow = Always allow
preview-allow-once = Allow once
preview-refuse = Don't allow

## Why a command cannot be used now

preview-has-no-picture = There is no picture yet.
preview-has-none = There is no preview yet.
preview-not-started = The app has not started yet.
preview-is-largest = It is as large as it gets.
preview-shows-whole = All of it shows.
preview-is-real-size = It has its real size.
preview-is-gone = There is no preview with this name any more.
preview-compares = The pictures are being compared.
preview-has-no-game = The app shows no game.
preview-is-first-frame = No frame before it is kept.
preview-no-element = Nothing of the app is there now.

preview-printed-title = What it printed
preview-printed-nothing = It printed nothing.

## What the window shows

view-one = One
view-all = All at once
view-reader = Reader's view
view-differences = Differences
viewing-view = View
viewing-list = List of previews
viewing-panel = Shown with
viewing-redrawn = Show redrawn parts

## What a preview is shown with

with-theme = Theme
theme-dark = Dark
theme-light = Light
theme-high-contrast = High contrast
with-text = Text
with-language = Language
with-language-name =
    { $language ->
        [ar] Arabic
        [ar-EG] Arabic, Egypt
        [bg] Bulgarian
        [ca] Catalan
        [cs] Czech
        [da] Danish
        [de] German
        [de-DE] German
        [el] Greek
        [en] English
        [en-GB] English, United Kingdom
        [en-US] English
        [es] Spanish
        [es-MX] Spanish, Mexico
        [et] Estonian
        [fa] Persian
        [fi] Finnish
        [fr] French
        [fr-CA] French, Canada
        [he] Hebrew
        [hi] Hindi
        [hr] Croatian
        [hu] Hungarian
        [id] Indonesian
        [it] Italian
        [ja] Japanese
        [ko] Korean
        [lt] Lithuanian
        [lv] Latvian
        [nb] Norwegian
        [nl] Dutch
        [pl] Polish
        [pt] Portuguese
        [pt-BR] Portuguese, Brazil
        [ro] Romanian
        [ru] Russian
        [sk] Slovak
        [sl] Slovenian
        [sr] Serbian
        [sv] Swedish
        [th] Thai
        [tr] Turkish
        [uk] Ukrainian
        [vi] Vietnamese
        [zh] Chinese
        [zh-CN] Chinese, simplified
        [zh-Hans] Chinese, simplified
        [zh-Hant] Chinese, traditional
        [zh-TW] Chinese, traditional
       *[other] { $language }
    }
with-long-words-name = Long words
with-long-words = Long words
with-direction = Direction
lines-left-to-right = Left to right
lines-right-to-left = Right to left
with-size = Size
with-own-size = { NUMBER($width, useGrouping: "false") } × { NUMBER($height, useGrouping: "false") }
extent-own = Its own
extent-small = 400 × 640
extent-medium = 760 × 520
extent-wide = 1280 × 760
with-scale = Scale
with-motion = Motion
motion-full = Full
motion-reduced = Reduced
with-permissions = Permissions
permissions-as-asked = As asked
permissions-everything = All allowed
permissions-no-network = No network
permissions-nothing = All refused
with-clock = Clock
hour-now = Now
hour-midnight = Before midnight
hour-year-end = New Year's Eve
hour-leap-day = February 29
with-region = Region
with-region-name =
    { $region ->
        [BR] Brazil
        [DE] Germany
        [EG] Egypt
        [FR] France
        [GB] United Kingdom
        [IN] India
        [JP] Japan
        [US] United States
       *[other] { $region }
    }
with-in-short = { $theme }, { $text }, { $language }
with-back-to-usual = Back to usual
with-is-usual = Everything is as usual.
with-is-changed = Not as usual
with-changed =
    { $count ->
        [0] None changed
       *[other] { $count } changed
    }

## The preview that shows

one-picture-name = { $title }, the app itself
one-builds = Building the previews…
one-starts = Starting the app…
# $permission is the permission's name in the manifest, and $kind the same with
# "-" for each ".".
one-asks =
    { $kind ->
        [devices-camera] Allow { $app } to use the camera?
        [devices-microphone] Allow { $app } to use the microphone?
        [screen-capture] Allow { $app } to see the screen?
        [location] Allow { $app } to know where this computer is?
        [contacts] Allow { $app } to use your contacts?
        [calendar] Allow { $app } to use your calendar?
        [notifications] Allow { $app } to show notifications?
        [background] Allow { $app } to run with no window open?
        [fonts] Allow { $app } to see which fonts you have?
       *[other] Allow { $app } to use “{ $permission }”?
    }
one-asks-preview = Preview: your answer is for this preview alone.
one-notice-preview = Preview

## The bar over a game, and the line below it

pace-tenth = ⅒ speed
pace-quarter = ¼ speed
pace-half = ½ speed
pace-full = Full speed
pace-double = Double speed
game-pace = Pace
game-seed = Seed { $seed }
game-line = Frame of the game
game-frame = Frame { $frame }
game-facts =
    { NUMBER($took, minimumFractionDigits: 1, maximumFractionDigits: 1) } ms · { $count ->
        [0] nothing drawn again
        [one] { $count } part, { $percent }% of the window
       *[other] { $count } parts, { $percent }% of the window
    }

## What is wrong

trouble-errors =
    { $count ->
        [one] { $count } error in { $file }, line { NUMBER($line, useGrouping: "false") }.
       *[other] { $count } errors, the first in { $file }, line { NUMBER($line, useGrouping: "false") }.
    }
trouble-errors-stays =
    { $count ->
        [one] { $count } error in { $file }, line { NUMBER($line, useGrouping: "false") }. The last picture stays until it builds.
       *[other] { $count } errors, the first in { $file }, line { NUMBER($line, useGrouping: "false") }. The last picture stays until it builds.
    }
trouble-errors-nowhere =
    { $count ->
        [one] The app does not build.
       *[other] The app does not build: { $count } errors.
    }
trouble-not-listed = The previews could not be listed: { $reason }
trouble-no-such-preview = No preview is called “{ $name }”. The first one shows.
trouble-not-started = The app did not start: { $reason }
trouble-ended = The app ended: { $how }. The last picture stays.
trouble-closed = The app closed its last window.
trouble-silent = The app runs, but has shown nothing yet. It may hang as it starts.
trouble-said-name = What went wrong

## The status line

status-shown = Shown { DATETIME($at, timeStyle: "medium", timeZone: "UTC") }
status-builds-first = Building for the first time
status-builds = building again…
status-does-not-follow = not following the code
status-after = { $seconds } s after
status-after-saving = { $seconds } s after you saved { $file }
status-after-saving-files =
    { $count ->
        [one] { $seconds } s after you saved
       *[other] { $seconds } s after you saved { $count } files
    }
status-alive = Press, type and scroll in it: it is the app itself
status-leave = Escape twice leaves the app
status-does-not-build = { $file } does not build.
status-app-does-not-build = The app does not build.
status-not-started = The app did not start.
status-ended = The app ended.
status-closed = The app closed.
status-silent = The app has shown nothing yet.
status-looked-so = This is how it looked at { DATETIME($at, timeStyle: "medium", timeZone: "UTC") }
status-press-the-error = Press the error to open the file there
status-kept-up-to = Kept up to step { $step } of { $steps }
status-kept-up-to-since = Kept up to step { $step } of { $steps }: { $why }
status-kept-otherwise = After step { $step } the app went another way than before
status-kept-nothing-since = Shown from its beginning: { $why }
status-kept-nothing-hung = Shown from its beginning: the app before did not answer
status-kept-nothing-stopped = Shown from its beginning: the app had ended by itself
status-kept-nothing-ended = Shown from its beginning: the app ended as it did the steps again
status-kept-nothing-endless = Shown from its beginning: the steps took too long to do again
status-variants =
    { $count ->
        [one] { $count } variant
       *[other] { $count } variants
    }
status-variants-to-look-at =
    { $count ->
        [one] { $count } variant, { $wrong } to look at
       *[other] { $count } variants, { $wrong } to look at
    }
status-variants-draws = Drawing the variants…
status-variants-failed = The variants could not be drawn.
status-enter-opens = Enter opens the chosen one
status-differing =
    { $count ->
        [one] { $count } of { $all } pictures differs.
       *[other] { $count } of { $all } pictures differ.
    }
status-compares = Comparing the pictures…
status-not-compared = The pictures could not be compared.
status-compared = `dukovo test`, { DATETIME($at, timeStyle: "short", timeZone: "UTC") }, { $seconds } s
status-accept = In a terminal: { $command }

## All at once

all-name = The preview in every variant
all-draws = Drawing the variants…
all-failed = The variants could not be drawn: { $reason }
all-variant =
    { $name ->
        [dark] Dark
        [light] Light
        [high-contrast] High contrast
        [german] German
        [long-words] Long words
        [arabic] Arabic, right to left
        [text-200] Text at 200 percent
        [small] Small, 400 wide
        [no-network] Light, network refused
       *[other] { $name }
    }
all-variant-failed = { $variant }: { $reason }
all-finding = { $variant }: { $what }
all-findings =
    { $count ->
        [one] { $variant }: { $what }, and { $count } more
       *[other] { $variant }: { $what }, and { $count } more
    }

## Reader's view

reader-title = What the screen reader says, in order
reader-waits = The app has not said what it holds yet.
reader-unnamed = { $kind } without a name
reader-line = { $kind }, { $words }

## Pictures that differ

differences-name = Pictures that differ
differences-title = { $preview }, { $look }
differences-look =
    { $theme ->
        [light] light
        [high-contrast] high contrast
       *[other] dark
    }, { $percent } percent{ $lines ->
        [rtl] , right to left
       *[other] { "" }
    }
differences-look-of =
    { $variant ->
        [compact] narrow
        [regular] of middle width
        [expanded] wide
        [grayscale] in gray
        [red-green] as with red-green blindness
        [red-green-weak-red] as with weak red
        [blue-yellow] as with blue-yellow blindness
       *[other] { $variant }
    }
differences-before = Before
differences-now = Now
differences-differs = What differs
differences-new = a new picture
differences-checksum = not the same; only a checksum is kept of how it was
differences-unread = the one before cannot be read: { $reason }
differences-places =
    { $count ->
        [one] { $count } place, { $percent } percent
       *[other] { $count } places, { $percent } percent
    }
differences-none = No picture differs
differences-no-pictures = No pictures are kept
differences-how-to-keep = Write #[dukui::preview(golden)] on a preview, and its pictures are compared here.
differences-failed = The pictures could not be compared: { $reason }

## No previews yet

none-title = No previews yet
none-words = This is the app as it starts. A preview shows it in any state you name, without pressing your way there. Put this in src/main.rs:

## The person's editor

editor-not-started = { $program } did not start: { $reason }
editor-failed = { $program } did not open the file: { $how }
editor-in-a-terminal = { $program } runs in a terminal, which this window has none of. Set VISUAL to an editor with a window of its own.
editor-none = No editor was found. Set VISUAL to the program of yours.

## Files

files-open-title = The folder of the app
files-save-all-title = A folder for the pictures
files-written = { $name } was written.
files-not-written = { $name } was not written: { $reason }
files-copied = The picture was copied.
files-not-copied = The picture was not copied: { $reason }
files-writing = Writing the pictures…
files-all-written =
    { $count ->
        [one] { $count } picture was written into { $name }.
       *[other] { $count } pictures were written into { $name }.
    }
files-not-all-written = The pictures were not all written: { $reason }
files-test-written = The test { $name } was written. Its last line is yours to write.
files-test-not-written = No test was written: { $reason }
files-not-opened = { $name } was not opened: { $reason }
files-app-failed = The window of { $name } failed: { $how }. `dukovo preview` in its folder says why.
