<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0871. A theme has three schemes, and high contrast takes no window colour

- Status: Accepted
- Date: 2026-11-29

## Context

The frame of steps 4 to 6 is dark: light words on a deep blue bar.
Many people work in a bright room or simply prefer a pale desktop, and
some cannot read low contrast at all. Each of these is more than a
palette swapped in: a pale frame needs dark marks and another kind of
shadow, and a frame for a person who sees little contrast must not
depend on a colour.

## Decision

- **A theme has three schemes**: `dark`, `light` and
  `high-contrast`. A person chooses one with `look.theme`
  (windowd.json(5)); dark is the one a desktop starts in.
- **The dark scheme is the theme file's keys outside any scheme's
  table.** `[light]` and `[high-contrast]` hold only what differs
  and are laid over it key by key, as a theme file is laid over the
  built-in one (ADR 0870). A size is the same in all three unless a
  scheme says otherwise.
- **Dark, in the window colour it was designed for, is the frame of
  steps 4 to 6 to the byte**, but for its letters (ADR 0873).
- **Light** has pale bars with dark words and marks, a line and a soft
  shadow around its menus, lists, banners and tips, where the dark
  scheme has a black outline, and takes the window colour in its
  edges and marks too (`edges-turn`).
- **High contrast is black and white**, with one accent, a yellow
  (`#FFD166`): the window a person works in has an accent edge two
  pixels thick, the others a white one of one pixel, and a button
  under the pointer is the accent with a black mark. It takes no
  window colour
  and no intensity (`turns = false`): the settings are kept, and not
  used while the scheme is chosen.
- **The desktop where no window is has the scheme's `ground`.**
- **A program that draws in its title bar is told the scheme** (ADR
  0876).
- **The scheme may go by the time of day.** With `look.theme` at
  `by-time` it is the light one from `look.light_from` to
  `look.dark_from`, 07:00 and 19:00 until a person sets others, and the
  dark one otherwise. The hours are kept as the screen tint's are (ADR
  1171), by the same code. `by-time` is a way to choose a scheme and none
  itself: windowd works out which one holds, and tells that one to the
  programs and to sessiond, so that nothing else has a schedule to keep.
  sessiond, whose own sign-in screen has no window server, works it out
  from the system's file with the same code.

## Alternatives

- **Three themes instead of three schemes in one.** A person who
  makes a look would have to make three files that agree in every
  size, and `look.name` would mean two things.
- **High contrast as a window colour.** A colour turns hues and keeps
  the design's lightness steps (ADR 0872), which are exactly what
  has to change.
- **Hours from sunrise and sunset.** They need where the machine is,
  and Dukovo has no location service.

## Consequences

- A person's choice of colour and intensity survives a visit to high
  contrast.
- Every colour the library draws with is in the scheme's table: a
  colour written in the source would be wrong in two schemes of
  three, and a test draws every part in each scheme.
- Programs are not told the scheme, except the tone of a shared title
  bar: a setting for programs' own pages belongs to the UI kit (1.4).
