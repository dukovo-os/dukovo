<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1357. Windows of one program are tabs of one frame, which windowd holds

- Status: Accepted
- Date: 2026-12-26

## Context

People work on several documents of one app at once and want them in one
place. An app can draw tabs of its own, as Atlas and Terminal do, and then has
to do again what the window server does for windows: turning, dragging, the
menu, the session, the screen reader. Each app does it a little differently.

macOS has the window server gather windows as tabs, so that every app has them
without a line of code. An app there still sees one window for each document.

A frame that shows windows of several programs would let one program stand in
the place of another, under a title the person takes for the first one's.

## Decision

- **A tab is a window.** windowd holds the windows that share a frame, draws
  the bar in the title bar and shows one of them. A program sees windows only,
  and says of each by `dukovo_tabs_v1` how it goes with others.
- **Only windows of one connection and one app ID go together**, in the group
  the program names, and a private window only with private ones. windowd knows
  all of that itself but the group's name. A window that ceases to go with
  the others leaves their frame. Nor does an elevated window ever join one.
- **The frame acts for all its tabs**: place, size, desktop, snapping,
  minimizing, being kept on top. Those behind are asked for the same size,
  and are told that they cannot be seen once they have drawn it.
- **A program asks and windowd decides.** What it asks is done once for each
  settle of the desktop, so a loop of requests costs no more than one. A turn it
  asks for moves the keyboard only where the person works in that frame.
- **Closing the frame asks every tab to close**, those behind first. The dot
  on the frame's close button shows for changes in any of them.
- **A tab is a window everywhere else**: on the taskbar, in Spread and to a
  screen reader. Alt+Tab goes from frame to frame.
- **The session keeps which windows shared a frame**, in which order, and
  which one showed.

## Alternatives

- **Tabs drawn by DukUI inside one window.** A tab could not leave it without
  its app moving a document between two windows, and the taskbar would not know
  the documents.
- **Any windows together, as some tiling managers do.** The person sees one
  title bar and would not know whose window has their keys.
- **The frame's close button closes the tab.** Every tab has a cross of its
  own, and a frame of ten would take ten presses.

## Consequences

- An app has tabs by saying so once (`.tabbing(..)`), and nothing of its code
  knows which of its windows shows.
- An app that keeps tabs of its own says "never", as Atlas and Terminal do.
- The windows behind hold their last frame, as minimized ones do.
