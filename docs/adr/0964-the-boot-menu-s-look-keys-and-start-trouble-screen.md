<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0964. The boot menu's look, keys and start-trouble screen

- Status: Accepted; speech is the third form of each sentence, after the screen's and the serial port's, since [0971](0971-the-boot-menu-speaks-through-the-boot-manager-s-own-hd-audio-output-with-recordings-kept-in-the-tree.md)
- Date: 2026-12-04

## Context

ADR 0505 drew the installed system's menu in Dukovo's colors with a GRUB
theme, in the console's font and from the slot's own files. That is as far
as GRUB goes: it draws no smooth letters, no ring and no glow, and its
menu shows the same boxed rows for every entry. Dukovo's boot manager
(ADR 0960) draws the menu itself, so it can draw what the locked design
shows, and the kernel's startup screen (ADR 0426), which is the next thing
a person sees, can be drawn in the same pixels so that the start runs on
unbroken from power-on to sign-in.

GRUB's menu also had two weaknesses that the boot manager has to answer
for. After a start that did not finish, GRUB shows the whole menu with
the usual entry chosen and a countdown (ADR 0501), which says nothing of
what went wrong or what to try. And a start that fails stops at an error
message and waits for a key (ADR 0960).

## Decision

### The look

- **Colors and type.** The ground is deep navy, `#050B16`, and on the
  screens that are about a start it has a glow of `#0E2547` at the center.
  Text is Noto Sans. Only the chosen entry has a box, on blue with a light
  border; the other entries and choices are never outlined, on any screen.
  Hints under a list are gray-blue, `#7F95B2`. The mark and "Dukovo"
  head the menu.
- **Drawn into a back buffer.** The menu is drawn into a buffer in memory
  and copied to the screen with the graphics output protocol's `Blt`, only
  the rows that changed. Nothing touches the screen until the menu shows,
  so in the hidden second of a quiet start the firmware's logo stays until
  the kernel draws. The screen's mode is kept as the firmware set it, so
  nothing flickers between the logo, the menu and the kernel's screen; a
  mode smaller than 800 by 600 is the one case that is changed, to the
  largest mode up to 1920 by 1200.
- **Scale.** Everything is drawn at scale 1 on screens under 2560 pixels
  wide, 1.5 from 2560 and 2 from 3840.
- **Without graphics.** A machine with no graphics output protocol gets
  the menu as text on the firmware's console, in the serial form below.
- **The letters and the mark are made by `ob`.** `ob` draws glyph sheets of
  Noto Sans Regular and Bold from the `noto-sans` port with swash, at each
  scale, and the mark from `image/boot/mark.svg` with resvg, each as a
  run-length coded alpha mask. A face that draws entry titles, command
  lines or reasons holds printable ASCII and every character of the boot
  manager's words; a face that draws only the name or the crumbs holds only
  their characters, which keeps `boot.efi` near 600 KB.
  A word with a character the font lacks fails the build and names it,
  except the hints' arrows, which Noto Sans lacks and `ob` draws as a stem
  and a head in the regular letters' weight. The same inputs give the same
  bytes (ADR 0535).
- **`radix-look` is what the two screens share.** The kernel library
  `kernel/lib/look` holds the colors, the glow, the ring and the masks, and
  both the kernel and the boot manager draw with it, a row at a time, so
  that the two screens are the same pixels; `ob` draws the boot tests'
  reference pictures with it on the host.
- **The kernel's startup screen is drawn the same way.** With `quiet` the
  kernel draws the mark, 64 pixels high, above a ring that fills as the
  start goes on, on the navy glow, and keeps the hint that Esc shows the
  messages. This amends ADR 0426's startup screen, which was Dukovo's
  name in the built-in font above a bar. Its other rules, the log kept
  and shown on Esc, on an error, on a panic or a minute on, stand.
- **BIOS GRUB's theme takes the same colors.** On a BIOS machine GRUB still
  draws the menu, and its theme has the navy ground, the chosen entry on
  blue with a light border and no frame around the others, in the console
  font, which GRUB's graphical terminal cannot replace.

### The keys

- **↑ and ↓** choose the entry before or after, around the list; **Home**
  and **End** choose the first and the last.
- **Enter** starts the chosen entry. **→** opens Troubleshooting from its
  row, and **←** or **Esc** leaves it.
- **1** to **9** choose the entry of that number and start it.
- **E** edits the chosen start (below). With Secure Boot on it shows
  "Start options cannot be changed while Secure Boot is on" and nothing
  else.
- **Esc** or **F4** in the hidden second shows the menu, as does **Shift**
  held as the computer starts, and a menu shown that way waits for a
  person. Any key stops the countdown of a menu that shows.
- On the install stick, **S**, **R** and **M** start Install with speech,
  Repair startup and the memory test at once.
- On a serial port the same keys, with the arrows as the terminal sends
  them; a lone Esc counts as Esc after 50 ms with nothing following.

### The screens

- **The menu** lists the entries as GRUB's `menu.cfg`, `rescue.cfg` and
  `live.cfg.in` did, with the same words. The previous version's title
  adds its release date, "Dukovo 1.2.0, previous version (Dec 20)".
- **Start trouble** replaces the menu after a start that was not seen
  through. It says "Dukovo did not finish starting last time", or "the last
  2 times" from Rescue's count, then "Nothing has been changed. Pick what
  to try:" and the choices: start normally, which the countdown starts
  when nobody answers; go back to the previous version, when there is one;
  start only the essentials; Rescue: repair, restore or reinstall; and
  more choices, which shows the whole menu. When the update being tried
  has used up its tries, the line under the title says instead that the
  update, or the firmware update, did not finish starting, so Start
  normally goes back to the version or the firmware before it. After three
  starts in a row that did not finish, Rescue is chosen, with the sentence
  of `rescue.cfg`, and the countdown says "starts in", not "starts
  normally in".
- **Could not start** shows "<title> could not start", the stub's reason
  or the firmware's, and what starts next and when, with "Start <it> now"
  and "Show the menu". The next start follows after 10 seconds: a try of
  changes bisect that fails is followed by the usual start, a slot that
  fails by the other slot when it holds a whole release, and a second
  failure by the menu with Rescue chosen. The screen never waits for a
  key.
- **Edit** shows the words before the image's flags and the words after
  them as one line, with the flags shown between and unchangeable. Enter
  starts once with them, Esc goes back, and nothing is saved.
- **The serial form** of every screen is plain text, 80 columns, ASCII
  only (`Up`/`Down` in the hints, `>` and reverse video for the chosen
  entry), redrawn by cursor moves where it changes and never cleared for
  each second of the countdown, since Intel AMT's Serial-over-LAN is slow.
  It shows on the ports of `serial.env` as the menu did (ADR 0481); a port
  that the firmware's own console already writes to is not driven a
  second time, so that no line shows twice.
- **Every sentence is in one table**, `boot/manager/src/words.rs`, so that
  the screen, the serial ports and the speech that follows in step 1c say
  the same words.

### Its own time

The boot manager sets two volatile variables under Dukovo's vendor GUID
(ADR 0960) just before it starts an image: `StartMenuWaitUSec`, how long
the menu waited for a key or its countdown (the hidden second included),
and `StartLoaderUSec`, the rest of its own time to the start. The
firmware's table counts the time a person spent at the menu as the boot
loader's, so `startup`(8) takes these in its place and shows the boot
loader and the menu apart.

## Consequences

- The start looks the same from the firmware's logo to the sign-in on a
  UEFI machine, with a BIOS machine's GRUB in the same colors.
- A person who sees a start that went wrong is told so, and offered the
  likely next step, where GRUB showed an unexplained menu.
- Every screen has one definition of its words and one of its pixels, and
  a change to either is tested on the host. The boot test `boot-manager-menu`
  compares a screenshot with the reference picture made from the same
  masks, and the serial port's text word for word.
- A machine nobody is at never waits on a failed start.
- `kernel/lib/look` is a crate of the kernel with no floating point, and
  `ob` links it with its `make` feature to write the masks.
- Supersedes [0505](0505-the-installed-system-s-start-menu-in-the-design-s-colours.md).
  Amends [0426](0426-quiet-boot.md)'s startup screen and the start menu
  of [0501](0501-a-failed-start-is-told-on-the-screen-and-the-start-menu-offers-troubleshooting.md)
  under UEFI.

## Alternatives considered

- **Keep the GRUB theme under UEFI.** GRUB cannot draw the glow, the ring
  or smooth letters, and with the boot manager there is no GRUB to theme.
- **Draw the kernel's startup screen apart from the boot manager's.** Two
  drawings of the mark and the ring would drift; one crate draws both.
- **Box every entry, as the locked design's startup-trouble picture did.**
  The menu's rule is one chosen entry with a box, and the rule holds on
  every screen.
