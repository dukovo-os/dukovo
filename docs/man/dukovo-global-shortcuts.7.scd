dukovo-global-shortcuts(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-global-shortcuts - keys that run an app's command while another program is in front

# DESCRIPTION

Some commands are wanted wherever the person is: a quick-entry window,
a call's microphone held open while a key is down, a screenshot. A
program that reads the keys typed in other programs is a keylogger, so
no program does. The window server, *windowd*(1), keeps these keys
itself. The Wayland protocol *dukovo_global_shortcuts_v1* is how a
program proposes a key for each such command, and how the window server
tells it that the key went down and that it was let go (ADR 1087).

A program that is a bundle's may bind the protocol. A program built with
the UI kit has nothing to do: a command's *global_shortcut* is proposed
by *cx.global_shortcut*, and a press arrives as the command, with the
person as its origin. This page is for whoever writes a toolkit, and for
the person who wants to know what an app may and may not be given.

# THE PROTOCOL

The protocol's file is _dukovo-global-shortcuts-v1.xml_ of the window
protocols. The program binds *dukovo_global_shortcuts_v1*, version 2,
and proposes with *propose*(command, label, key):

*command*
	The program's own ID of the command, at most 128 bytes. The window
	server tells the program of a key by it.

*label*
	What the person reads for the command, in the person's language, at
	most 200 bytes. Spaces at its ends are left out, and a character that
	shows as nothing is written as its number.

*key*
	One chord, as an app writes a shortcut: modifiers joined by plus
	signs, then a key's name or the character it types, at most 64
	bytes: _Ctrl+Alt+Space_, _Super+Shift+S_.

An empty command, a label that is empty or only spaces, an overlong
text and one that is not UTF-8 are the error *bad_text*, and a
proposal for more than 32 commands is the error *too_many*; each ends
the program's connection, as a protocol error does. A key that names
no chord is not an error: it is answered *refused*.

The window server answers each proposal once, with one of these events,
at once or when the person has chosen:

*accepted*(command, key)
	The command has the key it proposed, in the form the window server
	keeps it.

*changed*(command, key)
	The command has the key the person chose in place of it.

*refused*(command, reason)
	The command has no key. The reason is a number:
	*0* the key is not one chord that names a key;
	*1* it has no Ctrl, Alt or Super, so it is typed with;
	*2* the window server or the desktop keeps it;
	*3* another program holds it;
	*4* the person did not allow a key for the command;
	*5* the program is no bundle's, so no answer can be kept for it.
	A number of a later version means the same as *4*.

*changed* or *refused* comes again for a command the person already
answered, when they change its key on the page *Shortcuts* of *settings*(1)
or take it away there.

*pressed*(command)
	The key of the command went down.

*released*(command)
	The key, or one of its modifiers, was let go.

*run*(command), since version 2
	The person pressed the button of the command on the app's page in
	*settings*(1). See *A BUTTON IN SETTINGS*.

A program is told of its own commands and of no key it did not propose.
Its proposal of a command it has already proposed replaces the earlier
one; one the person already answered gets that answer again. The
object's *destroy* ends the program's shortcuts and leaves what the
person answered as it is.

# WHICH KEYS

A key is given only if it has Ctrl, Alt or Super with it: any other key
is typed with, and would take what the person types in every program.
These keys are the window server's and are never an app's:

- every chord of its own: the keys that switch consoles, end the
  session, lock the screen and start a terminal (Ctrl+Alt+F1 to
  Ctrl+Alt+F12, Ctrl+Alt+Del, Super+L, Ctrl+Alt+T), the aids' and the
  mouse keys' chords, and the secure key;
- Super with no other modifier, and the other keys the window manager
  takes (*desktop*(1));
- Alt with the key above Tab, which switches among one app's windows;
- the keys that the person gave the desktop instead of those, or to an app
  of their choice (*keys* in *windowd.json*(5)). One of the keys above that
  the person took from the desktop can be had;
- the keys of the screen reader (*reader*(1)).

A key that another app holds cannot be had: the first app to have a key
keeps it while its program is connected and proposes it.

For a key the window server keeps and for one another app holds, the
person is asked on a card to press another. The program hears nothing
until they do: *changed* with their key, or *refused* with reason 4.

# THE PERSON'S ANSWER

A proposal that can be had and was never answered is put to the person
on a card of the window server's (*windowd*(1), *CARDS*), one at a time.
It names the app, the label and the key. *Allow*
keeps the key, *Change key* takes the next chord the person presses,
and *Don't allow* keeps a refusal. A card nobody answers goes after a
minute: the program is told *refused* with reason 4, and
nothing is kept, so that the person can be asked again.

After a card that was refused or that nobody answered, the app has to wait
for its next one: a minute, and twice as long each time in a row, up to an
hour. What it proposes meanwhile, and what else it has waiting, is
*refused* with reason 4 at once, and nothing is kept of it. A card that the
app takes back while it shows, by proposing the command again, by
*destroy* or by ending, counts as one nobody answered from the second in a
row on. The wait is the bundle ID's, whichever of its programs proposes. It
ends when the person allows a key of the app's, or the desktop is started
again. A key the person already answered for is answered as ever.

A key the person chose may be one that cannot be had, such as one that
another app holds. The card then says why and asks for another.

The answers are kept for the bundle's ID, which the runner of the
program's sandbox vouched for and which no program chooses, in the
person's settings (*windowd.json*(5), *GLOBAL SHORTCUTS*). The person
changes or removes one by editing that file, which the desktop reads
again when it changes.

# WHEN A KEY FIRES

A key fires while the person's session is open and this desktop is in
front, whichever window has the keyboard: not while the session is
locked or the consoles are in front. The key goes to the program that
proposed it and to no window. While a key is down and the session
locks, or another desktop comes in front, the program is sent
*released*.

In a screen session (*windowd*(1), *A SCREEN SESSION*) the key of an app
that does not run starts the app. The program is sent *pressed* once it
has proposed the command again, if it does within 30 seconds.

A key that is held down does not repeat: a program is sent one
*pressed*, and one *released* when the key or a modifier of it is let
go.

# A BUTTON IN SETTINGS

An app's page in *settings*(1) can have buttons, each with a command of the
app's (*bundle.toml*(5), ADR 1273). As the person presses one, the app is sent
*run* with the command's ID. It needs no proposal and no key.

The person alone can have it sent. *bundled*(8) says that Settings asks, and
that the installed version's signed manifest has the button with that command.
The window server says that the person pressed it: in a window of Settings that
lay open to them and had for as long as a double click takes, a second ago at
most, once for each press, not as the second of a double click that began on
another program's window, and not while the session is locked. No other program can ask, and no app hears of another's.

An app that runs has the window that the person used last brought in front. One
that does not run is started in front, and is sent *run* as it binds the
protocol, if it does within 30 seconds. An app that knows version 1 alone comes
in front and is told nothing.

# SEE ALSO

*windowd*(1), *windowd.json*(5), *bundled*(8), *dukovo-look*(7), *dukovo-frame-clock*(7)
