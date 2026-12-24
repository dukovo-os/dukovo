<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1055. Full screen, keeping a window above, size limits and an aspect ratio are window requests windowd keeps; window tabs and picture in picture are windowd's, with no app code

- Status: Accepted; built in part: full screen, keeping above, size limits, the aspect ratio and a window's hints (Phase 23a, 5a). The utility kind's missing taskbar entry (Phase 25) and glass behind the command bar (with the command bar region) wait. Window tabs and picture in picture come in Phase 26
- Date: 2026-12-21

## Context

An app asks more of a window than its size: that it fills the screen for
a presentation, stays in view while the person works elsewhere, keeps the
shape of the picture it shows, or is not shown to other programs. Only
the window server can keep any of these, since only it places windows,
resizes them and tells other programs of them. xdg-shell has full screen
and the least and greatest size; it has nothing for keeping above, a
shape or hints.

## Decision

- **Full screen and the sizes are xdg-shell's.** windowd honors
  `set_fullscreen`, `set_min_size` and `set_max_size` (ADR 0728).
- **The rest is `dukovo_title_bar_v1`, version 3.** A window's object
  takes `set_hints` (private, edited, glass, and the kind: normal,
  utility, document or game), `set_above` and `set_aspect`, and tells
  whether the window is kept above with the event `above`. Each request
  takes effect at the window's next commit. A program that draws no part
  of the bar says `keep_full`, and keeps windowd's full bar.
- **A kept-above window** lies above ordinary windows and below windowd's
  own menus, cards and banners, never takes the keyboard by itself, and
  stays so across minimizing. One that is kept above when it first shows
  leaves the keyboard with the window that has it, unless that one is
  kept above too or the new window is a dialog of it; windowd cannot
  tell whether the person's own act opened it. The person turns it on and
  off for any window with "Keep on top" in the window menu. What the
  program asked for goes with its title bar object, and what the person
  chose stays.
- **The ratio is kept by windowd** together with the least and greatest
  size, while the person resizes, maximizes or tiles the window. In an
  area that the window cannot fill in its shape it takes the largest size
  that fits and lies in the middle.
- **Hints.** An edited window has a dot on its close button. A private
  window, and each dialog of it, is told to no other program, and what
  is selected in it is not the primary selection. A utility window has
  no taskbar entry of its own.
- **Window tabs and picture in picture are windowd's**, drawn in its
  frame, with no code in the app.

## Consequences

An app states what its window is and windowd does the rest, the same way
for every app. A window server without version 3 ignores the hints, the
ratio and keeping above. The person's choice of Keep on top holds for a
program of any toolkit, since windowd keeps it with the window.
