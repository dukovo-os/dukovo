# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# These messages serve DukUI's own tests: the types they derive
# `CommandArg` and `Reason` on name them.

# The choices of `ArgOrder` in the arg tests.
arg-order-title = Title
arg-order-date-changed = Date changed

# The reasons of `TestError` and `TestFailure` in the arg tests.
test-error-disk-full = The disk is full.
test-error-no-access = Notes is not allowed to write to { $folder }.
test-error-unreadable = The note's file is damaged.
test-error-too-big = The note has { $lines } lines, which is { $limit } too many.
test-failure = The test failed. { $why }

# The choice of `SortOrder` in the prelude test.
sort-order-title = Title

# The choices of `Lid`, `Shade` and `Face` in the choice tests.
lid-sleep = Sleep
lid-dim = Turn off the screen
lid-nothing = Do nothing
shade-red = Red
shade-orange = Orange
shade-yellow = Yellow
shade-green = Green
shade-blue = Blue
shade-violet = Violet
face-bold = Bold
face-italic = Italic
face-underline = Underline

# The choices of the menu tests' `Order`.
order-title = Title
order-date = Date

# The choices of the tab tests' `SettingsPage`.
settings-page-general = General
settings-page-network = Network
settings-page-updates = Updates

# The pages of the terminal pane tests' `WorkPage`.
work-page-terminal = Terminal
work-page-notes = Notes

# The topics of the page stack tests' `Topic`.
topic-home = Home
topic-network = Network
topic-wifi = Wi-Fi

# The choices of the navigation pane tests' `Spot`.
spot-network = Network
spot-display = Display
spot-sound = Sound
spot-documents = Documents
spot-projects = Projects
spot-reports = Reports
spot-music = Music

# The pages of the tests of a window of pages, and what is on them.
place-sound = Sound
place-controls = Controls
place-rules = Rules
loudness-quiet = Quiet
loudness-medium = Medium
loudness-loud = Loud
place-show = Pages
place-loudness = Loudness
place-test = Test the Sound

# The game that the tests of plates and covers have under them.
scene-move = Move
scene-pause = Pause
scene-go-on = Go on
scene-again = Again
scene-leave = Leave

# The settings of the `Settings` derive's tests' `WritePrefs`.
write-prefs-wrap-lines = Wrap lines
write-prefs-font-size = Font size
write-prefs-wide-page = Wide page
write-prefs-preview = Preview

page-prefs-ground = Ground
page-prefs-wide = Wide
page-prefs-columns = Columns
ground-paper = Paper
ground-sand = Sand
write-window-another = Another

# A command whose words say which lid it is about.
lidded-close = Close: { $value }
    .title = Close

# A part that offers the commands of the window that holds it
# (src/part/holder_tests.rs).
office-tidy = Tidy
office-lock = Lock
drawer-pull = Pull
casket-lift = Lift

# The flow of steps of the tests of pages.
flow-go-to = Go to
flow-name = Name
flow-next = Next
flow-create = Create
flow-discard = Discard
    .confirm = Discard what you have entered?

# The copy of the tests of jobs.
copy-pause = Pause
copy-go-on = Go on
copy-stop = Stop
copy-show = Show
copy-step = Step
copy-back = Back
copy-fail = Fail
copy-first = Do this first
copy-ask-to-stop = Stop?
copy-more = More

# The recording of the tests of a ruler of time.
recording-go = Go
recording-keep = Keep
desk-clear = Clear
desk-open = Open
desk-page = Page
desk-burn = Burn
desk-find = Find
desk-join = Join
desk-forget = Forget
desk-visit = Visit
desk-sync = Sync
desk-move = Move
desk-query-places =
    .card = read where you have been

account-sign-in = Sign in
account-take = Take

topic-start = Start
topic-network = Network
topic-backups = Backups
topic-commands = Commands
tool-show = Go to
tool-path = Go to
tool-search = Search
tool-back = Back
tool-forward = Forward
