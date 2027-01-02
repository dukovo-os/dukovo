dukui-preview(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-preview - see a DukUI app as you write it

# DESCRIPTION

A preview is a function that gives an app, or one component of it, in a
state worth seeing. *dukovo preview* shows it alive on your own computer, be
it Linux, macOS, Windows or Dukovo, and shows it again within seconds of
each change you save. The same functions are the golden pictures of *dukovo
test* and what *dukovo check* looks at.

What shows is the app itself, drawn by the code that draws it on Dukovo, so
the picture is the same to the pixel. No test machine is needed.

# DECLARING ONE

```
#[dukui::preview]
fn a_thousand_notes() -> App {
    notes(sample::many())
}
```

The function takes nothing and returns an _App_ or a component. It may be in
any file of the app or of its libraries. Give it sample data as a test
does: its clock stands at the same moment each time, and what it asks of the
system is answered as a new account would.

*name* = _".."_
	What lists call it. Without it, the function's name as words: "A
	thousand notes".

*golden*
	*dukovo test* compares its picture with the one in _tests/pictures/_
	and fails when they differ. *dukovo test --accept* takes the new one.

*variants* = _Variants_
	The looks whose pictures are kept: _Variants::SCHEMES_ for dark, light
	and high contrast, for instance. Without it, the usual look alone.

*#[dukui::allow(*_rule_*, reason = *_".."_*)]* beside it lets the preview break
one rule of *dukovo-check*(7).

*sample_rows!("previews/week.csv")* gives a preview the rows of a chart, a list or
a table, as a _Vec_ of a type that derives serde's _Deserialize_. The path begins
at the project's folder. The file is a list of objects in _.json_, or in _.csv_ a row
in each line under the names of the columns, and an empty cell is _None_. A row
that does not fit is said with its line and its column. A change of the file
shows as one of the code does.

A preview is compiled as a test is, and is in no app that is packed. An app
that declares none is previewed as its own program starts.

# THE WINDOW

The app in the middle is alive. The previews are listed at its left, what it
is shown with is at its right, and the line below says when it was shown, how
long after the last change, and what did not work.

[[ *Key*
:[ *What it does*
|  Ctrl+1 to Ctrl+4
:  the preview alone, in every variant at once, as the screen reader reads
   it, and the golden pictures that differ
|  F9, Shift+F9
:  the list, and what it is shown with
|  Ctrl+L
:  the app's words made longer, as those of another language would be
|  Ctrl+E
:  the preview's code in your editor
|  Ctrl+S, Ctrl+Shift+S
:  writes the chosen picture, or all of them
|  F5
:  the preview from its beginning
|  F8
:  holds the game that the app shows, and has it go on
|  F7, Shift+F7
:  a held game's next frame, and the one before
|  Escape twice
:  leaves the app, whose keys are its own

The inspector of the app, *dukui-inspector*(7), opens with Ctrl+Shift+I. The
app as it was after a step shows in a window of its own, and *Make a Test of
This* writes a test into your project, which begins at that step.

An app that shows a game has a bar over it, which holds the game, goes a
frame on or back, and slows it down. The line below goes back over the frames
of the last minute, as they were drawn. *Show redrawn parts* marks what a frame
drew again.

# WHAT IT CANNOT REACH

A previewed app runs outside a sandbox, as any program you build does, and
DukUI keeps it from your own files and accounts:

- Its data folder, and the home that its choosers show, with a few sample
  files, are made for the preview and removed with it.
  Only the inspector saves among your own files, first in the project.
- A permission is asked for with the real card, and the answer is yours to
  pick each time.
- A notification shows over the preview, with *Preview* on it.
- An app that captures the screen gets a pattern that moves in place of the
  first thing it asks for, with no picker, at ten frames a second at the most.
- Terminal in a window of the app's is the system's title bar over an empty
  place. No shell runs.
- The keyring, the search and other apps answer as on a Dukovo that has none.

Code that goes past DukUI, such as _std::fs::write_ with a path of its own,
does what it says.

# WHEN A FILE CHANGES

*dukovo preview* and *dukovo run --watch* follow the files of the project that
the app is built from. Many files changed at once, as by a change of branch,
are one change, and a file saved while the app is built starts one more build
after it.

Words, icons, pictures and _bundle.toml_ are read again by the app that
runs. When code changed, the app is built and the new program is started
beside the old one. It is given the old one's recording, plays it, and takes
the old one's place in one frame, with the same windows, the same text in the
fields, and scrolled as far. Code that does not build says what is wrong, and
the last picture stays.

# RECORDINGS

A debug build of an app writes down what enters it, in memory: what the
person did, what its tasks and timers brought, and the times, random numbers
and settings that _cx_ gave. Played, the same app runs the same commands and
comes to the same state. While it plays, no task starts, no file is written
and nothing is sent.

A recording begins with what the app had stored. It holds up to 64 MB and
then keeps its beginning. It holds what was typed, but no _Secret_: that is
written as an empty one. It holds each document that was opened, up to 4 MB:
a larger one ends the recording, and so does one that is a folder of files.
It stays in the app's memory, but for these files:

- the one you save in the inspector, *dukui-inspector*(7);
- the one that a failed random run of *dukovo test* leaves in
  _target/dukovo/recordings/_;
- the one that an app leaves in its own data for its next build, under
  *dukovo run --watch*. The app removes it when it starts without being
  asked to play it.

*dukovo replay* starts the app from such a file. The app goes on from there,
but never writes what it stores, for the recording may be someone else's. In
a window of a computer that does not run Dukovo, DukUI's file calls then
reach no file but those made for the run. What the app opens by itself, as
with _std::fs_, is not held back there, so know what its commands do before
you play a stranger's recording.

A test takes a recording with _TestApp::recording_, reads one with
_Recording::read_ and plays it with _TestApp::replay_.

When a recording no longer fits the code, it is played as far as it does, and
*dukovo* says why it ended there:

[[ *It says*
:[ *What changed*
|  there is no _AddNote_ any more
:  the command was removed or renamed
|  _AddNote_ takes one thing more
:  the command has a new field
|  _AddNote_ takes something else now
:  a field has another type
|  _Loaded_ carried a _Library_, which no recording holds
:  the type of a field has no *#[derive(CommandArg)]* and no serde
|  _Came_ carried a document of more than 4 MB, which no recording holds
:  nothing: try it with a smaller document
|  _Load_ did not spawn that task
:  the command no longer starts the task whose answer comes next
|  the recording had no room for what came after
:  nothing: the app did more than a recording holds
|  not as it was from step 200 on
:  the app asks the clock or chance by itself, and not through _cx_

# FILES

_tests/pictures/_
	The golden pictures.

_target/dukovo/_
	Recordings of failed random runs, and what a picture that differs looks
	like now.

# ENVIRONMENT

*VISUAL*, *EDITOR*
	The editor that opens at a line of the code.

*DUKUI_RECORD*
	Set to 0, a debug build writes nothing down, and a change of the code
	starts the app afresh.

# SEE ALSO

*dukovo*(1), *dukovo-check*(7), *dukui*(7), *dukui-inspector*(7)

The handbook's chapter "Previews of DukUI apps".
