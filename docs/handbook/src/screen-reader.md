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
*Install Dukovo with speech* ([Installing Dukovo](installing.md)), or,
on a computer that starts with UEFI, press Ctrl+Alt+S at the menu and
choose any entry ([From power-on](#from-power-on)). On an installed
system, as root:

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

At the graphical sign-in nobody needs root for it: press Super+Ctrl+S, or
choose *Screen reader* from the menu at the bottom left
([Signing in](signing-in.md#accessibility-at-the-sign-in)). The same keys
turn it on and off in the desktop, and so do Settings, on its Accessibility
page, and `session reader on`. It stays as you left it, also after the
computer starts again, unless `reader on` has the reader start with the
system: then it is on again at each start.

## From power-on

On a computer that starts with UEFI, Dukovo's boot manager speaks too,
before any system runs, so the menu, the screen that follows a start that
did not finish, and the stick's menu can be used without the screen.
Press Ctrl+Alt+S at the menu. It says "Speech on.", then which screen it
is, what is chosen and where it is in the list ("Start normally, 1 of
4"), and says each entry as Up and Down move to it. Ctrl+Alt+S again says
"Speech off." The voice is the screen reader's, in English, and the sound
comes from the computer's Intel HD Audio output: the speakers, or the
headphones when something is plugged into their jack.

With speech on, the menu always shows, even where it would start at once,
and counts down from at least 10 seconds, beginning when it has said what
is on the screen, so that there is time to choose. Any key stops the
countdown. When something starts, the menu says "Starting" and its name
before it starts. On the install stick, Install, Repair startup and Try
start the live system with the screen reader on, as *Install Dukovo with
speech* does, and the installer is spoken from its first page.

On an installed system Ctrl+Alt+S keeps what you chose: it says "Speech
stays on at each start", and from then on the menu speaks without a key
at each start of that computer, until Ctrl+Alt+S turns it off. On the
stick, speech lasts for that start. boot-setup(8) sets it from the system
too, and dukovo-boot(7) has the details.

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
voice, the rate and the keys above are the same. If several people are
signed in, you hear the desktop in front and nothing of the others, and
while the screen is locked you hear the lock screen alone. It says:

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

## Troubleshooting

- **Ctrl+Alt+S plays two low tones, and the screen says "Speech cannot
  play:".** The reason follows. The computer has no Intel HD Audio
  controller with an output, which is so for a computer whose only sound
  is USB, Bluetooth or HDMI audio, and for most servers; a driver of the
  firmware has the controller; or the boot manager was copied without
  its speech file, which a menu of this release's boot manager and its
  file, `speech-` and sixteen digits and `.dat` in `EFI/Dukovo`, always
  have beside them. The same line is on the serial port, and the menu
  starts as usual.
- **The serial port says "speech: playing through" and a code such as
  `10ec:0269`, and nothing is heard.** The menu plays through that
  controller's codec, the headphones if something is in their jack and
  the speakers otherwise. Check that nothing is muted, and the cable.
- **Speech stops with "Speech stopped: the sound card did not answer."**
  The sound card stopped answering while the menu spoke. It says no more
  for that start, and the menu works as usual. After the system starts,
  the screen reader speaks through the same card as before.
- **The menu does not start by itself.** With speech on, the countdown
  waits for what the screen says to be said, at most 60 seconds, and then
  counts at least 10 seconds.
