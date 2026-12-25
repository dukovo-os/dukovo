# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

player-play = Play
player-volume = Volume
player-add = Add track
player-tracks = { $count ->
    [0] No tracks
    [one] { $count } track
   *[other] { $count } tracks
}
player-nothing = There are no tracks.
player-queue = Queue
play-order-in-order = In order
play-order-shuffled = Shuffled

assistant-fetch = Fetch recipes
assistant-find = Find display
assistant-share = Share recipe
assistant-print = Print recipe
assistant-mail = Mail list
assistant-message = Send list
assistant-source = Open source
assistant-photograph = Photograph dish
assistant-record = Record note
assistant-shops = Shops nearby
assistant-capture = Capture window
assistant-set-clock = Set display clock

playlist-append = Add to playlist
queue-newest = Newest: track { $track }

timer-minutes = Set minutes
timer-shown = { $value ->
    [one] { $value } minute
   *[other] { $value } minutes
}
player-remove = Delete
