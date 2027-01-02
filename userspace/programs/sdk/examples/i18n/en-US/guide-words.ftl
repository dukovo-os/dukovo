# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# ANCHOR: words
parcel-receive = Mark as received
    .tooltip = Take the parcel off the list
# The name is what the sender typed.
parcel-from = A parcel from { $sender }
parcel-items = { $count ->
    [0] Nothing inside
    [one] 1 thing inside
   *[other] { $count } things inside
}
parcel-due = It arrives on { $day }.
# ANCHOR_END: words

# ANCHOR: marks
erase = This erases <b>all</b> of { $disk }.
# ANCHOR_END: marks
