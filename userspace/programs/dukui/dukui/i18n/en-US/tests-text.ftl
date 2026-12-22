# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# These messages serve DukUI's own tests of `t!`; no app shows them.

tests-text-greeting = Hello
    .tooltip = Say hello
tests-text-notes-count = { $notes-count ->
    [one] One note
   *[other] { $notes-count } notes
}
tests-text-failed = Could not save: { $reason }
tests-text-renamed = Renamed { $old-title } to { $title }
tests-text-disk-full = The disk is full.
-tests-text-app = Notes
tests-text-welcome = Welcome to { -tests-text-app }. { tests-text-failed }
tests-clock-copy = Copy the time
