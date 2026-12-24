# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

## The window

trace-window-title = Trace
trace-window-title-of = { $name }: trace, { $length }
trace-window-title-at = { $name }: trace of { DATETIME($at, timeStyle: "short", timeZone: "UTC") }, { $length }
trace-window-title-on = { $name }: trace of { $day }, { DATETIME($at, timeStyle: "short", timeZone: "UTC") }, { $length }
trace-find = Find a call or a file
trace-reads = Reading the trace…
trace-not-read = This is no trace that can be shown
trace-nothing = Nothing was traced
trace-nothing-words = The app ended before its window.

## The menus

bar-file = File
bar-lanes = Lanes

## Commands

trace-open = Open a trace…
trace-save = Save…
trace-export = Export for Perfetto…
trace-again = Trace again
trace-show-commands = Commands
trace-show-frames = Frames
trace-show-threads = Threads
trace-show-calls = Calls
trace-show-all = Show all
trace-closer = Closer
trace-farther = Farther
trace-only-late = Only late frames
trace-set-search = Find a call or a file
trace-show-line = Show its line in the editor
trace-copy-it = Copy
trace-only-like-this = Only calls like this
trace-leave-out-like-this = Leave out calls like this
trace-close-in = Close in on it
trace-hide-lane = Hide this lane
trace-lane-up = Move up
trace-lane-down = Move down
trace-lanes-as-built = Lanes as built
trace-read-about-tasks = Tasks, in the guide
viewing-view = Below the lanes
view-flame = Flame graph
view-table = Table
view-details = Details

## Why a command cannot be used now

why-no-trace = There is no trace yet.
why-from-a-file = This trace is from a file. In a terminal: dukovo trace
why-runs = The app runs and is traced.
why-no-such-lane = This trace has none.
why-shows-all = All of it shows.
why-is-near = No less of it can show.
why-none-late = No frame was late.
why-nothing-chosen = Choose something in a lane first.
why-no-call = Only a call can be left out or shown alone.
why-no-line = It is from no line of the app's code.
why-no-code = The app's code is not at hand for a trace from a file.
why-no-lane = Choose a lane first.
why-last-lane = It is the only lane that shows.
why-is-first = It is the first.
why-is-last = It is the last.
why-as-built = The lanes are as built.

## The lanes

lanes-name = What the app did
lanes-more =
    { $count ->
        [one] { $count } more thread has no lane here.
       *[other] { $count } more threads have no lanes here.
    }
lanes-none = Every lane is hidden.
lane-commands = Commands
lane-commands-more = what you did
lane-frames = Frames
lane-frames-more = of its windows
lane-frames-each-second = { $count } a second
lane-windows = UI thread
lane-drawing = Drawing
lane-files = Files
lane-services = Services
lane-network = Network
lane-in-full =
    { $count ->
        [0] { $name }, { $more }, nothing in it
        [one] { $name }, { $more }, { $count } thing
       *[other] { $name }, { $more }, { $count } things
    }
lane-nothing-more = Nothing more there

## Times

time-seconds = { $value } s
time-milliseconds = { $value } ms
time-microseconds = { $value } µs
moment-0 = { $value } s
moment-1 = { NUMBER($value, minimumFractionDigits: 1, maximumFractionDigits: 1) } s
moment-2 = { NUMBER($value, minimumFractionDigits: 2, maximumFractionDigits: 2) } s
moment-3 = { NUMBER($value, minimumFractionDigits: 3, maximumFractionDigits: 3) } s
moment-4 = { NUMBER($value, minimumFractionDigits: 4, maximumFractionDigits: 4) } s
moment-5 = { NUMBER($value, minimumFractionDigits: 5, maximumFractionDigits: 5) } s
moment-6 = { NUMBER($value, minimumFractionDigits: 6, maximumFractionDigits: 6) } s
moment-7 = { NUMBER($value, minimumFractionDigits: 7, maximumFractionDigits: 7) } s
moment-8 = { NUMBER($value, minimumFractionDigits: 8, maximumFractionDigits: 8) } s
moment-9 = { NUMBER($value, minimumFractionDigits: 9, maximumFractionDigits: 9) } s

## What things are called

name-frame = a frame
name-wait = wait
name-view = view of { $name }
name-layout = layout
name-paint = picture
name-draw = draw
name-turn = a turn
name-own = the app
name-and-size = { $name } { $size }
name-and-time = { $name }, { $time }
in-full-frame = a frame, { $time }
in-full-late =
    { $missed ->
        [one] a late frame, { $time }, one picture of the screen went by
       *[other] a late frame, { $time }, { $missed } pictures of the screen went by
    }
in-full-call = { $name }, { $subject }, { $time }
place = { $file }:{ $line }
thread-windows = the UI thread
thread-drawing = the drawing thread
thread-other = the thread { $name }

## What is chosen

chosen-frame = Chosen: { $time }, one frame
chosen-time = Chosen: { $time }, { $frames ->
        [0] no frame
        [one] one frame
       *[other] { $frames } frames
    }
chosen-none = Shown: { $time }, { $frames ->
        [0] no frame
        [one] one frame
       *[other] { $frames } frames
    }
chosen-lost =
    { $count ->
        [1] One frame was lost here
        [2] Two frames were lost here
       *[other] { $count } frames were lost here
    }
flame-name = Flame graph
flame-nothing = Nothing was done in this time.
flame-nothing-found = Nothing of what you look for is in this time.

## The table

table-name = What was done
table-at = At
table-what = What
table-to = To
table-took = Took
table-waited = Waited
table-size = Size
table-from = From
table-cut =
    { $count ->
       *[other] The first { $count } of { $all } are listed. Choose a shorter time for the rest.
    }

## The panel

panel-name = Details
panel-took = Took
panel-took-of-frame = { $time } of this frame
panel-waited = Waited
panel-to = To
panel-calls = Calls
panel-calls-of = { $count } × { $name }
panel-calls-with-size = { $count } × { $name }, { $size }
panel-calls-more =
    { $count ->
        [one] and { $count } other
       *[other] and { $count } others
    }
panel-size = Size
panel-answer = Answer
panel-good = Good
panel-failed = { $error }
panel-some-failed = { $count } failed: { $error }
panel-shown = Shown
panel-in-time = In time
panel-never = Never
panel-late =
    { $missed ->
        [one] One picture late
       *[other] { $missed } pictures late
    }
panel-from = From
panel-on = On
panel-nothing = Choose something in a lane, and what it was is here.
panel-no-data =
    What was in the files is not kept here.
    --data keeps it.
panel-gave = What the app gave
panel-got = What it got
panel-data-cut = The first { $count } bytes

## What can be better

advice-file-read-in-run = A file was read in “run”, which holds up the window. “cx.spawn” does it beside.
advice-file-written-in-run = A file was written in “run”, which holds up the window. “cx.spawn” does it beside.
advice-file-read-in-view = A file was read in “view”, which runs for every change. Read it in a command, and keep the answer.
advice-file-written-in-view = A file was written in “view”, which runs for every change. Write it in a command.
advice-service-asked-in-run = A service was waited for in “run”, which holds up the window. “cx.spawn” does it beside.
advice-service-asked-in-view = A service was waited for in “view”, which runs for every change. Ask it in a command, and keep the answer.
advice-asked-in-run = { $whom } was waited for in “run”, which holds up the window. “cx.spawn” does it beside.
advice-asked-in-view = { $whom } was waited for in “view”, which runs for every change. Ask it in a command, and keep the answer.
advice-waited-in-run = The app waited in “run” ({ $call }), which holds up the window. “cx.spawn_blocking” does it beside.
advice-waited-in-view = The app waited in “view” ({ $call }), which runs for every change. Do it in a command, and keep the answer.
advice-worked-in-run = “run” worked for { $time }, which holds up the window. “cx.spawn_compute” does it beside.
advice-worked-in-view = “view” worked for { $time }, and it runs for every change. Do it in a command, and keep the answer.
advice-small-reads = { $file } was read in { $count } pieces of { $each }. “BufReader” reads more at once.
advice-opened = { $file } was opened { $count } times. Open it once and keep it.

## The status line

status-frames =
    { $count ->
        [one] { $count } frame, { $late } late.
       *[other] { $count } frames, { $late } late.
    }
status-calls =
    { $count ->
        [one] { $count } call, none lost
       *[other] { $count } calls, none lost
    }
status-calls-lost =
    { $count ->
        [one] { $count } call, { $lost } lost
       *[other] { $count } calls, { $lost } lost
    }
status-marks-lost = { $lost } marks of the app lost
status-slower = The app ran { $percent } percent slower for being watched
status-hint = Wheel: closer. Drag: choose
status-only = Only what you look for shows

## Files

files-open-title = Open a trace
files-not-read = { $name }: { $reason }
files-written = { $name } is written.
files-written-for-perfetto = { $name } is written. ui.perfetto.dev opens it.
files-not-written = { $name } was not written: { $reason }
again-runs = { $name } runs and is traced. Close it, and what it did shows here.
again-failed = It was not traced again: { $reason }
again-over = “dukovo trace” has ended.
copied = Copied

## Opening a line

editor-not-started = { $program } did not start: { $reason }
editor-failed = { $program } did not open the file: { $how }
editor-in-a-terminal = { $program } runs in a terminal, which this window has none of. Set VISUAL to an editor with a window of its own.
editor-none = No editor was found. Set VISUAL to the program of yours.
