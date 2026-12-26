# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

link-copy-newest = Copy newest
link-copy-password = Copy password
link-add = Paste link
link-import = Import links
link-count = { $count ->
    [0] No links
    [one] { $count } link
   *[other] { $count } links
}
link-none = There are no links.
link-paste-empty = The clipboard holds no text.
link-paste-large = The text on the clipboard is too long.
link-paste-failed = The clipboard could not be read.
link-password-note = The password leaves the clipboard after { $seconds } seconds.

board-todo = { $count ->
    [0] Nothing to do
    [one] { $count } task to do
   *[other] { $count } tasks to do
}
board-move-first = Finish first task
board-done = { $count ->
    [0] Nothing is done
    [one] { $count } task done
   *[other] { $count } tasks done
}
