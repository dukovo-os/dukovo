# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# These messages serve the handbook's examples in examples/games.rs.

games-tile-open = Row { $row }, column { $column }, open
games-tile-closed = Row { $row }, column { $column }, closed
games-left = Left
games-fire = Fire
games-pause = Pause
games-shield = Shield
games-over = You won
games-paused = Paused
games-so-far = Points
games-points = { $points ->
    [one] { $points } point
   *[other] { $points } points
}

cards-play-card = Card { $value }
    .title = Play or take back a card

field-open = Tile { $value }
    .title = Open a tile

round-pause = Pause
round-go-on = Go On
round-again = Start Again
