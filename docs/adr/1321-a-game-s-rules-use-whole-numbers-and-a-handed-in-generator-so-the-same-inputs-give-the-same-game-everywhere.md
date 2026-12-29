<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1321. A game's rules use whole numbers and a handed-in generator, so the same inputs give the same game everywhere

- Status: Accepted
- Date: 2026-12-26

## Context

A board or a garden of a day has to be the same on every computer. A game is
kept when it is left and goes on later, maybe after an update. A fault has to
be shown again. Numbers with a floating point, the clock and a generator that a
program seeds by itself each stand in the way.

## Decision

- **The rules are a module with no window, no clock and no randomness but a
  `dukui::Random`** that is handed in, or a number it is made from. DukUI
  writes down how that generator works and never changes it under its name.
  What belongs to a day comes from `Random::for_day`.
- **Whole numbers only.** Meander counts cells and Mine Mosaic and Suit
  Yourself tiles and cards. Rubble Rebound's places have 16 bits of fraction,
  because with 8 the way of a slow ball would be off by up to four tenths of a
  degree. Zenith Zappers' places have 8, and its curves are worked out anew at
  each step. Sines come from tables of whole numbers.
- **Steps say what happened.** A move, a press or a step answers with its
  events: eaten, opened, fell, zapped. What draws, speaks and counts reads
  these, and none of it looks for changes by itself.
- **Time is a number the caller adds.** Rubble Rebound and Zenith Zappers go by
  steps of a 240th of a second.
- **A game is its whole state**, or its seed and what was done, and either can
  be kept and replayed in a test. Suit Yourself keeps the deal and the moves.
- **A solver's budget is counted in steps**, never in time.

## Alternatives

- **Floating point with care.** It gives the same results only as long as
  nobody uses a function that differs between machines, and no test finds the
  first one that does.
- **A generator from a crate.** A new version of the crate could deal other
  cards for the same number.
- **The system's clock or randomness inside the rules.** No test and no fault
  report could then give the game again.

## Consequences

- A test plays thousands of seeded games, keeps them half way and compares how
  they end, in debug and release.
- A fault is shown by keeping the game and stepping it in a test.
- A change of the rules changes what a day's board is. It has to be meant.
