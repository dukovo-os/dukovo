terminal(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

terminal - shells in the tabs of a window of the desktop

# SYNOPSIS

*terminal* [*--stay*] [_command_ [_argument_...]]

*terminal* *--help* | *--version*

# DESCRIPTION

terminal shows a window in the desktop (*desktop*(1)) and runs your
shell in it, on a terminal of its own. Each tab of the window is a
shell of its own. With a _command_, the first tab runs that in place of
the shell; a tab closes when what it runs ends, a window with its last
tab, and terminal with its last window.

With *--stay*, before the _command_, the first tab does not close by
itself, so that what a program prints and ends can be read: it says the
exit status that the program ended with, or the signal that ended it, and
closes at a key. The desktop's Run box starts a command that only prints
this way (*desktopd*(8)).

It is a program of the system, _/system/commands/terminal_, in every
Dukovo, and is updated with it (ADR 1063). It runs with your access, as
the shell it starts has to, and comes to the desktop as a program of
your own. The desktop knows its windows as the app
*org.dukovo.terminal*.

A program in a tab finds an xterm: _TERM_ is *xterm-256color* and
_COLORTERM_ is *truecolor*. terminal reads xterm's control sequences,
with 256 and 24-bit colours, the other screen that full-screen programs
draw on, the mouse for programs that ask for it, and pastes that are
marked as such. A window that is resized has its text laid out anew,
long lines wrapped to the new width.

The shell is the one your account signs in to, which _SHELL_ names. It
is not started as a login shell: you have signed in, and it has the
environment terminal was started with.

# IN AN APP'S WINDOW

An app that you allow it can show terminal in a part of its window
(*windowd*(1), *A TERMINAL IN AN APP'S WINDOW*). The desktop starts one for it
with *--pane*, which is for the desktop alone: by hand it ends after five
seconds. It is this same terminal with your shell, outside the app's sandbox,
and the app neither reads what is there nor types in it. The tabs lie in a row
beneath the title bar.

The shell starts in the folder that the app names, if the app has that one open
itself and no link leads there. The app can put a line at the prompt, which is
marked as its own and runs when you press Enter (*nukesh*(1)). What you drop
there is not taken if it holds the end of a line or another control character.

If the app closes its window or ends, terminal closes too where every tab is at
a prompt at which you typed nothing, with nothing else running in it. Else it
goes on in a window of its own, which says so until you press a key.

# TABS

The tabs lie in the window's title bar, between the parts of the bar
the desktop keeps: its icon at the left, and at the right the strip the
window is moved by and its three buttons. The bar between the tabs
moves the window too. If you choose *Full title bar for this app* in
the window's menu, the desktop draws the whole bar from then on and the
tabs lie in a row of terminal's own beneath it.

A tab is named by the title its program sets. Without one it is named
by what runs in it, or, at the shell's prompt, by the folder the shell
is in, with _~_ for your home. The window's title is the name of the
tab in front.

A tab is as wide as its name needs, between 96 and 220 pixels. When
there are more tabs than fit, they narrow, a name that is cut ending in
an ellipsis; when they do not fit at 96 pixels either, the row scrolls,
with an arrow at each end, and the wheel over the row moves it.

The tabs in the title bar go with the bar, in whichever look you chose
for the desktop (*windowd.json*(5), *LOOK*): on a dark bar they are as
dark, on the light scheme's pale bar they are pale with dark names,
and in the high contrast scheme they are black with white lines, the
tab in front lined in the scheme's yellow. The tab in front is a part
of the page under it and is the page's colour in every look, as is a
row of terminal's own beneath a full title bar.

A tab that is not in front shows a blue dot once its program has
written something, and an amber one once it has rung the bell, until
the tab is brought to the front.

The pointer is the beam between letters over text a drag would select,
and the arrow over the tabs, over the scroll bar and over the text of
a program that asked for the mouse; with *Shift* held, which selects
there too, it is the beam again.

With the pointer:

- The left button on a tab brings it to the front. Held and moved, it
  carries the tab along the row to another place.
- The cross on a tab, or the middle button anywhere on it, closes it.
- The *+* after the last tab opens a new one.

A new tab's shell starts in the folder the shell of the tab in front is
in. Closing a tab hangs up on what runs in it (SIGHUP), as closing the
window does for every tab.

# KEYS

These keys are terminal's own, and no program in a tab gets them:

*Ctrl+Shift+T*
	Opens a tab.

*Ctrl+Shift+W*
	Closes the tab in front.

*Ctrl+Shift+N*
	Opens another window.

*Ctrl+Tab*, *Ctrl+Shift+Tab*
	Brings the next tab to the front, or the one before.

*Ctrl+Alt+1* to *Ctrl+Alt+8*, *Ctrl+Alt+9*
	Brings the tab at that place to the front; 9 is the last.

*Ctrl+Shift+PageUp*, *Ctrl+Shift+PageDown*
	Moves the tab in front a place to the left, or to the right.

*Ctrl+C*
	Copies what is selected. With nothing selected, the program gets it,
	as the interrupt it is.

*Ctrl+Shift+C*, *Ctrl+Insert*
	Copies what is selected.

*Ctrl+V*, *Ctrl+Shift+V*, *Shift+Insert*, the Paste key
	Pastes.

*Shift+PageUp*, *Shift+PageDown*
	Shows a page further back, or further on.

*Ctrl+Shift+Home*, *Ctrl+Shift+End*
	Shows the first line kept, or the end.

*Ctrl++*, *Ctrl+-*, *Ctrl+0*
	Makes the text of the window larger or smaller, between 8 and 40
	pixels, or as it started, 14.

The letters are those of the keys whatever layout types: Ctrl+Shift+T
is the same key in a Greek layout. Every other key goes to the program
as xterm sends it. Keys are read in the layout the desktop types in,
dead keys put their accent on the next letter, and a held key repeats
as the desktop says.

# SCROLLING BACK

Each tab keeps the last 10,000 lines that left its screen. The wheel
shows them, three lines a notch, and so do the keys above. While there
is something kept, a bar at the window's right edge shows where the
view is, and is moved by its thumb. Typing and pasting show the end
again.

A program that draws on the other screen keeps no lines: it gets the
wheel as its arrow keys. A program that asked for the mouse gets the
wheel and the buttons itself; hold *Shift* to have them for terminal.

# COPY AND PASTE

The left button selects: held and moved, by character; a second click
selects a word and a third a line; with *Alt*, a block. *Shift* with a
click reaches from where the selection started to the pointer. Moved
past the upper or the lower edge of the text, the view follows.

What is copied has a line end where a line ended, and none where a
long line was wrapped. Copying takes the selection away, so that the
next Ctrl+C is the program's.

The right button copies what is selected, and pastes when nothing is.

A paste is sent to the program as typed, between the marks of a paste
if the program asked for them, so that a shell does not run a pasted
line before you press Enter. Control characters other than tabs and
line ends are left out of a paste: a text copied from a page cannot
press a key you did not. A paste of more than a megabyte is not
pasted.

A text that an AI client put on the clipboard (*windowd*(1), *AI CLIENTS*)
is not pasted at once: the window says that it was copied by an AI client, and
by which. Paste again, by any key or button, to use it; half a second after the
words showed is the soonest, and a key that is held does not count. Esc puts the
words away, and so does any other key, which does what it does.

When you press Enter in a tab, terminal tells the window server, with
that key press and the tab's terminal, so that the command typed there
can be known as yours (*windowd*(1), *THE PERSON'S TYPING*). A paste, a
drop, a key that repeats and text that a program or a menu sends tell
it nothing. A program's questions, such as those for the colors and the
version, are answered with fixed words and numbers, never with text the
program chose.

A line that an app puts at your prompt is no paste: terminal asks the shell to
show it, and the shell says below it who put it there and runs it only at your
Enter (*nukesh*(1), *Lines that an app puts there*). A key that you hold from
before does not reach it. Only Dukovo's own shell is asked, and only where it is
the shell you sign in to: a tab with another shell, or with a _command_, takes
no lines.

Text dropped on a window is pasted in its tab in front. Files dropped there are
typed as their paths with a space after each, between single quotes where a
shell would take a character in them for something else.

The clipboard is the desktop's one (*desktop*(1), *CLIPBOARD*). A
program in a tab may put text on it (OSC 52) and never reads it. micro
and lazygit of the catalog copy this way (ADR 0892): what is copied in
them is pasted anywhere in the desktop, and what was copied elsewhere
is pasted into them with *Ctrl+V*, as typed.

# THE TASKBAR

A program says how far it is with *ESC ] 9 ; 4 ;* _state_ *;* _percent_
*ST*, or ended by *BEL*, and the window's button on the taskbar shows it
(*desktopd*(8)). _state_ is 0 for none, 1 for going on, 2 for failed, 3
for busy, with how far not known, and 4 for paused. _percent_ is from 0
to 100; a failure or a pause without one is of what was done. The button
shows what the tab in front says, or else what another tab says.

What a program said is cleared when the shell marks the end of a command
or its prompt (_ESC ] 133 ;_ *D* or *A*), as *nukesh*(1) does unless its
marks are turned off, so that an interrupted program leaves nothing on
the button. With a shell that marks neither, it stays until a program
says 0, the terminal is reset or the tab closes.

A bell in any tab, while the window has not the keyboard, has the button
ask for the person until the window has it.

# SCREEN READER

terminal says what its windows hold to the desktop's screen reader
(*desktop-reader*(8), *dukovo-accessibility*(7), ADR 0885): the row of
tabs, each tab by its name and its place, and the screen of the tab in
front, with its rows and its cursor. It builds none of it while no
reader listens.

What a program writes in the tab in front is read as on a console
(*consoled*(8), *SCREEN READER*): each line as it ends, a typed
character as the shell echoes it, and what a key moved the cursor onto
when nothing was written. What was written is told from what the
screen shows, so a line that a shell draws again for each key is not
said again. The reader's review keys walk the screen's rows
(*reader*(1), *KEYS*), and a braille display shows them.

A program that draws a whole screen may name what has its focus
itself, as on a console: *ESC ] 7700 ;* _text_ *ST*, or ended by
*BEL*, has the reader say _text_ at once. From then on what the
program draws is not read by its changes, until it leaves the
alternate screen or the terminal is reset.

The tabs behind the one in front are not read. A tab that the reader
asks for, with its *Enter* on the tab's place in the row, comes to the
front.

# THE WINDOW SERVER

When the desktop's window server is started again (*desktop*(1), *THE
SESSION*), terminal keeps its tabs: what runs in them runs on and its
output is kept. terminal connects to the new window server and shows
its windows again where they were. If none answers within 30 seconds,
terminal hangs up on its tabs and ends with status 1.

# OPTIONS

*--*
	What follows is _command_, though it start with a dash.

*-h*, *--help*
	Says how terminal is used.

*--version*
	Says which version of terminal this is.

# ENVIRONMENT

*WAYLAND_DISPLAY*, *XDG_RUNTIME_DIR*
	Where the desktop is, as *desktop*(1) sets them.

*SHELL*
	The shell a tab runs. Without it, the one your account names, and
	_/system/commands/nukesh_ without that.

*HOME*
	Your home folder, which a tab's name writes as _~_.

*LANG*
	The language its text is shaped for.

Set for what runs in a tab: _TERM_ and _COLORTERM_.

# FILES

_/system/resources/fonts/jetbrains-mono/_
	The typeface the text is drawn in, JetBrains Mono, which comes with
	Dukovo. A character it does not have is taken from another font
	beside it if one has it, then from a font that an installed bundle
	brings (*dukovo-font-index*(5), FOLDERS), and otherwise shows as an
	empty box.
	Lines and blocks (U+2500 to U+259F) are drawn by terminal itself,
	so that they meet from cell to cell.

# EXIT STATUS

0 when the last window closed. 1, with the reason, if there is no
desktop to show a window in, the typeface is missing, the first tab
could not be started, or the window server went and none came in its
place. 2 for an option terminal does not know.

# EXAMPLES

Start the desktop with it:

```
desktop terminal
```

A window whose first tab runs a program in place of the shell:

```
terminal top
```

# SEE ALSO

*desktop*(1), *windowd*(1), *windowd.json*(5), *nukesh*(1),
*reader*(1), *desktop-reader*(8), *dukovo-accessibility*(7)
