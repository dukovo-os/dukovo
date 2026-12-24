reader(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

reader - turn the screen reader on and off, and set its voice

# SYNOPSIS

*reader* [*status*]++
*reader* *on* | *off*++
*reader* *voice* | *rate* | *pitch*++
*reader* [*voice* _name_] [*rate* _words_] [*pitch* _pitch_]++
*reader* *say* _text_...++
*reader* *stop*

# DESCRIPTION

The screen reader says what the consoles show, through *readerd*(8),
which speaks with eSpeak NG (*espeak-ng*(1)), and *consoled*(8), which
tells it what to say and gives it the reader keys (ADR 0324). reader
changes its settings, in *reader.toml*(5), and tells a running readerd
to read them again.

*status*, or no command, shows the settings and whether readerd runs:
```
Screen reader: on
Voice:         en
Rate:          175 words a minute
Pitch:         50
readerd:       running (voice en rate 175 pitch 50 output hda0)
```
The last line says *not running* when readerd is not, and *not answering*,
with why, when it took more than two seconds to answer.

*on* starts readerd now and with the system from then on; *off* stops it
and keeps it stopped, for who is at the screen too. To hear the
installer and the live system from the first screen, choose *Install with
speech* on the stick's menu, which plays a rising tune as it shows, or
press *S* there: it starts readerd for that boot alone, with the kernel
flag *speech*.

*voice* sets eSpeak NG's voice: a language such as *en*, *en-us*, *de*
or *fr*, with a variant after a plus sign if wanted, as *en+f3*.
*espeak-ng --voices* lists them. *rate* sets the rate, 80 to 450 words a
minute, 175 by default; the reader's *Page Up* and *Page Down* change it
too. *pitch* sets the pitch, 0 to 99, 50 by default. One of them alone,
with no value, shows the setting. With values, several are set together, in
any order and each once: where one of them is wrong, none is set.

*say* has readerd say _text_ after what it was saying, and *stop* stops
what it says and forgets what was to come.

Only root changes the settings, starts and stops the service, and talks
to readerd. A person at the screen turns the reader on and off for
themselves with Super+Ctrl+S, at the sign-in screen and in their session, or
with *session reader* (*session*(1)) or in Settings. *off* turns that switch off as well, so that the reader is
quiet after the next start too. While *sessiond*(8), which keeps the switch,
does not run, it cannot be turned off.

# IN THE DESKTOP

In a desktop (*desktop*(1)) the reader says what the windows hold, as
their programs name it: the window that takes the keyboard, the button
or the field the keyboard is on, what a terminal's program writes, the
window server's own lists and menus, and each notification. It is
*desktop-reader*(8), which the window server starts while the screen
reader is on or a braille display is plugged in. Its words are said by
the same readerd, through consoled, in the voice, rate and pitch set
here, and a braille display shows what it reads.

Around the thing the reader is on, the desktop draws a mark, for a
person who sees some of the screen. *reader.mark* in *windowd.json*(5)
turns it off. The magnifier, as the whole screen, goes to what the
reader is on; as a lens it follows the pointer alone (*desktop*(1),
*MAGNIFIER*).

# KEYS

The reader key is *Caps Lock* or *Insert*. The keys pressed while it
is held are the reader's, which no program receives:

[[ *Key*
:[ *At a console*
:[ *In the desktop*
|  *Up*, *Down*
:  The line above or below the review cursor.
:  The same, of what the window holds.
|  *Left*, *Right*
:  The word before or after it.
:  The same.
|  *Comma*, *Period*
:  The character before or after it.
:  The same.
|  *L*
:  Its line again.
:  The same.
|  *A*
:  Every line from it down.
:  The same.
|  *T*
:  Which console is shown.
:  Which window has the keyboard.
|  *Tab*, *Shift+Tab*
:  Not a reader's key.
:  The next thing in the window, or the one before, without moving the
   keyboard.
|  *Enter*
:  Not a reader's key.
:  Presses the thing the reader is on.
|  *F*
:  Not a reader's key.
:  What has the keyboard, and the reader goes back to it.
|  *N*
:  Not a reader's key.
:  The notifications that show.
|  *M*
:  Not a reader's key.
:  Turns the mark on or off, until the reader next starts.
|  *Page Up*, *Page Down*
:  Faster, slower, by 25 words a minute.
:  The same.
|  *H*
:  These keys.
:  These keys.

*Ctrl* alone stops what is being said, and so does any key typed for a
program. The reader key pressed twice within 0.4 seconds is the key
itself, for the program.

In the desktop the reader key with *N* says the notifications that the
desktop shows itself, and *Super+Shift+N* closes them (*desktop*(1),
*NOTIFICATIONS*).

# EXIT STATUS

0 when it did as asked; 1 for a value out of range, a readerd that is
not running for *say* and *stop*, or a mistake in the command line.

# FILES

_/system/state/reader/reader.toml_
	The settings (*reader.toml*(5)).

_/system/live/readerd/socket_
	readerd's socket.

# EXAMPLES

Turn the screen reader on, and hear it:

	reader on++
reader say Good morning

Speak German, a little faster than usual:

	reader voice de rate 200

# SEE ALSO

*readerd*(8), *reader.toml*(5), *consoled*(8), *desktop-reader*(8),
*session*(1), *sessiond*(8), *braille*(1), *espeak-ng*(1), *audio*(1),
*systools*(1)
