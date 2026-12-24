<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1211. The window server takes the pictures of the screen, and no program can ask for one

- Status: Accepted
- Date: 2026-12-23

## Context

A person wants a picture of what they see, to keep or to send. The pixels
of the whole screen are in windowd alone: a program sees its own window
and nothing of the others. On other systems a protocol hands the screen to
any program that asks, and what a password manager shows or an
administrator types is then a file away from everything the person runs.

## Decision

- **windowd takes the picture itself.** The marking, the pixels, the file,
  the clipboard and the notification are all its own. No protocol has a
  request that returns the screen's pixels, and none tells a program that
  a picture was taken.
- **Only a press of the person's asks for one.** Print marks a part, a
  window or a screen; Alt+Print takes the window worked in, Super+Print
  the screen. The keys of the test input do none of it. desktopd's
  `take_picture` carries the serial of a press of the person's and is
  passed over without one; it is told nothing back. Nothing is taken while
  the session is locked, at the sign-in screen, or while a card asks the
  person something.
- **Some windows are left out.** A window whose program says that its
  contents are private, a dialog of such a window, and an elevated window
  are a plain plate with an icon in every picture of a screen or a part.
  The notification says how many were left out. A private window's own
  menu takes it all the same: the person has it in front of them and names
  it. An elevated window is in no picture, as the file is readable by
  every program of the person's own.
- **What is taken is the desktop, not the light of the screen.** The
  picture is drawn from the pieces of a frame, into memory, at the
  screen's own pixels. The dimming, the bar, the color filter, the tint,
  the magnifier, the box around what the screen reader reads and the
  pointer are not in it; the pointer is with *picture_pointer*.
- **The screens stand still while the person marks.** windowd holds one
  picture of each screen for as long, 33,177,600 bytes for one of 3840 by
  2160. A menu that was open is in it. No program hears a key or the
  pointer meanwhile.
- **The file is the person's alone.** It has mode 0600 in a folder of mode
  0700, is written under another name and gets its own once it is whole,
  and takes the place of no other file. windowd runs as the person, so it
  writes nowhere they cannot. windowd in root's desktop writes only
  through folders that are root's and that no other account can write to,
  and follows no link on the way.
  A thread of windowd's writes it, so the desktop goes on.

## Alternatives

- **A program that takes pictures, over a protocol only it may use.** It
  would hold every screen's pixels, private windows and all, or windowd
  would leave them out all the same. The program would add a socket, a
  start and a way to be impersonated to what windowd draws anyway.
- **A card that asks each time a program wants the screen.** Sharing the
  screen with a call needs that, and a card of its own (ADR 1048). A
  picture the person takes needs no question: they pressed the key.
- **Leaving nothing out, as the person took it themselves.** A picture is
  sent on, often in haste, and the person looks at the window they mean
  and not at the one behind it.

## Consequences

- The glass of a title bar or of the taskbar in front of a window that is
  left out shows that window's blurred colors, as on the screen. No word
  can be read in them.
- A program that says nothing of its window being private is in every
  picture.
