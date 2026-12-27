# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

import-start = Start
import-stop = Stop
import-progress = Import
import-copying = Copying photo { $photo } of 40
import-seen = { $count ->
    [one] { $count } photo on the camera
   *[other] { $count } photos on the camera
}
import-done = { $count ->
    [one] Copied { $count } photo
   *[other] Copied { $count } photos
}

radio-add = Add
radio-songs = { $count ->
    [one] 1 song
   *[other] { $count } songs
}
radio-newest = Newest: number { $number }

inbox-offline = You are offline.

station-name = Name of the station
station-found = Stations like { $name }
