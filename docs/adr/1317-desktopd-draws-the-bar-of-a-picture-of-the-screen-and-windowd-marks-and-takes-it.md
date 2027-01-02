<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1317. desktopd draws the bar of a picture of the screen, and windowd marks and takes it

- Status: Accepted
- Date: 2026-12-28

## Context

windowd takes the pictures of the screen, and no program can ask for one
([1211](1211-the-window-server-takes-the-pictures-of-the-screen-and-no-program-can-ask-for-one.md)).
It drew the bar for it by hand: words in boxes, with no menu, no focus that a
screen reader follows and no words in the person's language. A bar with a menu,
switches and a way to Settings is what DukUI is for, and windowd has no DukUI.

## Decision

- **The marking stays windowd's**: the still screens, the part with its
  handles, the pixels at the pointer, the window that is lit, the keys that mark
  and the count. desktopd is given none of the pixels for it.
- **The bar is a panel of desktopd's.** windowd says when it is there, on which
  screen and with which choices, on an object that only desktopd can have
  (`dukovo_shell_shots_v1`). desktopd says back what the person pressed. A choice
  holds once windowd says so, so the bar cannot show what is not.
- **Each request carries the press it follows from, and a press is good for
  one.** windowd passes a request over whose serial is not one of the person's.
  The gear on the bar is the one press that does two things: it ends the marking
  and starts Settings, whose window could not show over the still screens. Its
  serial is good for that start as well, and for nothing else.
- **Nothing that drives the desktop starts, changes or takes a picture.** An
  input that came from a program, be it the test input or an AI client the
  person let drive a window, is marked as such on its way in. It opens no
  marking, does not reach the bar, and what desktopd does because of it has no
  serial that counts here. This is stricter than for the rest of desktopd's
  requests, which such a program may bring about where the person allowed it.
- **While the person marks, the bar is the one surface that hears them.** The
  arrows, Enter, Esc and C are the marking's. Every other key goes to the bar,
  and all of them do while a menu of it is open.
- **The bar is in no picture**, by its name, whoever takes the picture.
- **windowd has its own plain bar still.** It shows where desktopd does not run,
  hangs, or shows no bar within the second that it has to answer in, and while
  the person marks what an app gets. Print works without desktopd.

- **A picture is on the clipboard at once, and its file is written later.** A
  small one stands at a corner for five seconds, or twenty while the screen reader
  is on, which has two sentences to say first, and for longer where the person set
  that things stay longer. While they have the pointer or the keyboard on it, have
  its menu open or drag it, it stays, though for two minutes at the most. The file is written as it goes. Until then the picture is in memory alone.
  *Move to Trash* writes it first, so that the person can take it back from there.
- **windowd holds the picture and keeps the time.** desktopd is given the bytes of
  the file to be, to show and to drag, and that is all it can do: a desktopd that
  ends or hangs has the file written when the time is over. It is written at once
  where desktopd shows none, when a drag of it begins, and when the person does
  something else with it that needs the file; before the next picture; and at the
  end of the session. A session that is locked shows none.
- **Super+A puts the keyboard on the small picture**, as it does on a card, and
  back. The picture's notification does not reach as far: it comes when the small
  one has gone, copies and deletes, and does not open the file or offer an app.
- **desktopd is given the picture only after the person took it.** The clipboard,
  whose contents desktopd keeps for the person anyway, has the same bytes.

## Alternatives

- **All of it in desktopd.** It would have the pixels of the whole screen, before
  the person chose what to take. An error in it would be one in what may be seen.
- **All of it in windowd.** Every control, its focus, its words for the reader
  and their translation would be written a second time.

- **desktopd writes the file.** It would be lost with it, and there would be a
  second program that writes pictures of the screen to the disk.

## Consequences

- A program that waits for a file in the folder sees it once the small picture
  has gone. The name says when the picture was taken, not when it was written.
- Whoever loses power within those seconds loses the picture.
- The bar comes a frame or two after the screens stand still.
- The part that was marked last is kept in windowd's memory and is gone when the
  session ends.
