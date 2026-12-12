<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1078. windowd tells each window when its frames must arrive

- Status: Accepted; version 2 of the clock adds the hint that a hidden window will likely show soon, and its cancel, tells the screen's size, and promises that windowd maps shared memory read-only ([1079](1079-dukui-draws-into-the-buffer-it-maps-and-seals-against-other-writers.md))
- Date: 2026-12-12

## Context

An app that draws once for each refresh, as it does during an
animation, a scroll or a gesture, wants each frame to arrive just in
time: early enough for windowd to put it in the next refresh, and late
enough to show the newest input. `wp_presentation` says when frames
showed and how long a refresh is. It does not say how long before a
refresh windowd must have a commit, and that changes: windowd draws a
screen's frame as late as the beat's deadline and its recent drawing
times allow (ADR 0714). Nor does it say which screen a window that
spans two follows, or whether a screen refreshes when a frame is
ready.

## Decision

- **A Wayland protocol of Dukovo's own, `dukovo_frame_clock_v1`.** A
  program asks for the frame clock of a window it has an
  `xdg_toplevel` for; asking for a second, or for a surface of another
  role, is the protocol's error.
- **The clock names the window's main output**: the screen most of the
  window is on, the one whose zoom it is drawn at, as each `wl_output`
  the program bound for it.
- **It tells the timing**: the screen's refresh in nanoseconds (0
  while unknown), the lead, and a flag for a variable refresh, which no
  screen of windowd's sets yet.
- **The lead is the card's latch and windowd's drawing time.** The
  latch is the time from a beat's deadline to the beat, from the beat's
  event and the screen's refresh. The drawing time is what windowd
  plans a frame in: the longest of its last four frames and half a
  millisecond. A commit that arrives the lead before a beat shows at
  it.
- **Told when it changes, and not at each frame.** Each value is sent
  when the window first shows on a screen and again when it changes,
  each batch ending with `done`; the lead is sent again only once it
  moved by a quarter of a millisecond or more since it was last told.

## Alternatives

- **A fixed margin in every app.** Too small and frames miss their
  refresh while windowd composes much; too large and every frame shows
  older input than it could.
- **The lead in each presentation feedback.** A program would learn
  it only after its frames showed, and could not plan its first.
- **`wp_commit_timing_v1` alone.** It lets a program name when a
  frame is to show, not how early windowd needs it. DukUI uses it for
  steady rates on variable-refresh screens in a later phase.

## Consequences

- DukUI starts building a frame late enough to use the newest input,
  and early enough that its building, its drawing and half a
  millisecond end the lead before the refresh it aims at.
- A window that moves to another screen follows that screen's refresh
  from the next batch.
- When windowd drives a screen with a variable refresh, it sets the
  flag; programs written for version 1 already read it.
