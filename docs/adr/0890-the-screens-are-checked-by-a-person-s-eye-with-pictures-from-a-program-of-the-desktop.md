<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0890. The screens are checked by a person's eye, with pictures from a program of the desktop

- Status: Accepted
- Date: 2026-11-30

## Context

`hardware check` finds what a program can find: a sector that cannot
be read, a wrong answer under load, a fan that stopped (ADR 0488). A
screen's faults are not of that kind. A dot that stays dark, a line
down the picture, a corner dimmer than the rest and a picture that
reaches past the glass change nothing the machine can read back: the
card sent the right pixels. ADR 0488 left the screens for the release
with a window manager, because a test of them draws on the screen and
needs a person to look.

The desktop is there now, with full-screen windows on a named screen
and a screen reader that reads what a window holds (ADRs 0728, 0880).

## Decision

- **`hardware check screens` asks a person.** It starts
  `screen-check(8)`, which fills each screen in turn with eight
  pictures: red, green, blue, white, black, a gray ramp in 32 steps, a
  grid of one-pixel lines with the screen's edge marked, and eight
  color bars. Space or Enter goes on, Backspace back, Esc ends. After
  the last picture the screen asks "Was every picture whole and
  even?": Y, N or S to skip. N asks what was seen, by number, any of
  four: dots that stay dark or lit, lines or bands, uneven color or
  brightness, a picture cut off at an edge.
- **Each answer is a check of the run,** in a seventh area,
  `screens`. A screen that was whole passed. Each thing seen is a
  finding with an ID and a page: HW-161 dots (warning), HW-162 lines
  or bands (failure), HW-163 uneven (warning), HW-164 cut off
  (warning). Lines fail because a line that stays is a panel or a link
  that is failing; the others are faults a person may choose to live
  with, or a setting of the screen's own. A screen skipped, or not
  come to, is skipped. The result is kept and shown as any check's is,
  in the web console too.
- **The area is checked only when it is named.** `hardware check`
  with no area, and the web console's check, leave it out: they run
  with nobody watching. Named with other areas, the screens come
  first, while the person who started the run is there.
- **The pictures are a program's of the desktop,** not the window
  server's and not the hardware command's. `screen-check` is a small
  Wayland program: a full-screen window on the screen it checks, its
  picture as large as the screen's mode, and a viewport that says the
  picture covers the window, so that one pixel of the picture is one
  of the screen at every scale. It hides the pointer over its window.
  Outside a desktop the check is skipped and says to start one.
- **A picture is worked out from the screen's size alone,** by one
  function that gives a pixel's color from where it is. The tests on
  the host make the same picture and compare what the window server
  shows with it, pixel for pixel, at a scale of 1.5 too.
- **The program gives one line for each screen,** `screen NAME WxH`
  and `whole`, `flawed` with the things seen, `skipped` or `left`, and
  the hardware command reads them. A person may run it alone to look
  at a screen; it then keeps nothing.
- **The letters and numbers of the answers are the layout's.** The
  program reads the keyboard layout the system is set to, as the
  window server does, and takes the key that types Y, with Shift or
  without. The keys that move are the same on every keyboard.
- **The screen reader says each picture** by its name and what the
  screen should show, reads the questions, and says what a number
  marked. The program describes its window as any program does (ADR
  0880) and gives no place for its text, so that no reading mark is
  drawn over a picture.

## Alternatives

- **Pictures drawn by the window server itself,** behind a key. The
  window server would hold a test's pictures, questions and results
  for a use a person has a few times in a screen's life, and the
  check would have no result outside it.
- **Pictures on the console, before any desktop,** through the display
  layer, as the boot tests' own program draws. It reaches every
  screen without a desktop, but the consoles have one screen's
  keyboard and no way to ask on the screen being looked at, and the
  desktop's scale and layout are what a person's complaint is about.
- **One finding for a screen that was not whole.** The four kinds
  have four different causes and four different things to do; one ID
  would have a page that says "it depends".
- **Dots as a failure.** Most makers allow a few; a check that fails
  on what a warranty accepts teaches people to pass over its
  failures.
- **A camera or a sensor on the screen.** A lab has them and a person
  does not.

## Consequences

- The findings are a person's word. A check that passed says that
  someone looked and saw nothing, on that day and from where they sat.
- A color filter and the magnifier change the pictures as they change
  everything shown. The pages say to turn them off; the program does
  not know they are on.
- The check runs as an administrator, as every `hardware check` does,
  so its window is an administrator's window. It fills the screen and
  has no frame to say so.
- A screen's backlight is not checked: its steps are set through a
  laptop's own controls, which come with laptop support in release
  1.3 (`docs/deferred.md`).
- The desktop's reader compared a window's title and its program's
  name letter for letter, and said "Screen check, screen-check". It
  now compares their letters and numbers alone.
