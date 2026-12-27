<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1215. The window server draws the pictures of windows and moves them; the desktop says which and where

- Status: Accepted
- Date: 2026-12-23

## Context

Previews over the taskbar, Alt+Tab, Spread and the desktops' overview show
windows small, and Spread and the overview move them. The panels around
them are desktopd's (ADR 1202), but what a window holds is its program's
and the person's: a mail, a password manager, a bank's page. A desktop that
is handed those pixels can keep them or send them on, and so can whatever
takes its place.

A motion also has to keep the screen's beat and follow the fingers on a
touchpad. A program that says where every window is in each frame adds a
round trip to each, and stumbles whenever it is busy.

## Decision

- **No program gets the pixels of a window that is not its own.** A picture
  of a window or of a desktop is a box on a surface of the desktop's: it
  names what is to show and where, and windowd draws it there.
- **A view that moves windows is a scene with targets.** desktopd names, for
  each window of one screen, a box and how strongly it shows, how dark what
  lies behind them is, and how long the way takes. windowd takes the windows
  there from wherever they are and back to their own places, and says when
  they have arrived.
- **The motion runs on windowd's frame clock.** While fingers drive a scene,
  windows follow them there, with nothing asked of desktopd for each frame.
  With reduced motion nothing follows, and the windows are there at once.
- **A private window has no picture.** Its app's icon and "Contents hidden"
  stand for it, and a picture of a desktop has a plain plate in its place.
- **A slow machine moves plates.** After three late frames in a row, windows
  that move are rectangles in the color of their frames with their titles,
  for 10 seconds, and four times as long, up to 10 minutes, each time the
  pictures come late again. At rest they show whole.
- **A picture costs a bounded amount.** It is drawn again only when its
  window changed, at most 10 times a second for one that changes all the
  time. There are at most 256 pictures of 128 MiB together, and a frame
  spends about 2 milliseconds on them before the rest wait for the next. A
  desktop at rest draws none and wakes for none.

## Alternatives

- **Copies of the windows handed to desktopd,** as screen capture does. It
  gives one program everything the person looks at, and the copies cross a
  process boundary at every change.
- **desktopd moving windows with a request for each frame.** The motion then
  depends on two programs keeping the beat, and fingers are followed a round
  trip late.
- **The whole view drawn by windowd.** The labels, the field, the menus, the
  translations and the screen reader's tree would all be in the process that
  must not stop.
- **Scaled pictures made by each program for itself.** A program that does
  not answer or does not draw while hidden has none, and could show as its
  own picture anything it likes.

## Consequences

- A desktopd that is broken into learns titles and places, as before, and
  nothing that a window shows.
- A picture cannot be given an effect of the desktop's own, such as rounded
  corners, unless windowd draws it.
- A panel that shows a picture leaves its box empty; what lies over it is
  the panel's.
- A view ends at once when the desktop that asked for it ends or does not
  answer, and the windows are in their own places.
