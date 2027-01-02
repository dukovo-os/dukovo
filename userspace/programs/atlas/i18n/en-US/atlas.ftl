# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What Atlas's windows say. The names of files, of kinds and of what the
# menus do are file-kit's.

# The parts of the window.
atlas-sidebar = Places
atlas-favorites = Favorites
# Under Favorites while there are none.
atlas-add-favorite = Add this folder to Favorites
atlas-drop-favorite = Add to Favorites
# A folder of the home that was not there before.
atlas-new = new
atlas-this-computer = This computer
atlas-details = Details
atlas-places-menu = Places
atlas-views = Views
atlas-icon-size = Icon size
atlas-help = Help
atlas-title-two = { $left } | { $right }
atlas-side-by-side = { $left } and { $right }, side by side
atlas-close-tab = Close { $name }

# The address.
atlas-steps-above = The folders above
atlas-folders-in = Folders in { $name }
atlas-places = Go to a place
atlas-drives = Drives
atlas-address-nothing = Type where to go, such as ~/documents
atlas-address-no-folder = Atlas cannot open addresses that begin with “{ $kind }”
atlas-address-not-connected = The folders of { $computer } are not attached here
atlas-address-nothing-there = There is nothing at { $name }
atlas-address-missing-near = There is no “{ $name }” in { $folder }.
atlas-address-near = Did you mean { $near }?
atlas-address-near-said = There is no “{ $name }” in { $folder }. Did you mean “{ $near }”? The Tab key leads to it.
atlas-address-missing = There is no “{ $name }” in { $folder }

# The line over a folder. Its parts stand beside each other.
atlas-line = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
atlas-line-drive = on { $drive }
atlas-line-on = { atlas-line } · { $on }
atlas-line-room = { atlas-line } · { $room }
atlas-line-size = { atlas-line } · { $size }
atlas-line-size-on = { atlas-line } · { $size } · { $on }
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
atlas-branch = Git branch
# What the screen reader says of a folder in the view List: "letters, on branch
# main".
atlas-name-and-branch = { $name }, { $branch }
atlas-folders = Folders
atlas-files = Files
atlas-hidden = Hidden
atlas-number = { $count }
# Beside the folder that something in the Trash was in.
atlas-was-in = Was in
# A folder, by the folders it is in.
atlas-within = { $above } › { $name }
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
# The branch of a folder that Git keeps the history of, or "at 1a2b3c4".
atlas-tip-branch = Git branch: { $branch }

# What a column says.
atlas-dash = —
atlas-size-so-far = { $size }…
# What a chosen file is, in Columns.
atlas-kind-size = { $kind } · { $size }
atlas-kind-app = App
atlas-kind-link = Link to { $to }
atlas-kind-link-gone = Link to { $to }, which is gone

# What a file says of itself: two facts in one line, then each by itself.
atlas-inside-two = { $first } · { $then }
atlas-inside-size = Size
atlas-inside-wide-high = { $width } × { $height }
atlas-inside-taken = Taken
atlas-inside-when = { $day }, { $time }
atlas-inside-place = Place
atlas-inside-north-east = { NUMBER($north, minimumFractionDigits: 4, maximumFractionDigits: 4) }° N, { NUMBER($east, minimumFractionDigits: 4, maximumFractionDigits: 4) }° E
atlas-inside-north-west = { NUMBER($north, minimumFractionDigits: 4, maximumFractionDigits: 4) }° N, { NUMBER($west, minimumFractionDigits: 4, maximumFractionDigits: 4) }° W
atlas-inside-south-east = { NUMBER($south, minimumFractionDigits: 4, maximumFractionDigits: 4) }° S, { NUMBER($east, minimumFractionDigits: 4, maximumFractionDigits: 4) }° E
atlas-inside-south-west = { NUMBER($south, minimumFractionDigits: 4, maximumFractionDigits: 4) }° S, { NUMBER($west, minimumFractionDigits: 4, maximumFractionDigits: 4) }° W
atlas-inside-camera = Camera
atlas-inside-lens = Lens
atlas-inside-title = Title
atlas-inside-author = Author
atlas-inside-artist = Artist
atlas-inside-album = Album
atlas-inside-plays = Length
atlas-inside-pages = Pages
atlas-inside-page-count =
    { $count ->
        [one] { $count } page
       *[other] { $count } pages
    }
atlas-inside-font = Font

# A file that is being worked on, and work.
atlas-deleting = Deleting
atlas-stop = Stop
atlas-take-back = Undo
atlas-not-written = A setting could not be written, so it is as it was before: { $why }

# Choosing a folder or a file for something.
atlas-choose-copy = Copy to
atlas-choose-move = Move to
atlas-choose-put-back = Put back into
atlas-choose-extract = Extract to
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

# The lines under the command bar.
atlas-greeting = New here? Press a letter to jump to a name, Space to preview, F2 to rename, and Ctrl+? for every key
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
atlas-no-folders = No folders here
atlas-empty-computer = { $computer } shares no folders
atlas-new-folder = New folder
atlas-only-hidden = Only hidden files here
atlas-only-hidden-count = { $count ->
    [one] One name begins with a dot.
   *[other] { $count } names begin with a dot.
}
atlas-show-them = Show them
atlas-trash-empty = The Trash is empty
atlas-recent-empty = Files you open show up here
atlas-recent-off = Files you open are not listed
atlas-recent-off-how = They are listed here while "Recent" is on in the settings of the Super menu.
# The folder of a recent file, over a narrow column.
atlas-column-in = In
atlas-recent-row = Recent files
atlas-recent-row-hide = Hide this row
atlas-line-recent = Files you opened or saved in the last 30 days
atlas-open-settings = Open the settings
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
atlas-ask-program = “{ $name }” is a program
atlas-ask-program-may = { $says } A program can do everything you can do. Run it only if you know who made it.
atlas-ask-run-marked = Run “{ $name }”?
atlas-ask-run-marked-may = It did not come with this computer or from its apps. Once it runs, it can read, change and delete all of your files.
atlas-runs-nowhere = “{ $name }” does not run here
atlas-runs-elsewhere = { $says } It is made for another system.
atlas-is-part = “{ $name }” is a part of a program
atlas-is-part-of = { $says } Programs load it by themselves, and nothing opens it.
atlas-ask-link = “{ $name }” is a link
atlas-ask-link-to = It leads to { $to }, and { $app } opens it.
atlas-ask-link-nowhere = It leads to { $to }. No app here opens it.
atlas-link-broken = “{ $name }” leads to something that is gone
atlas-link-broken-to = It pointed to { $to }.
atlas-nothing-opens = Nothing here opens “{ $name }”
atlas-nothing-opens-kind = Its kind is { $kind }, and no app here is made for it.
atlas-nothing-opens-but = Its kind is { $kind }. { $app } can open it.
atlas-favorite-gone = { $name } is gone
atlas-favorite-gone-ask = Its folder was deleted or moved, or its drive is not here. Remove it from Favorites?
atlas-ask-rename-place = Rename this folder?
atlas-ask-share-ends =
    { $count ->
        [one] Stop sharing “{ $name }” on the network?
       *[other] Stop sharing { $count } folders on the network?
    }
atlas-ask-share-ends-why =
    { $count ->
        [one] A folder that is renamed, moved or put into the Trash is shared no longer.
       *[other] Folders that are renamed, moved or put into the Trash are shared no longer.
    }
atlas-ask-share-ends-why-nfs =
    { $count ->
        [one] A folder that is renamed, moved or put into the Trash is shared no longer. A Linux or Unix machine that has it open can go on with it until this computer is restarted.
       *[other] Folders that are renamed, moved or put into the Trash are shared no longer. A Linux or Unix machine that has one open can go on with it until this computer is restarted.
    }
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
atlas-reply-storage-settings = Open the settings
atlas-reply-keep = { $count ->
    [one] Keep it
   *[other] Keep them
}
atlas-reply-trash-made = Move all of it to the Trash
atlas-reply-trash = Move to Trash
atlas-reply-delete = Delete for good
atlas-reply-empty = Empty the Trash
atlas-reply-open-all = Open them all
atlas-reply-read = Look at it
atlas-reply-run = Run in Terminal
atlas-reply-run-asks = Run in Terminal…
atlas-reply-run-marked = Run it
atlas-reply-copy-address = Copy the address
atlas-reply-follow = Open the link
atlas-reply-open-with = Open in { $app }
atlas-reply-other-app = Choose another app…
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

## An archive that would have written outside the folder it was unpacked into.

atlas-left-outside = { $count ->
    [1] One thing was left out
   *[other] { $count } things were left out
}
atlas-left-outside-why = { $more ->
    [0] “{ $name }”
    [1] “{ $name }” and one more
   *[other] “{ $name }” and { $more } more
} would have gone outside the folder. An honest archive does not do that.
# $why is the sentence above. $folder is what was unpacked: “The other 38 are
# in fonts.”
atlas-left-outside-rest = { $why } { $count ->
    [0] Nothing else was in it.
    [1] The other one is in { $folder }.
   *[other] The other { $count } are in { $folder }.
}

## The window that asks for the password of an archive.

atlas-locked = { $name } is locked
atlas-locked-below = Type its password to extract what is in it.
atlas-locked-pack = Type the password that it is to open with once more.
atlas-locked-wrong = That password is not right. Try another one
atlas-locked-empty = Type the password first
atlas-locked-tries = The password is being tried

## The sheet that packs files into an archive.

atlas-pack-title = { $count ->
    [1] Compress { $name }
   *[other] Compress { $count } items
}
atlas-pack-name = Name
atlas-pack-kind = Kind
archive-kind-zip = ZIP
archive-kind-tar-zst = TAR.ZST
archive-kind-seven-z = 7Z
atlas-pack-kinds = ZIP opens on every computer. TAR.ZST is smaller and keeps who may use what.
atlas-pack-password = Password
# In the field for the password, while nothing is typed.
atlas-pack-none = None
atlas-pack-no-password = A TAR.ZST file cannot have a password
atlas-pack-throw = Move the originals to the Trash after
atlas-pack-go = Compress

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
atlas-keys-to-name = Go to a name
atlas-keys-letter = a letter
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
atlas-work-counts = { $of ->
    [one] { $done } of { $of } item
   *[other] { $done } of { $of } items
}
atlas-work-counts-bytes = { $of ->
    [one] { $bytes } of { $all }
   *[other] { $done } of { $of } items, { $bytes } of { $all }
}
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
    [pass] can go through all of them, and not see what is there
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
    [pass] can go through { $what ->
        [many] them, and not see what is there.
       *[file] it, and not see what is there.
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
    [pass] Others can go through { $what ->
        [many] them, and not see what is there.
       *[file] it, and not see what is there.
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
properties-page-earlier = Previous versions

atlas-properties-put-version-back = Put this one back
atlas-properties-preview-version = Preview
atlas-properties-copy-version = Copy to…
atlas-properties-take-back = Undo
atlas-properties-storage-settings = Open the settings
atlas-properties-is-that-version = This is the file as it is now
atlas-properties-no-versions = The earlier versions cannot be read
atlas-properties-versions-undo = What is there now goes to the Trash, so this can be undone.
properties-level-change = Can change
properties-level-look = Can look
properties-level-pass = Can go through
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

## Files that are opened

# Where a file came from and when.
atlas-came-host = { $host } on { $day }
atlas-came-app = the app { $app } on { $day }
atlas-came-network = the network on { $day }
# What a file is that does something itself.
atlas-first-is = { $kind }, { $size }.
atlas-first-came = { $is } It came from { $from }.
atlas-not-read = “{ $name }” could not be read: { $why }.
atlas-not-opened = { $count ->
    [one] { $count } file was not opened. Open it by itself to see why.
   *[other] { $count } files were not opened. Open one by itself to see why.
}
atlas-no-text-app = No app here shows text.
atlas-address-copied = The address was copied

# The sheet with every app.
atlas-with-title = { $count ->
    [one] Open “{ $name }” with
   *[other] Open { $count } files with
}
atlas-with-find = Find an app
atlas-with-apps = Apps
atlas-with-none = No app has that name
atlas-with-made = Made for this kind of file
atlas-with-others = Other apps
atlas-with-now = Opens these files now
atlas-with-own-now = Comes with this computer. Opens these files now
atlas-with-changes = Opens and changes these files
atlas-with-shows = Shows these files
atlas-with-may-not = May not understand this file
atlas-with-always = Always open .{ $ending } files with it
atlas-with-always-kind = Always open files of this kind with it
atlas-with-not-made = Only an app that is made for these files can always open them.
atlas-with-developed = An app that you are developing opens a kind of files by itself only once it is installed.
atlas-with-choose = Choose an app first.
atlas-with-open = Open
atlas-with-not-kept = The app does not open these files by itself yet: { $why }.

# The sheet that installs an app from its file.
atlas-install-looks = Looking at “{ $name }”…
atlas-install-looks-still = It is still being looked at.
atlas-install-name = { $name } { $version }
atlas-install-from = { $from } · { $size }
atlas-install-from-catalog = From { $publisher }, as the catalog { $catalog } says
atlas-install-from-own = Made by you, with your own key
atlas-install-from-known = From { $publisher }, whose key you know since { $day }
atlas-install-from-known-key = From { $publisher }, whose key you know
atlas-install-from-new = It says that it is from { $publisher }. Nobody here has seen its key before
atlas-install-from-other = From { $publisher }, with another key than the last version’s
atlas-install-update = Version { $now } is installed now, and this one takes its place.
atlas-install-may = It may
atlas-install-may-keep = Keep its own settings and data
atlas-install-may-not-see = Not see your files, unless you hand it one
# What an app adds to the system, each a line under "It may".
atlas-install-adds-line = Put “{ $name }” in the menu of files
atlas-install-adds-links = Open links of these kinds
atlas-install-adds-start = Start when you sign in, once you allow it
atlas-install-adds-search = Answer in the search after the word “{ $word }”
atlas-install-adds-keys = Have { $keys } work everywhere, once you allow it
atlas-install-adds-notices = Send notifications of kinds that you can turn off
atlas-install-adds-settings = Have pages in Settings
atlas-install-whose = Who can use it
install-for-me = For me
install-for-everyone = For everyone on this computer
atlas-install-everyone-alone = It runs services, so it is installed for everyone on this computer.
atlas-install-trash = Move the file to the Trash after
atlas-install-go = Install
atlas-install-installs = Installing it…
atlas-install-under-way = It is being installed.
atlas-install-done = { $name } was installed
atlas-install-refused = This app cannot be installed
atlas-install-refused-changed = What is inside is not what its maker signed. It was damaged on the way, or changed by someone.
atlas-install-failed = { $name } was not installed
atlas-install-throw = Move it to the Trash
atlas-install-not-read = The file could not be read: { $why }.

# The chooser, over the window of a program that asks for a file.
atlas-chooser-one = Choose a file
atlas-chooser-many = Choose files
atlas-chooser-folder = Choose a folder
atlas-chooser-save = Save as
atlas-chooser-choose = Choose
atlas-chooser-this-folder = Choose this folder
atlas-chooser-save-here = Save
atlas-chooser-show = Show
atlas-chooser-name = Name
atlas-chooser-kind = Kind
atlas-chooser-together = All supported files
atlas-chooser-all = All files
atlas-chooser-kind-endings = { $name } ({ $endings })
# { $when } is a day or an hour: “today, 8:02 AM”, “October 19”.
atlas-chooser-replace = Replace { $name }? It is from { $when }, { $size }.
atlas-chooser-replace-size = Replace { $name }? It has { $size }.
atlas-chooser-replace-it = Replace
atlas-chooser-keep-both = Keep both
atlas-chooser-back = Another name
# What a program gets that sees nothing else.
atlas-chooser-gets-choice = { $app } gets what you choose and nothing else.
atlas-chooser-gets-one = { $class ->
    [picture] { $app } gets this one picture and nothing else.
    [song] { $app } gets this one song and nothing else.
    [video] { $app } gets this one video and nothing else.
   *[file] { $app } gets this one file and nothing else.
}
atlas-chooser-gets-many = { $count ->
    [one] { $app } gets this one file and nothing else.
   *[other] { $app } gets these { $count } files and nothing else.
}
atlas-chooser-gets-with = { $count ->
    [one] { $app } gets this file, and “{ $name }”, which belongs to it.
   *[other] { $app } gets these { $count } files, and “{ $name }”, which belongs to them.
}
atlas-chooser-gets-with-more = { $count ->
    [one] { $app } gets this file, and { $more } more that belong to it.
   *[other] { $app } gets these { $count } files, and { $more } more that belong to them.
}
atlas-chooser-gets-its-folder = { $count ->
    [one] { $app } gets this file with everything in the folder “{ $folder }”.
   *[other] { $app } gets these { $count } files with everything in the folder “{ $folder }”.
}
atlas-chooser-gets-folder = { $app } will be able to change everything inside “{ $folder }”.
atlas-chooser-reads-folder = { $app } will be able to read everything inside “{ $folder }”, and change nothing.
# Two more lines below the one before, where the program works in the folder at
# its own place. The first is for a person who never used Git too.
atlas-chooser-runs-later = What it changes there can run on your computer later: when you build or start something in this folder, or use Git there.
atlas-chooser-keeps = It keeps this folder until you take it back in Settings.
# What a screen reader calls these lines and the buttons under them.
atlas-chooser-means = What your choice means
# The choice was made, and the folder is looked through for files that no
# program may have. It can take half a minute.
atlas-chooser-looks-through = Looking through the folder…
# Why the button that takes the choice does nothing.
atlas-chooser-nothing = Nothing is chosen yet.
atlas-chooser-files-alone = Choose files alone, without folders.
atlas-chooser-no-folder = Go to a folder first.
atlas-chooser-not-here = You may not save in “{ $folder }”.
atlas-chooser-on-its-way = Your choice is on its way.
atlas-chooser-link = “{ $name }” is a link that leads nowhere. Give the file another name.
atlas-chooser-trouble = That could not be looked at: { $why }.
# Said at the pointer, over a chooser, of files that another program drags:
# it goes to the folder that they are in.
atlas-chooser-goes-to = Go to it

## Looking for files

# In the field over a window.
atlas-search-hint = Search { $place }
atlas-search-hint-everywhere = Search this computer
atlas-search-hint-trash = Search the Trash
atlas-search-hint-earlier = Search this day
atlas-search-field = Search
# The buttons under it, for what the files are to be like.
atlas-search-kind = Kind
atlas-search-changed = Changed
atlas-search-size = Size
atlas-search-inside = Inside files
atlas-search-keep = Keep it
# What there is to say under what was found, and what can be done about it.
atlas-search-stop = Stop
atlas-search-left-out = Left out: { $these }.
atlas-search-left-and = { $these }, { $next }
atlas-search-hidden = hidden files
atlas-search-there-too = Look there too
atlas-search-read = Look inside files too
atlas-search-empty = Type what you are looking for
atlas-search-empty-how = A name, words from inside a file, or both. kind:picture and changed:week work here, too.
atlas-search-begins = Looking…
atlas-search-nothing = Nothing found
atlas-search-nothing-how = Fewer words, or only their beginnings, find more.
atlas-search-everywhere = Look everywhere
atlas-search-earlier = Look in earlier versions
# The sheets for a search that is kept.
atlas-keep-search = Keep this search
atlas-keep-search-where = It stands under Favorites and looks anew each time. One with the same name makes way for it.
atlas-name-search = Rename the search

atlas-preview = Preview
atlas-preview-choose = Choose a file to see what is in it
atlas-preview-file = File
atlas-preview-open-with = Open with
atlas-preview-place = { $at } of { $of }
atlas-preview-closes = { $place } · Space closes
atlas-preview-close = Close the preview
atlas-preview-next = Next
atlas-preview-before = Previous
atlas-preview-first = This is the first one
atlas-preview-last = This is the last one
atlas-preview-larger = Zoom in
atlas-preview-smaller = Zoom out
atlas-preview-full = Actual size
atlas-preview-whole = Fit to the window
atlas-preview-turn-right = Turn to the right
atlas-preview-turn-left = Turn to the left
atlas-preview-copy-picture = Copy the picture
atlas-preview-copied = The picture is copied
atlas-preview-find = Find
atlas-preview-find-field = Find in this text
atlas-preview-find-next = Next place
atlas-preview-find-before = Previous place
atlas-preview-find-none = Not found
atlas-preview-text-more = The file goes on: open it to read the rest.
atlas-preview-holds-more = { $count ->
    [one] One more is not listed.
   *[other] { $count } more are not listed.
}
atlas-preview-sum = { $size }, { $count ->
    [one] 1 item
   *[other] { $count } items
}
atlas-preview-sum-so-far = { $size }, { $count ->
    [one] 1 item
   *[other] { $count } items
} so far
atlas-preview-newest = Newest: { $name }, { $day }
atlas-preview-newest-today = Newest: { $name }, today
atlas-preview-newest-yesterday = Newest: { $name }, yesterday
atlas-preview-packed = { $count ->
    [one] 1 thing
   *[other] { $count } things
}, { $size }, { $all } unpacked
atlas-preview-packed-more = More than { $count } things, { $size }
atlas-preview-earlier = Put it back or copy it first to open it
atlas-preview-trash = Put it back first, then it can be opened
atlas-preview-no-app = No app here opens this by itself. Choose one with “Open with”
atlas-preview-unknown = No preview for this kind
atlas-preview-program = This is a program
atlas-preview-damaged = This file is damaged
atlas-preview-locked = This file is locked with a password
atlas-preview-too-large = This file is too large for a preview
atlas-preview-unread = This file cannot be read
atlas-preview-not-here = Its preview is not made, as the file is not on this computer
atlas-preview-busy = Too much is going on for a preview now
atlas-papered = This is the wallpaper now

# A folder as it was at a moment. The band over it says { $when }, such as
# "December 20, 2:00 PM", and what can be done there.
atlas-earlier-when = { $when }.
atlas-earlier-may = You can look, search and copy from here.
atlas-earlier-may-not = Nothing here can be changed.
atlas-earlier-back = Back to now
atlas-earlier-moments = Moment
# The end of the line of moments.
atlas-earlier-now = Now
# Beside the name of a file that was deleted or moved since.
atlas-earlier-gone = not there now
atlas-earlier-gone-since = It is not in the folder now
atlas-earlier-cleared = This copy is no longer kept
atlas-earlier-cleared-why = The oldest copies go when new ones are made.
atlas-earlier-unread = The earlier versions cannot be read: { $why }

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
atlas-photos-no-more-found = No other new photos were found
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
atlas-photos-not-read = { $count ->
    [one] { $count } could not be read
   *[other] { $count } could not be read
}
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

# Other computers: the page Network.
atlas-network-cards = Places and computers
atlas-network-places = Places you keep
atlas-network-computers = Computers on this network
atlas-network-line = { $computers ->
    [one] { $computers } computer found
   *[other] { $computers } computers found
}, { $places ->
    [one] { $places } place kept
   *[other] { $places } places kept
}
atlas-network-looks = Looking for computers, { $places ->
    [one] { $places } place kept
   *[other] { $places } places kept
}
atlas-network-nothing = No computers found on this network
atlas-network-nothing-how = Connect to one by its name.
atlas-network-stands = { $place }, { $stands }
atlas-network-connect = Connect to a computer…
atlas-network-offline = This computer is not on a network
atlas-network-offline-how = Your places are here again once it is.
atlas-network-off = You cannot connect to other computers
atlas-network-off-how = Whoever manages your account turned this off.
atlas-network-room = { $room }, { $protocol }
atlas-place-not-kept = { $place } is not kept: { $why }
atlas-place-not-left = { $place } is still connected: { $why }
atlas-place-not-forgotten = { $place } is still kept: { $why }
atlas-name-place = Name for this place
atlas-name-place-here = Only you see it. The folder on the other computer keeps its name.
atlas-place-asks = { $computer } asks who you are
atlas-place-away = { $computer } is not reachable now
atlas-place-away-why = It may be asleep, off, or on another network. Your place stays where it is.
atlas-place-gone = You are not connected to { $place }

# The sheet that connects to another computer.
atlas-connect-title = Connect to another computer
atlas-connect-address = Address
atlas-connect-keep = Keep it in the sidebar
atlas-connect-keep-which = Type which folder of the computer to keep
atlas-connect-go = Connect
atlas-connect-waits = Connecting to { $computer }…
atlas-connect-waits-already = It is being connected to
atlas-connect-failed = { $computer } could not be connected to
atlas-connect-again = Try again
atlas-connect-who = { $computer } asks who you are
atlas-connect-name = Name
atlas-connect-no-name = Type your name there
atlas-connect-password = Password
atlas-connect-wrong = The name or the password is not right
atlas-connect-remember = Keep it in my keyring
atlas-connect-sign-in = Sign in
atlas-connect-guest = Connect as a guest
atlas-connect-guest-open = As a guest, others on the network can read and change what you send.
atlas-connect-sealed = Your SSH key asks for its passphrase
atlas-connect-sealed-which = The key is { $key }.
atlas-connect-passphrase = Passphrase
atlas-connect-wrong-passphrase = This passphrase does not open the key
atlas-connect-new = You have not met { $computer } before
atlas-connect-another = { $computer } shows a key you do not know
atlas-connect-another-why = You know it by a key of another kind, which cannot be checked here. If nobody told you of a new one, somebody else may be answering.
atlas-connect-compare = This is its { $kind } key. Compare it with the one shown on { $computer } itself.
atlas-connect-same = It is the same, connect
atlas-connect-not-same = Do not connect

# The sheet that shares a folder.
atlas-share-level = { "" }
atlas-share-title = Share “{ $folder }”
atlas-share-people = With people of this computer
atlas-share-person = Can open it from Shared with me
atlas-share-group = { $count ->
    [1] 1 person
   *[other] { $count } people
}
atlas-share-take-away = Take away
atlas-share-add = Add a person or group…
atlas-share-alone = Nobody else has an account on this computer
atlas-share-managed = Whoever manages your account turned this off
atlas-share-not-yours = This folder belongs to { $owner }. Only they can share it with people of this computer.
atlas-share-closed = { $count ->
    [1] It is in the folder { $folders }, which is closed to { atlas-share-to-whom }.
   *[other] It is in the folders { $folders }, which are closed to { atlas-share-to-whom }.
}
atlas-share-to-whom = { $whom ->
    [all] them
   *[some] some of them
}
atlas-share-through = Let them through, with no sight of what else is there
atlas-share-shut = { $count ->
    [1] It is in the folder { $folders }, which is closed to { atlas-share-to-whom } and is not yours to open.
   *[other] It is in the folders { $folders }, which are closed to { atlas-share-to-whom } and are not yours to open.
}
atlas-share-network = With computers on this network
atlas-share-on = On
atlas-share-name = Its name there
atlas-share-name-unfit = A name there has 1 to 80 characters, and none of \ / : * ? " < > | [ ] ; = + ,
atlas-share-name-taken = Another folder has this name there
atlas-share-who = Who
atlas-share-accounts = People with an account here
atlas-share-accounts-may = They sign in with their sharing password, and can do no more there than here.
atlas-share-password = Set your sharing password…
atlas-share-can = They can
network-level-look = Look
network-level-change = Change
atlas-share-for = For
atlas-share-for-none = It is for one of these at least
atlas-share-smb = Windows and Mac
atlas-share-nfs = Linux and Unix
atlas-share-nfs-trusts = Linux and Unix computers say by themselves who is using them. Share like this only with computers that you trust.
atlas-share-address = Others open it as
atlas-share-copy-it = Copy { $address }
atlas-share-copy = Copy
atlas-share-firewall = The firewall opens for this network only. Another network that you join is let in too if its addresses are the same.
atlas-share-opens-too = { $folders } { $count ->
    [one] is shared already, and opens on this network with it.
   *[other] are shared already, and open on this network with it.
}
atlas-share-not-here = Computers on the network that you are on now cannot open it
atlas-share-here = Open it for them too
atlas-share-administrator = Sharing on the network asks for an administrator.
atlas-share-asks = An administrator is asked now
atlas-share-go = Share
atlas-share-end = Stop sharing
atlas-share-is-so = It is shared like this already
atlas-share-with-nobody = Choose with whom to share it
atlas-share-no-folder = This folder cannot be looked at
atlas-share-done = { $folder } is shared on this network
atlas-share-ended = { $folder } is no longer shared on this network
atlas-network-address = Address
atlas-closed-there = The other computer lets you see that this folder is there, and not what is in it.

# What people of this computer share with each other.
atlas-column-shared-by = Shared by
atlas-line-everyone = Files here are for { $people ->
    [one] you alone, as nobody else has an account on this computer
   *[other] all { $people } people of this computer
}
atlas-shared-empty = Nobody shares a folder with you
atlas-shared-empty-why = A folder that somebody here shares with you is listed here.

# What AI clients can do with files. A card asks the person: "Helper wants
# Atlas to: Move plan.txt to Letters", or, for a look, "Helper wants to read
# from Atlas: the names in Documents". A card for several files says how many
# there are, with their names in a line of its own beneath.
files-show = Show
    .card = Show { $file }
files-open = Open
    .card = Open { $file }
files-new-folder = New folder
    .card = Make the folder { $name } in { $folder }
files-rename = Rename
    .card = Rename { $file } to { $name }
files-copy = Copy
    .card = { $files-count ->
        [one] Copy { $files } to { $folder }
       *[other] Copy { $files-count } items to { $folder }
    }
    .arg-files = Items
files-move = Move
    .card = { $files-count ->
        [one] Move { $files } to { $folder }
       *[other] Move { $files-count } items to { $folder }
    }
    .arg-files = Items
files-trash = Move to the Trash
    .card = { $files-count ->
        [one] Put { $files } in the Trash
       *[other] Put { $files-count } items in the Trash
    }
    .arg-files = Items
files-put-back = Put back
    .card = { $files-count ->
        [one] Put { $files } back where it was
       *[other] Put { $files-count } items back where they were
    }
    .arg-files = Items
files-compress = Compress
    .card = { $files-count ->
        [one] Pack { $files } into the ZIP file { $name }
       *[other] Pack { $files-count } items into the ZIP file { $name }
    }
    .arg-files = Items
files-query-places = Read where your folders are
    .card = where your folders are
files-query-drives = Read which drives there are
    .card = which drives there are
files-query-at = Look for a file at a path
    .card = what is at { $path }
files-query-list = Read the names in a folder
    .card = { $from ->
        [none] the names in { $folder }
       *[other] the names in { $folder }, from number { $from } on
    }
files-query-details = Read the details of a file
    .card = the details of { $file }
files-query-search = Search for files and read the lines found
    .card = { $folder ->
        [none] the files that { $words } finds, and the lines with it
       *[other] the files in { $folder } that { $words } finds, and the lines with it
    }
files-query-trashed = Read what is in the Trash
    .card = what is in the Trash

# The folders on such a card.
atlas-client-card-from = From
atlas-client-card-to = To
# On the card for work on a folder.
atlas-client-card-hidden = Hidden files in them
atlas-client-card-goes-too = Go too
# In place of the names of folders for which a card has no room.
atlas-client-card-more-folders =
    { $more ->
        [one] { $more } more folder
       *[other] { $more } more folders
    }
# Before the name of the app that opens a file.
atlas-client-card-opens-with = Opens with
# Before what the person should think of first.
atlas-client-card-know = To know
atlas-client-card-served = Other computers on your network can see what is in { $folder }
# In Undo and in the list of work, for one that gave no name.
atlas-client-nameless = AI client

# What a client hears.
atlas-client-hidden = This is hidden, and Atlas shows AI clients nothing that is hidden.
atlas-client-far = This is on another computer or a phone. Atlas lets AI clients use the files of this computer alone.
atlas-client-outside = This is not among the person's own files, in the folder For everyone or on a drive. Atlas lets AI clients use those alone.
atlas-client-elsewhere = The folder that it was in is a link to another by now. The person can put it back in Atlas.
atlas-client-link = This is a link. Its details say where it leads, if AI clients reach that place: ask for the file at that path, and use its number.
atlas-client-home = This is the whole home of the person, with all that is hidden in it. Ask for folders in it.
atlas-client-in-another = One of these is in another of them. Ask for the folder alone, or for what is in it.
atlas-client-no-number = No file has this number. The numbers are those that the lists and searches gave. Ask again for the folder that it is in.
atlas-client-changed = This file is no longer there, or another one has its place. List the folder again.
atlas-client-in-trash = This is in the Trash. Put it back first.
atlas-client-not-in-trash = This is not in the Trash.
atlas-client-there = It is in that folder already.
atlas-client-dot = A name cannot begin with a dot: the file would be hidden.
atlas-client-hides = That folder hides this name: the person would not see the file.
atlas-client-no-files = Say which files.
atlas-client-too-many = This is more than { $most } files. Ask for fewer at a time.
atlas-client-busy = Atlas has as much work for AI clients as it does at once. Wait until some of it is done.
atlas-client-looks = Atlas looks at as many files for AI clients as it does at once. Wait for an answer first.
atlas-client-windows = There are { $most } windows of Atlas in which AI clients showed the person something. Wait until they close one.
atlas-client-administrator = This needs an administrator. The person can do it in Atlas.
atlas-client-fails = It could not be done.
# { $why } is why a file was left out that is in the folder that is named.
atlas-client-left-in = Something in it: { $why }
atlas-client-handed = The app that asks has files there. Only the person gives an app its files: they can do this in Atlas.
atlas-client-asks = With this, the app that asks would get this file. Only the person gives an app its files: they can open it in Atlas.
atlas-client-other-app = The app that opens this file is another than the card said, by what is in it. Ask again: the card will name that app.
atlas-client-stopped = The person stopped it.
atlas-client-acts = This is a program, a script or an app to install, which Atlas starts for the person alone.
atlas-client-no-folder = This is not a folder.
atlas-client-no-app = No app opens files of this kind.
atlas-client-folder = This is a folder. Show it, or list what is in it.
atlas-client-no-search = The search does not answer. Try again in a moment, or list the folder.
atlas-client-progress = { $done } of { $of } done
atlas-client-queued = It waits for other work to be done
atlas-client-waits = It waits for the person, who sees why in the window with the work
