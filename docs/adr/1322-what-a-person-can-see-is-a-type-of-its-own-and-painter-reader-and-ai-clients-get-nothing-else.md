<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1322. What a person can see is a type of its own, and painter, reader and AI clients get nothing else

- Status: Accepted
- Date: 2026-12-26

## Context

A game of mines holds where they lie, and a solitaire holds the cards that are
face down. The same game is drawn, read out by a screen reader, told to an AI
client, pictured by the tests and written to logs. Each of these is a way for
what is hidden to get out, and a check at each of them would be forgotten at
the next one.

## Decision

- **The rules have a type, `Seen`, that holds what a person may see now.** It
  is made by the rules, and nothing else comes out of a game. It holds no mine
  under a closed tile and no card face down, not even as something unknown.
- **The painter, the words and the queries are made from `Seen` alone.** The
  rules' own fields are private to them.
- **A solver sees what a person sees.** Mine Mosaic's takes a view of open
  numbers and closed tiles, and no mine.
- **After the game everything is seen.** A card that was turned and then undone
  is hidden again.
- **A test holds it.** Two games that differ only in what is hidden are drawn,
  asked and read, and all of it must be alike.

## Alternatives

- **The whole game handed out, and each user of it careful.** One new query or
  log line leaks, and no test says which.
- **Hidden things blanked in a copy of the game.** The copy has the type of the
  game, so the compiler cannot tell it from the whole one.

## Consequences

- Meander's night hides the same from the screen, the reader and the terminal.
- A game keeps what it knows in two forms, and `Seen` is built at each change.
- The board's number is not in Mine Mosaic's `Seen`, as it would give the mines
  away. A day's board can still be worked out from the date by somebody with
  the source. That is why a game played with a client's moves is marked, and
  why results are not kept by secrecy.
