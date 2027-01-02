# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

pantry-title = Pantry
pantry-use = Use one
pantry-delete = Delete
pantry-empty = Nothing in the pantry
pantry-packets = { $count ->
    [one] 1 packet
   *[other] { $count } packets
}
stock-food = Food
stock-packets = Packets

log-title = What was cooked
log-line = Line { $number }
log-new-lines = { $count ->
    [one] 1 new line
   *[other] { $count } new lines
}
