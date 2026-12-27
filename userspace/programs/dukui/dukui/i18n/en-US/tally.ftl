# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The messages of examples/tally.rs, whose points a window and a terminal
# count.

tally-add = Count { $value }
    .title = Count
tally-bring-here = Bring It Here
tally-damaged = { tally-rounds } The tally before it was damaged. It is kept as { $name }.
tally-elsewhere = The tally is open in the { $place ->
        [terminal] terminal
       *[window] window
    }.
tally-no-points = { $said } is no number of points.
tally-rounds = { $count ->
        [one] One round is counted.
       *[other] { $count } rounds are counted.
    }
tally-sum = { $sum } points
