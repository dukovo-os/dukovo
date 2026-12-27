<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1323. One frame round five looks: the strip on the glass, the home page and the plates

- Status: Accepted
- Date: 2026-12-26

## Context

Each game has a place of its own, in the colors of its icon: a garden at night,
a quarry, a sky, a mosaic, a table with cloth. A person who knows one game
should know where everything is in the next, and words over a picture have to
be read in every one.

## Decision

- **A strip on the window's own glass** (`.extend_glass()`): what counts at the
  start, the name in the middle, Pause or Undo and the Game menu at the end. In
  a narrower window parts leave one after the other, the name first. The count
  that matters never leaves.
- **A home page of one build**: the ways to play, their choices, today's, the
  best, and one button in the highlight, which goes on where a game is under
  way. Escape leads home. On a small page that button is right under the title.
- **The first start of all is a game** that waits, with one line of what to
  press. Every later start is the home page. Suit Yourself has five games to
  choose from, so it begins at home.
- **Plates** (`plate`, `cover`) carry what is said over a scene. A view has one
  prominent button, and Enter presses it.
- **A game window** opens at 944 by 640, after that as it was left, and is no
  narrower than 330 nor lower than 300.
- **Colors are each game's own**, in one file, `look.toml`, for dark and light.
  A test holds what is played with to 3:1 or more, and words to 4.5:1. High
  contrast uses the computer's colors and tells things apart by shape.
- **Effects** follows the computer's choice for reduced motion, or is Full or
  Calm. Calm changes how it looks and not the game. Nothing flashes.
- **A game stops where it goes by itself.** Meander pauses when the person
  goes to another window and waits for a turn. Mine Mosaic's and Suit
  Yourself's clocks stand and everything stays in sight.

## Alternatives

- **The desktop's colors in every game.** The games would be five forms with
  different words on them.
- **A frame of its own in each game.** A person learns five, and each lacks
  something another has.
- **Words straight on the scene.** They can't be held to a contrast, as the
  scene under them changes.

## Consequences

- A change of the frame is made in each game, as they share no crate (ADR
  1320). What is a control is DukUI's.
- A game that adds a color has to add it to the test of its contrasts.
