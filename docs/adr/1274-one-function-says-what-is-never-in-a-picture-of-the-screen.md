<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1274. One function says what is never in a picture of the screen, for the person and for apps

- Status: Accepted
- Date: 2026-12-28

## Context

The person takes pictures of the screen themselves (ADR 1211), and an app may
ask for the right to capture it (ADR 1270). A call, a recorder and a guide each
show the screen to people who are not there. What is on it is more than what
the person means to show: a card that asks them something, a notification with
a message in it, the window of an administrator, the keys that light up as a
password is typed.

Each way a picture is taken could leave out what its author thought of. The
ways then differ, and the one that forgets a thing is the one that is used
against the person. Whoever asks for a capture is taken for hostile.

## Decision

- **One function decides** (`has` in `windowd/src/scene/leave_out.rs`). It is
  given the kind of thing and whom the picture is for, and says whether the
  picture has the thing itself, a plate in its place, or nothing. The person's
  own pictures go through it as well.
- **What is not named does not compile.** The kinds are a `match` with no
  wildcard, and a scene's parts are taken apart with no `..`. A part that a
  later version adds is in no picture until its author says so.
- **Whom it is for matters.** Others never have: elevated windows, windows that
  hide their contents and their dialogs, those that the person keeps out,
  cards, notifications, what was copied before, and what else desktopd marks. The person's own pictures have
  their notifications and the windows that they keep from others. A picture that
  the person marks for an AI client (ADR 1271) has what others have, less a
  window in which they are typing a password.
- **A plate stands there, not a hole and not a blur.** It says "Not shown", so
  that nobody takes the picture for whole. windowd draws no pixel of the thing
  and then covers it: the glass of a frame above shows the plate too.
- **desktopd says which part of a panel is left out**, by a box of the panel's
  surface that goes with the surface's commit (`leave_out`). It is for always,
  or for as long as a secret is typed, as with the keys of a keyboard on the
  screen. windowd says when that is, from what the program with the keyboard
  tells of its field. Where the program tells nothing, it may be a secret. Or
  it is for others alone: the person's own pictures have it.
- **The panels of notifications and the list of what was copied before are left
  out whole**, with their menus, from their first frame on and not only while
  something captures. No frame waits then for desktopd to have heard that a
  capture began. What was copied may be of any app, and the person who pastes
  while they share would show all of it.
- **The person keeps an app's windows out** with a line in the window's menu,
  "Keep out of recordings and sharing". It holds for the app from then on.
- **Nothing is captured that windowd does not show.** While the trusted prompt,
  the lock screen or the shield over a paused session is in front there is no
  picture.

What an app is given goes through one protocol, `dukovo_capture_v1`
(dukovo-capture(7)):

- **The person picks, and the app is not told among what.** It says which
  kinds it wants and hears which kind it got, and never a title or a list. Why
  it got nothing is in windowd's log.
- **The picker is one of windowd's cards** (ADR 1048), with a live picture and
  a name for each screen and window. So it is answered by the person's own hands
  alone and has the cards' time. It picks nothing for the person: the yes is
  off until they did. A window's title is its program's to choose, so the name
  of its app stands below it, with the ID where the name could be taken for
  another app's.
- **A sign shows on every screen while an app streams**, with the app's name,
  what it sees and Stop. windowd draws it itself in front of every window, so no
  app hides it, and a window that fills the screen is not shown straight from
  its own memory meanwhile. It is in no picture for an app, or one app would
  read there what another is given. desktopd is told the same, for a mark in the
  notification area. It names no app there, for the same reason: the list that
  the mark opens does. Stop takes the app's tokens too: with one of
  them its next press would go on without the person having picked.
- **A press asks, or the yes just given.** The press that led to the question
  for `screen.capture` is over when the person has answered it. Their yes then
  counts as one act, once and for five seconds, so that they need not press the
  same button again.
- **A token is one app's, for one session, and counts once.** windowd keeps it
  in memory, with what it stands for, and gives another each time it is used.
  It goes as soon as bundled(8) says that the app may not capture.
- **windowd makes the memory.** The app is given a descriptor that the kernel
  lets it map to read alone, so no other program that is handed it, and not the
  app, can change a frame that windowd writes.
- **A frame waits for the app, never windowd.** An app has two frames at the
  most. While it has both none is drawn for it.
- **A frame comes when something in it changed, and only that is drawn.**
  windowd asks the renderer's own record of what each piece was drawn from. It
  draws into the memory that the app reads, at a place that the app gave back,
  and takes the rest from the frame before, which nobody but windowd can have
  changed: it keeps no picture of its own beside them. A window is drawn by
  itself, so what covers it is not in its frames, and a minimized one goes on.
- **The lock, another session in front, the permission taken back and a lost
  link to bundled(8) each end a capture**, and it does not start again by
  itself.

An app that wants a color of the screen, as the eyedropper of a color well
does, is given that color and no capture:

- **One press leads to one color.** `pick_color` needs the person's press in the
  app, and the person's press on the color is another. Both come from windowd's
  own events. The app is told red, green and blue, and neither where the
  pointer goes nor where the color was, so it cannot read the screen pixel by
  pixel while the person looks for a color.
- **It needs no permission.** The person points at what the app is told. A
  question before it would ask for a right to see the screen, which is far more
  than the app gets.
- **The screens stand still, as others may have them.** The person points at a
  picture that went through the one function, so a plate has a color of its own
  and the app is told not even that: the box says "Hidden".
- **A press counts once the person has seen the eyedropper** for 0.3 seconds. An
  app that asks as the person double-clicks would have the color under the
  second click. A program that drives the desktop gives no color.
- **The eyedropper says who asks and what for.** windowd names the app; the
  reason is the app's own words, quoted and at most 400 bytes.

## Alternatives

- **A list of what to hide at each place that takes a picture**, as windowd
  had: private and elevated windows were left out in one place, and the fading
  picture of how a screen was a moment ago was left out in one place and not in
  another.
- **Leaving out of the one window alone what belongs to it**, and of the screen
  nothing: the person who shares a screen is told to be careful. They are
  careful with what they know of, and not with what comes up meanwhile.
- **A surface of its own for each part of a panel that is left out.** desktopd
  draws a panel in one piece, and a list of notifications would be many
  surfaces, placed again with each row that scrolls. A box is as exact, and
  comes with the pixels that it is for.
- **The app's name in the shared picture of a notification**, with a box around
  the rest. The list of the center scrolls between two boxes that desktopd
  tells, so a line of a message would be beside its box for a frame, and who
  records a screen has every frame.
- **The switch for one window, not for its app.** The person who keeps their
  mail out means the next window of it as well, and would find out in a call
  that it was forgotten.
- **A picker over the whole screen**, as the one for the person's own picture.
  A window that lies under others could not be picked there, nor one on another
  desktop, and an app could draw a window that looks as the picker does. No app
  draws in front of a card.
- **Tokens that hold past the session**, on the disk. The person would have to
  look for them somewhere to take them back, and what they pick is mostly a
  window that is gone by then.
- **The app's own buffers, which windowd draws into**, as for Wayland's
  ext-image-copy-capture. windowd then maps memory that an app can cut short
  and write meanwhile.

- **An eyedropper that the app draws**, over a capture that the person allows.
  The app would have the whole screen for the sake of one pixel.
- **The color under the pointer told as it moves**, so that the app shows a
  preview of it. That is the screen, a pixel at a time, along the way the
  pointer goes.
- **The live screen under the magnifier.** What moves would change between the
  person's look and their press, and a notification that comes up meanwhile
  would lie under it.

## Consequences

- A program that says nothing of its field, as a game does, has the keys of the
  keyboard on the screen left out of pictures while it has the keyboard.
- The title of a window that is left out is in the picture where desktopd shows
  it, as on the taskbar.
- An app may keep the memory it was given for as long as it runs, after the
  capture too. The room for a frame at least doubles each time it is too small,
  so a window that grows by the pixel leaves little behind.
