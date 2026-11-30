<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The screen reader

The screen reader says what the consoles show, and what the windows of
the desktop hold, in any of eSpeak NG's more than a hundred languages,
through the default sound output ([Sound](sound.md)). It speaks over
music or anything else playing, and lets the output go a second after
it stops. The full references are reader(1), readerd(8),
desktop-reader(8), reader.toml(5), the *SCREEN READER* section of
consoled(8), espeak-ng(1) and ADRs 0324 and 0883.

## Turning it on

On the install stick, press S at the boot menu, after its tune, for
*Install Dukovo with speech* ([Installing Dukovo](installing.md)). On an
installed system, as root:

```
# reader on
on
# reader status
Screen reader: on
Voice:         en
Rate:          175 words a minute
Pitch:         50
readerd:       running (voice en rate 175 pitch 50 output hda0)
```

It then starts with the system each time, until `reader off`.

## What it says

- What programs write on the shown console, a line at a time. A long
  listing is cut short after 40 lines, with how many more there were.
- The characters typed, as the shell shows them, and what the cursor
  moves onto: the character for Left, Right, Backspace and Delete, the
  line for Up, Down, Home and End.
- "Console 2" and its cursor's line on Alt+F2, and so on.
- Notifications as they show.
- elevate's password prompt, apps' permission questions and the
  Ctrl+Alt+Delete menu, after two short rising tones. The tones come
  before the system's own prompts alone: a program that draws something
  like elevate's prompt is said without them. To be sure a sign-in is
  the system's, press Ctrl+Alt+Delete: its menu comes after the tones,
  and its Enter shows the sign-in. What you type at elevate's prompt is
  never said.

Any key stops what it was saying, and Ctrl alone stops it without doing
anything else.

## The reader's keys

Hold Caps Lock, or Insert, and press:

| Key | Says |
| --- | --- |
| Up, Down | the line above or below |
| Left, Right | the word before or after |
| Comma, Period | the character before or after |
| L | the line again |
| A | every line from there down |
| T | which console this is |
| Page Up, Page Down | faster, slower (kept for the next start) |
| H | these keys |

The review starts at the cursor each time a program writes. Press Caps
Lock twice quickly to turn capitals on or off as usual.

## In the desktop

With the reader on, the desktop is read from the moment it starts
([The desktop](desktop.md)); there is nothing more to turn on. The
voice, the rate and the keys above are the same. It says:

- The window that takes the keyboard: its title, its program, and
  "window". A window of a program run with `elevate` is said with
  "Administrator" after it.
- The thing in the window the keyboard is on, by its name, what it is
  and how it is: "Save, button", "b.txt, 2 of 5", "Wrap lines, check
  box, checked".
- What programs write in a terminal, as on a console.
- The window you would go to while you hold Alt and press Tab, the
  rows of the window menu, and each notification as it shows.
- What happened to the window: "maximized", "restored", "minimized",
  "closed", the name of the part of the screen it was put in.
- The password prompt and the Ctrl+Alt+Delete menu, after the two
  tones, as at a console. Nothing in the desktop can have its words
  said after the tones.

A field for a password is named, as "Passphrase, edit, protected", and
what it holds is never said or shown on a braille display.

The reader key has more keys in the desktop:

| Key | Says or does |
| --- | --- |
| Tab, Shift+Tab | the next thing in the window, or the one before, without moving the keyboard |
| Enter | presses the thing the reader is on |
| F | what has the keyboard, and goes back to it |
| T | which window this is |
| N | the notifications that show |
| M | turns the mark on or off |

The mark is a box in amber around the thing the reader is on, for
those who see some of the screen. To keep it off, put this in
`~/.config/windowd.json`:

```
{
  "reader": { "mark": false }
}
```

A program's window is read by what the program says it holds, as the
terminal does. Of a program that says nothing, the reader says the
window's title and no more. dukovo-accessibility(7) is for whoever
writes a program that does.

## Voice, rate and pitch

```
# reader voice de
# reader rate 220
# reader pitch 40
```

`espeak-ng --voices` lists the voices: a language such as `en-us` or
`fr`, with a variant after a plus sign, as `en+f3`. The rate is 80 to 450
words a minute.
