# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What Atlas's windows say. The names of files, of kinds and of what the
# menus do are file-kit's.

# The parts of the window.
atlas-sidebar = Places
atlas-favorites = Favorites
# Under Favorites while there are none.
atlas-no-favorites = Drag a folder here to keep it close
atlas-add-favorite = Add this folder to Favorites
atlas-drop-favorite = Add to Favorites
# A folder of the home that was not there before.
atlas-new = new
atlas-this-computer = This computer
atlas-details = Details
atlas-places-menu = Places
atlas-views = Views
atlas-help = Help
atlas-title-two = { $left } | { $right }
atlas-side-by-side = { $left } and { $right }, side by side
atlas-close-tab = Close { $name }

# The address.
atlas-steps-above = The folders above
atlas-folders-in = Folders in { $name }
atlas-places = Places
atlas-drives = Drives
atlas-address-nothing = Type where to go, such as ~/documents
atlas-address-no-folder = Atlas cannot open addresses that begin with “{ $kind }”
atlas-address-not-connected = The folders of { $computer } are not attached here
atlas-address-nothing-there = There is nothing at { $name }
atlas-address-near = There is no “{ $name }” in { $folder }. Did you mean “{ $near }”?
atlas-address-missing = There is no “{ $name }” in { $folder }

# The line over a folder. Its parts stand beside each other.
atlas-line = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
atlas-line-on = { atlas-line } · on { $drive }
atlas-line-size = { atlas-line } · { $size }
atlas-line-size-on = { atlas-line } · { $size } · on { $drive }
atlas-line-chosen = { atlas-line } · { $chosen } chosen
atlas-line-chosen-size = { atlas-line } · { $chosen } chosen, { $size }
atlas-drives-line = { $count ->
    [one] { $count } drive
   *[other] { $count } drives
}
# What is plugged in beside them.
atlas-phones-line = { $kind ->
    [camera] { $count ->
        [one] { $count } camera
       *[other] { $count } cameras
    }
    [player] { $count ->
        [one] { $count } music player
       *[other] { $count } music players
    }
   *[phone] { $count ->
        [one] { $count } phone
       *[other] { $count } phones
    }
}
# Those one after the other: "3 drives, 1 phone".
atlas-computer-line = { $line }, { $more }
# On the card of a phone.
atlas-phone-works = Files are being copied now
atlas-sort = Sort: { $by }

# The details at the bottom.
atlas-chosen = { $count } items chosen
atlas-together = { $size } together
atlas-at-least = At least { $size } together
atlas-free-label = Free
atlas-free = { $free } of { $all }

atlas-fact = { $fact }:
# Beside the folder that something in the Trash was in.
atlas-was-in = Was in
# A folder, by the folders it is in.
atlas-within = { $above } / { $name }
atlas-you = You
atlas-you-change = can change it
atlas-you-read = can only read it
atlas-you-closed = cannot open it

# The tip of a file, a line for each of what is known of it.
atlas-tip =
    { $above }
    { $below }
atlas-tip-size = { $what }, { $size }
atlas-tip-changed = Changed { $when }

# What a column says.
atlas-dash = —
atlas-size-so-far = { $size }…
# What a chosen file is, in Columns.
atlas-kind-size = { $kind } · { $size }
atlas-kind-app = App
atlas-kind-link = Link to { $to }
atlas-kind-link-gone = Link to { $to }, which is gone

# A file that is being worked on, and work.
atlas-deleting = Deleting
atlas-stop = Stop
atlas-take-back = Undo
atlas-work-lost = The connection to the file service broke. The work may still be going on: “Show running work” in Organize says how far it is.
atlas-ending-changed = The ending changed from { $from } to { $to }
atlas-ending-gone = The ending { $ending } is gone
atlas-path-copied = { $count ->
    [one] The path is copied
   *[other] { $count } paths are copied
}
atlas-nothing-to-paste = There are no files to paste
atlas-not-written = A setting could not be written, so it is as it was before: { $why }

# Choosing a folder or a file for something.
atlas-choose-copy = Copy to
atlas-choose-move = Move to
atlas-choose-put-back = Put back into
atlas-choose-target = What “{ $name }” is to lead to

# Why something cannot be done now.
atlas-cannot-back = There is no folder to go back to
atlas-cannot-forward = There is no folder to go forward to
atlas-cannot-up = There is nothing above this place
atlas-cannot-cross = There is one folder here, with nothing beside it
atlas-sheet-not-ready = Type a name first

# The sheet with one name.
atlas-sheet-done = OK
atlas-name-favorite = Name in the sidebar
atlas-name-favorite-here = The folder itself keeps its name. Leave this empty to show that.
atlas-name-drive = Name of the drive
atlas-choose-by-name = Choose by name
atlas-choose-example = A word that the names hold, or a pattern such as *.jpg

# What is wrong with a name for a file.
atlas-name-empty = A file needs a name
atlas-name-dots = “.” and “..” are the names of folders already
atlas-name-long = This is { $has } bytes long, and a name can have { $most }
atlas-name-control = There is a character in it that cannot be seen
atlas-name-character = A name cannot hold “{ $character }”
atlas-name-character-drive = This drive cannot write “{ $character }” in a name
atlas-name-end = On this drive a name cannot end with a period or a space
atlas-name-device = Windows keeps “{ $name }” for itself, so this drive cannot use it
atlas-name-there = There is already a file with that name
atlas-name-folder-there = There is already a folder with that name

# The lines under the command bar.
atlas-greeting = New here? Press a letter to jump to a name, F2 to rename, and Ctrl+? for every key
atlas-administrator =
    { $minutes ->
        [one] You are looking as administrator. Nothing can be opened or changed from here. It ends in { $minutes } minute.
       *[other] You are looking as administrator. Nothing can be opened or changed from here. It ends in { $minutes } minutes.
    }
atlas-end-now = End now
atlas-title-administrator = { $name }, as administrator
atlas-read = Close

# A folder with nothing to show.
atlas-empty = This folder is empty
atlas-new-folder = New folder
atlas-only-hidden = Only hidden files here
atlas-only-hidden-count = { $count ->
    [one] One name begins with a dot.
   *[other] { $count } names begin with a dot.
}
atlas-show-them = Show them
atlas-trash-empty = The Trash is empty
atlas-closed = You may not look into this folder
atlas-closed-whose = It belongs to { $owner }.
atlas-look-as-administrator = Look as administrator…
atlas-gone = This folder was deleted or moved
atlas-gone-thrown = This folder was deleted
atlas-gone-in-trash = It is in the Trash.
# $since is a time, for today, or a day.
atlas-gone-since = It has been in the Trash since { $since }.
atlas-put-it-back = Put it back
atlas-go-to = Go to { $place }
atlas-taken-out = { $drive } was taken out
atlas-taken-out-why = Put it back in and this goes on by itself.
atlas-not-a-folder = This is a file, not a folder
atlas-unreadable = This folder could not be read
atlas-waiting = This folder does not answer yet
atlas-waiting-why = Its drive or its computer may be asleep, or away.
atlas-stop-waiting = Stop waiting
atlas-stopped = Nothing was read, since you stopped waiting

# Starting other programs.
atlas-no-app = The app could not be started: { $why }
atlas-app-of-terminal = { $app } has no window. In Terminal, type { $command } to use it.
atlas-app-without-window = { $app } has no window to open. Other programs use it.
atlas-app-unread = The files of this app are not whole, so it is not known what to uninstall. Install it again first.
atlas-no-settings = Settings could not be opened: { $why }
atlas-no-terminal = Terminal could not be opened: { $why }
atlas-not-allowed-to-run = The program could not get the right to be run: { $why }

# Questions, and what cannot be done.
atlas-ask-trash = { $count ->
    [one] Move “{ $name }” to the Trash?
   *[other] Move { $count } items to the Trash?
}
atlas-ask-no-undo = This cannot be undone.
atlas-ask-no-trash = Files from here are deleted for good. There is no Trash for them.
atlas-ask-empty = Empty the Trash?
atlas-ask-empty-drive = Empty the Trash on { $drive }?
# What is in the Trash: "5 items, 1.3 GB, SANDISK’s among them".
atlas-ask-empty-size = { $items }, { $size }
atlas-ask-empty-all = { $what }. This cannot be undone.
atlas-ask-empty-drives = { $what }, { $drives }’s among them. This cannot be undone.
atlas-ask-open-many = { $count ->
    [one] Open { $count } item?
   *[other] Open { $count } items at once?
}
atlas-ask-program = “{ $name }” is a program ({ $kind })
atlas-link-broken = “{ $name }” leads to something that is gone
atlas-link-broken-to = It pointed to { $to }.
atlas-nothing-opens = Nothing here opens “{ $name }”
atlas-nothing-opens-kind = Its kind is { $kind }. An app that opens this kind can be added later.
atlas-favorite-gone = { $name } is gone
atlas-favorite-gone-ask = Its folder was deleted or moved, or its drive is not here. Remove it from Favorites?
atlas-ask-rename-place = Rename this folder?
atlas-needs-administrator-in = Changing { $folder } needs an administrator
atlas-needs-administrator = This needs an administrator
atlas-needs-administrator-ask = Nothing is changed so far. Go on, and one is asked for their password.
atlas-drive-in-use-ask = Close it there, or go to it now. What Atlas had open on the drive is closed already.
atlas-drive-works = { $what } is not finished
atlas-drive-works-ask = { $left }. The drive can be pulled out once all of it is written.
atlas-drive-trash = The Trash of { $drive } holds { $size }
atlas-drive-trash-files = The Trash of { $drive } holds files
atlas-drive-trash-ask = Those files take space on the drive until its Trash is emptied.

# The answers.
atlas-reply-cancel = Cancel
atlas-reply-close = Close
atlas-reply-keep = { $count ->
    [one] Keep it
   *[other] Keep them
}
atlas-reply-trash = Move to Trash
atlas-reply-delete = Delete for good
atlas-reply-empty = Empty the Trash
atlas-reply-open-all = Open them all
atlas-reply-read = Look at it
atlas-reply-run = Run in Terminal
atlas-reply-point-elsewhere = Point it elsewhere…
atlas-reply-remove-favorite = Remove it
atlas-reply-rename = Rename it
atlas-reply-properties = Properties
atlas-reply-show = Show { $program }
atlas-reply-try-again = Try again
atlas-reply-continue = Continue
atlas-reply-eject = Eject
atlas-reply-eject-when-done = Eject when done
atlas-reply-stop-and-eject = Stop and eject
atlas-reply-empty-and-eject = Empty it and eject

## Several names at once.

atlas-names-title = Rename { $count ->
    [one] { $count } item
   *[other] { $count } items
}
atlas-names-way = How to name them
rename-way-replace = Replace words
rename-way-add = Add words
rename-way-number = Number them
atlas-names-find = Find
atlas-names-with = Put there
atlas-names-added = Words
atlas-names-side = Where the words go
rename-side-before = Before the name
rename-side-after = After the name
atlas-names-pattern = Name
atlas-names-start = Start at
atlas-names-insert-number = {"{"}n{"}"} number
atlas-names-insert-day = {"{"}day{"}"} day changed
atlas-names-insert-old = {"{"}old{"}"} old name
atlas-names-list = Old and new names
atlas-names-row = { $from } becomes { $to }
atlas-names-row-wrong = { $from } cannot become { $to }. { $why }
atlas-names-twice = Two files would get this name
atlas-names-no-day = The day it was changed is not known
atlas-names-bad = { $count ->
    [one] One name cannot be given. It says why.
   *[other] { $count } names cannot be given. Each says why.
}
atlas-names-one-undo = One Undo takes all of it back.
atlas-names-rename = { $count ->
    [0] Rename
   *[other] Rename { $count }
}
atlas-names-not-ready = Change the names first, so that each file gets one of its own

## The window of every key.

atlas-keys-title = Every key in Atlas
atlas-keys-search = Find a key or a command
atlas-keys-none = Nothing has that name or key
atlas-keys-made = This list is made from what works in the window now.
atlas-keys-close = Close
atlas-keys-going = Going about
atlas-keys-windows = Windows and tabs
atlas-keys-opening = Opening
atlas-keys-changing = Changing
atlas-keys-choosing = Choosing
atlas-keys-looking = Looking
atlas-keys-cut-copy-paste = Cut, copy, paste
atlas-keys-undo-redo = Undo, redo
atlas-keys-larger-smaller = Larger, smaller
atlas-keys-views = The nine views
atlas-keys-to = to
atlas-keys-address = The address
atlas-keys-close-tab = Close
atlas-keys-reopen = Open the last closed
atlas-keys-in-tab = In a new tab
atlas-keys-in-window = In a new window
atlas-keys-menu = Its menu
atlas-keys-copy-path = Copy the path
atlas-keys-new-folder = New folder
atlas-keys-rename = Rename
atlas-keys-trash = To the Trash
atlas-keys-delete = Delete for good
atlas-keys-all = All
atlas-keys-others = The others
atlas-keys-by-name = By name

## The window with the work under way, and the names that are taken.

atlas-work-title = { $what }: { $percent }%
atlas-work-title-none = Running work
atlas-work-none = No work is running
atlas-work-closing = Closing this window does not stop the work.
atlas-work-close = Close
atlas-work-pause = Pause
atlas-work-go = Go on
atlas-work-stop = Stop
atlas-work-first = Do this first
atlas-work-try-now = Try now
atlas-work-leave-out = { $count ->
    [one] Leave it out
   *[other] Leave them out
}
atlas-work-use-names = Use these names
atlas-work-answer = Answer…
atlas-work-clear = Clear
atlas-work-leave-it = Leave it
atlas-work-try-again = Try again
atlas-work-try-again-administrator = Try again as administrator
atlas-work-copy-list = Copy the list
atlas-work-list-copied = { $count ->
    [one] One line copied
   *[other] { $count } lines copied
}
atlas-work-more = More
atlas-work-left-title = What was left out
atlas-work-left-reading = Reading the list…
atlas-work-left-unread = The list could not be read.
atlas-work-check = Check it after
atlas-work-speed = Speed now: { $speed }
atlas-work-a-second = { $size } a second
atlas-work-now = Now: { $name }
atlas-work-counts = { $done } of { $of } items
atlas-work-counts-bytes = { $done } of { $of } items, { $bytes } of { $all }
atlas-work-graph = Speed over time
atlas-work-stop-question = Stop this work?
atlas-work-stop-question-below = What is whole stays. The file it is at is not kept.
atlas-work-leave-question = Leave this work unfinished?
atlas-work-leave-question-below = What was only half copied is deleted.
atlas-work-keep = Keep it

atlas-clash-heading = { $count ->
    [one] One file is there already. What should happen to it?
   *[other] { $count } files are there already. What should happen to them?
}
atlas-clash-others-copied = { $count ->
    [one] The other one is copied.
   *[other] The other { $count } are copied.
}
atlas-clash-others-moved = { $count ->
    [one] The other one is moved.
   *[other] The other { $count } are moved.
}
atlas-clash-others-done = { $count ->
    [one] The other one is done.
   *[other] The other { $count } are done.
}
atlas-clash-joined = { $count ->
    [one] Two folders named { $name } became one.
   *[other] { $count } folders became one with those of the same name.
}
atlas-clash-for-all = For all of them:
atlas-clash-replace = Replace
atlas-clash-replace-for-good = Replace for good
atlas-clash-keep-both = Keep both
atlas-clash-leave-out = Leave out
atlas-clash-replace-older = Replace older ones
atlas-clash-list = Files that are there already
atlas-clash-from = Coming from { $folder }
atlas-clash-coming = Coming
atlas-clash-there = There already in { $folder }
atlas-clash-there-unknown = There already
atlas-clash-newer = newer
atlas-clash-larger = larger
atlas-clash-same-inside = The same inside
atlas-clash-row = { $name }: { $answer }
atlas-clash-same = Leave out files that are the same
atlas-clash-stop-copy = Stop the copy
atlas-clash-stop-move = Stop the move
atlas-clash-later = Answer later
atlas-clash-reading = Reading the names…
atlas-clash-one = Replace { $name }?
atlas-clash-one-older = The one in { $folder } is older, from { $when }, and has { $size }.
atlas-clash-one-newer = The one in { $folder } is newer, from { $when }, and has { $size }.
atlas-clash-one-as-old = The one in { $folder } is from { $when } too, and has { $size }.
atlas-clash-one-below = { $compared } { $fate }
atlas-clash-one-trash = It would go to the Trash.
atlas-clash-one-gone = It would be gone for good.
row-choice-replace = Replace
row-choice-keep-both = Keep both
row-choice-leave-out = Leave out

## The window Properties.
atlas-properties-title = Properties of { $name }
atlas-properties-title-items = Properties of { $count ->
    [one] { $count } item
   *[other] { $count } items
}
atlas-properties-items = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
atlas-properties-at-once = Changes are made at once.
atlas-properties-gone = It is not there any more
atlas-properties-taken-out = The drive was taken out
atlas-properties-close = Close
# A choice or box with no words of its own beside it is named by what is around
# it.
atlas-properties-show = Pages
atlas-properties-level = { "" }
atlas-properties-bit = { "" }
atlas-properties-pick = { "" }
atlas-properties-everyone = For
atlas-properties-show-target = Show what it points to
atlas-properties-add-person = Add a person or group…
atlas-properties-add = Add
atlas-properties-cancel = Cancel
atlas-properties-run = May be run as a program
atlas-properties-inside = Use for everything inside
atlas-properties-eject = Eject
    .title = Show the program
# General.
atlas-properties-name = Name
atlas-properties-name-long = A drive's name can have { $most } bytes at most
atlas-properties-kind = Kind
atlas-properties-kind-format = { $kind }, { $format }
atlas-properties-version = Version
atlas-properties-publisher = Publisher
atlas-properties-leads = Leads to
atlas-properties-change = Change…
atlas-properties-there-label = There
atlas-properties-there = Yes
atlas-properties-there-not = No, it is not there
atlas-properties-there-folder = { $count ->
    [one] Yes, a folder with { $count } item
   *[other] Yes, a folder with { $count } items
}
atlas-properties-trash-link-folder = Moving the link to the Trash leaves the folder where it is.
atlas-properties-trash-link = Moving the link to the Trash leaves what it points to where it is.
atlas-properties-in = In
atlas-properties-size = Size
atlas-properties-on-drive = On the drive
atlas-properties-in-files = { $count ->
    [one] { $size } in { $count } file
   *[other] { $size } in { $count } files
}
atlas-properties-counting-in = { $count ->
    [one] { $size } in { $count } file, counting…
   *[other] { $size } in { $count } files, counting…
}
atlas-properties-at-least-in = { $count ->
    [one] At least { $size } in { $count } file
   *[other] At least { $size } in { $count } files
}
atlas-properties-made = Made
atlas-properties-changed = Changed
atlas-properties-opened = Opened
atlas-properties-between = { $first } to { $last }
atlas-properties-checksum = Checksum
atlas-properties-count-it = Count it
atlas-properties-counting = Counting the checksum
atlas-properties-copy = Copy
atlas-properties-same = The same as the one you copied
atlas-properties-unread = It could not be read: { $why }
atlas-properties-from = Came from
atlas-properties-from-host = { $host } on { $day }
atlas-properties-from-network = The network on { $day }
atlas-properties-forget-this = Forget this
atlas-properties-not-forgot = Where it came from could not be forgotten: { $why }
atlas-properties-not-done = Not changed: { $why }
atlas-properties-mixed = Mixed
atlas-properties-goes-to-all = { $count ->
    [one] What you change here goes to it.
   *[other] What you change here goes to all { $count }.
}
atlas-properties-list = { $all }, { $next }
atlas-properties-pictures = { $count ->
    [one] { $count } picture
   *[other] { $count } pictures
}
atlas-properties-documents = { $count ->
    [one] { $count } document
   *[other] { $count } documents
}
atlas-properties-songs = { $count ->
    [one] { $count } song
   *[other] { $count } songs
}
atlas-properties-videos = { $count ->
    [one] { $count } video
   *[other] { $count } videos
}
atlas-properties-folders = { $count ->
    [one] { $count } folder
   *[other] { $count } folders
}
atlas-properties-other-files = { $count ->
    [one] { $count } other file
   *[other] { $count } other files
}
atlas-properties-may-all = { $may ->
    [change] can change all of them
    [look] can look at all of them
   *[nothing] cannot open them
}
# Who may use it.
atlas-properties-you = You
atlas-properties-says = { $may ->
    [change] can change { $what ->
        [folder] this folder.
        [many] all of them.
       *[file] this file.
    }
    [look] can look at { $what ->
        [many] them.
       *[file] it.
    }
    [nothing] cannot open { $what ->
        [many] them.
       *[file] it.
    }
   *[mixed] may do different things with them.
}
atlas-properties-others-say = { $may ->
    [change] Others can change { $what ->
        [many] them.
       *[file] it.
    }
    [look] Others can look at { $what ->
        [many] them.
       *[file] it.
    }
    [nothing] Others cannot open { $what ->
        [many] them.
       *[file] it.
    }
   *[mixed] Others may do different things with them.
}
atlas-properties-people-in = People in { $group }
atlas-properties-owner = Owner
atlas-properties-person = Person on this computer
atlas-properties-group = { $count ->
    [one] Group, { $count } person
   *[other] Group, { $count } people
}
atlas-properties-group-bits = Group
atlas-properties-everyone-else = Everyone else
atlas-properties-on-computer = on this computer
atlas-properties-nobody-to-add = Everybody is in the list already
atlas-properties-add-who = Who is to be added?
atlas-properties-link-rights = A link has no rights of its own: what it points to has them.
atlas-properties-no-rights = This drive keeps no rights for single files.
atlas-properties-detailed-rights = Detailed rights
atlas-properties-read-bit = Read
atlas-properties-write-bit = Write
atlas-properties-run-bit = Run
atlas-properties-others = Others
atlas-properties-bit-name = { $who }: { $right }
# A drive.
atlas-properties-made-by = Made by
atlas-properties-used = Used
atlas-properties-free = Free
atlas-properties-its-trash = Its Trash
atlas-properties-empty = Empty it…
atlas-properties-files = Files
atlas-properties-for = For
atlas-properties-me = Only me
atlas-properties-everyone-here = Everyone here
# The pages, and what a line of the list may do.
properties-page-general = General
properties-page-rights = Who may use it
properties-level-change = Can change
properties-level-look = Can look
properties-level-nothing = Nothing
properties-level-mixed = Mixed
properties-who-owner = The owner
properties-who-group = The file's group
properties-who-others = Everyone else
properties-who-person = A person
properties-who-people = A group

## This computer and the Trash

atlas-room-used = How full it is
atlas-up-to-each = up to { $size } each
atlas-drive-yours = Yours
atlas-drive-change = to read and change
atlas-drive-only-read = to read
atlas-drive-files = Files
atlas-eject-after-work = Leaves when the work on it is done
atlas-eject-after-emptying = Leaves when its Trash is empty
atlas-eject-under-way = Being ejected. Leave it in
atlas-not-ejected = { $drive } was not ejected
atlas-trash-goes = { $days ->
    [one] Items are deleted for good a day after they came here.
   *[other] Items are deleted for good { $days } days after they came here.
}
atlas-trash-stays = Items stay here until you empty the Trash.
atlas-trash-change = Change…

## Bringing in photos

atlas-photos-choose-all = Choose all
atlas-photos-choose-none = Choose none
atlas-photos-small = Small photos
atlas-photos-medium = Medium photos
atlas-photos-large = Large photos
atlas-photos-photos = Photos

# What is on the phone, over its photos.
atlas-photos-looking = { $count ->
    [0] Looking for photos…
    [one] Looking for photos… { $count } so far
   *[other] Looking for photos… { $count } so far
}
atlas-photos-new-since = { $count } new since { $day }, { $size } · { $before } came in before
atlas-photos-new = { $before ->
    [0] { $count } new, { $size }
   *[other] { $count } new, { $size } · { $before } came in before
}
atlas-photos-nothing-new = Nothing new · { $before } came in before
atlas-photos-show = Show: { $which }
atlas-photos-new-ones = New ones
atlas-photos-all = All photos
atlas-photos-all-here = All photos are here already
atlas-photos-came-before = { $count ->
    [one] { $count } came in before.
   *[other] { $count } came in before.
}
atlas-phone-in-use = Files are being copied from { $name } or to it. Disconnect it when that is done.
atlas-phone-not-let-go = { $name } was not disconnected. { $why }
atlas-photos-gone = { $name } is not plugged in
atlas-photos-gone-why = Plug it in and this goes on by itself.
atlas-photos-no-card = Its storage does not show. If it has a memory card, put that in.
atlas-photos-unreadable = The photos could not be read
atlas-photos-not-all = Not all photos were found. { $why }
atlas-photos-look-again = Look again

# Over the photos of a day.
atlas-photos-no-day = Without a date
atlas-photos-weekday = { $weekday }, { $day }
atlas-photos-count = { $count ->
    [one] { $count } photo
   *[other] { $count } photos
}
atlas-photos-count-videos = { $count ->
    [one] { $count } video
   *[other] { $count } videos
}
atlas-photos-count-both = { $photos ->
    [one] { $photos } photo
   *[other] { $photos } photos
}, { $videos ->
    [one] { $videos } video
   *[other] { $videos } videos
}
atlas-photos-came-in = Came in before
atlas-photos-spoken-before = { $name }, came in before

# Where they go, at the foot.
atlas-photos-to = To
atlas-photos-within = { $above } › { $below }
atlas-photos-elsewhere = Another folder…
atlas-photos-choose-folder = Where photos go
atlas-photos-by-month = A folder for each month
atlas-photos-by-day = A folder for each day
atlas-photos-folders = What the folders are for
atlas-photos-delete-after = Delete from the phone after each is checked
atlas-photos-cancel = Cancel
atlas-photos-bring-in = { $count ->
    [0] Bring in
   *[other] Bring in { $count }
}
atlas-photos-under-way = Files are being copied from it now
atlas-photos-none-chosen = No photo is chosen
atlas-photos-open = Open the folder
atlas-photos-no-folder = The folder for them could not be made. { $why }
