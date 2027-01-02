# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The shelf of src/actions/words/tests.rs, whose cards and queries the
# tests of a client's calls read.

shelf-lend = Lend
    .card = Lend { $book } to { $to }
shelf-remove = Remove
    .card =
        Remove { $books-count ->
            [one] one book
           *[other] { $books-count } books
        }
    .confirm = Remove them for good?
shelf-set-mood = Set the mood
    .card =
        { $mood ->
            [busy] Be busy
           *[calm] Be calm
        }
shelf-cheer = Cheer up
shelf-due = Set the day
    .card =
        { $day ->
            [tomorrow] Due tomorrow
           *[other] Due on { DATETIME($day, dateStyle: "long") }
        }
shelf-rate = Rate
    .arg-stars = Number of stars
shelf-shelve = Shelve
    .card = Put it in a row
shelf-note = Note
    .card = Keep a note
shelf-ask = Ask a friend
    .card =
        { $mood ->
            [busy]
                Write to { $to } by { DATETIME($day, dateStyle: "long") } { $loud ->
                    [true] at once
                   *[false] at leisure
                }
           *[other] Write to nobody
        }
shelf-sound = Sound
    .card =
        { $loud ->
            [true] Loud
           *[other] Quiet
        } and { $long ->
            [false] short
           *[true] long
        }
shelf-mail = Mail
    .card = Mail two letters
shelf-order = Order
    .card = Order books { shelf-order-for }
shelf-order-for = for { $address }

shelf-address = Address
shelf-file = File
shelf-record = Record
shelf-described = Forget { $book }

mood-calm = Calm
mood-busy = Very busy

shelf-query-title =
    .card = Read the title of { $book }

shelf-query-tagged =
    .card = Count the books of a tag
    .arg-tag = Written on them

shelf-query-address =
    .card = Read where the books are

shelf-prompt-review = Review { $book } with the word { $word }.
    .description = Review a book
shelf-prompt-count-up = Count to { $most }.
    .description = Count up
shelf-prompt-ask = Say what is missing.

# The memos of src/actions/memos_app.rs, which the tests of a client's
# calls call.

memo-rename = Rename
    .card = Rename { $memo } to { $title }
memo-remove = Remove
memo-remove-next = Remove the next one
memo-new = New memo
memo-break = Break
memo-size = Size
memo-locked = Lock
memo-policy = Policy
memo-mail = Mail
memo-share = Share
memo-file = File
    .card = File { $memo }
memo-help = Help
memo-import = Import
memo-fetch = Fetch
memo-show = Show
post-send = Send
post-deliver = Deliver
post-empty-tray = Empty the tray
board-sort = Sort
page-zoom = Zoom

# The tray of src/host/guard_tests.rs.

tray-open = Open
tray-open-first = Open the first
tray-delete = Delete
tray-delete-open = Delete the open memo
tray-file = File
tray-read = Read from the disk
tray-file-and-open = File and open another
tray-tell = Tell of the open memo
tray-empty = Empty
    .confirm = Empty the tray?

# host/guard_popup_tests.rs
desk-note = Write
desk-name = Name
desk-level = Level
desk-size = Size
desk-query = Look for
desk-pick = Pick

# host/guard_list_tests.rs
rack-put = Put
rack-close = Close
rack-open = Open

# testing/service_tests.rs
outbox-write = Write a draft
    .card = Write { $text } to draft { $draft }
outbox-send = Send a draft
outbox-window-look = Look
outbox-query-read = Read a draft
    .card = what draft { $draft } says
outbox-query-all = Read the drafts
    .card = what every draft says
outbox-help = Help
guest-ask = Ask who calls

# The stage of src/testing/client_told_tests.rs, whose client is told why
# nothing opens.

taken-board-take-back = Take back
own-counter-clear = Clear
stage-show = Show the screen
stage-insist = Show the screen in any case
stage-try = Try the screen
stage-settings = Open settings
stage-manual = Open the manual
stage-recording = Show the recording
stage-settings-and-count = Open settings and count
stage-terminal = Terminal

# The vault of src/testing/secret_tests.rs, whose passphrase no client gives.

vault-type = Passphrase for { $disk }
    .title = Passphrase
vault-unlock = Unlock { $disk }
    .title = Unlock
    .undo = Unlock { $disk }
vault-lock = Lock
vault-close = Close the disk

# The samples of the documentation of Secret, as_administrator, unlock_page,
# last_press and ActsOn::administrator.
disk-passphrase = Passphrase
clock-berlin = Use the time of Berlin
clock-use = Use the time of a place
clock-unlock = Change these settings…
clock-lock = Lock
page-do = Have the service do it
