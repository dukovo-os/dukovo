# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# DukUI's own messages. Every ID begins with `dukui-`, a prefix that no app
# or library may use (dukui-reserved(7)).

dukui-no-answer = No answer came.
dukui-task-stopped = The task was stopped.
dukui-refused-not-scriptable = This command is not open to scripts or clients.
dukui-refused-undeclared = This chain did not declare { $identifier }, which a command in it uses.
dukui-refused-marked = The person did not allow { $identifier } for this chain.
dukui-refused-unknown = No one can say for whom { $identifier } is used here.
dukui-refused-out-of-range = The value is outside the range this accepts.

# The standard commands' labels (section 9.6), which an app's standard command takes.

dukui-standard-app-quit = Quit
dukui-standard-app-new-window = New Window
dukui-standard-app-close = Close
dukui-standard-app-preferences = Preferences
dukui-standard-app-about = About
dukui-standard-app-help = Help
dukui-standard-app-show-shortcuts = Show Keyboard Shortcuts
dukui-standard-app-restart = Restart
dukui-standard-file-new = New
dukui-standard-file-open = Open
dukui-standard-file-open-recent = Open Recent
dukui-standard-file-save = Save
dukui-standard-file-save-as = Save As
dukui-standard-file-move-to = Move To
dukui-standard-file-revert = Revert
dukui-standard-file-import = Import
dukui-standard-file-export = Export
dukui-standard-file-print = Print
dukui-standard-file-share = Share
dukui-standard-edit-undo = Undo
dukui-standard-edit-redo = Redo
dukui-standard-edit-cut = Cut
dukui-standard-edit-copy = Copy
dukui-standard-edit-paste = Paste
dukui-standard-edit-paste-as-text = Paste as Text
dukui-standard-edit-delete = Delete
dukui-standard-edit-duplicate = Duplicate
dukui-standard-edit-select-all = Select All
dukui-standard-edit-select-none = Select None
dukui-standard-edit-find = Find
dukui-standard-edit-find-next = Find Next
dukui-standard-edit-find-previous = Find Previous
dukui-standard-edit-replace = Replace
dukui-standard-edit-rename = Rename
dukui-standard-edit-emoji-and-symbols = Emoji & Symbols
dukui-standard-view-zoom-in = Zoom In
dukui-standard-view-zoom-out = Zoom Out
dukui-standard-view-zoom-reset = Actual Size
dukui-standard-view-refresh = Refresh
dukui-standard-view-stop-loading = Stop Loading
dukui-standard-view-full-screen = Full Screen
dukui-standard-view-picture-in-picture = Picture in Picture
dukui-standard-view-toggle-sidebar = Toggle Sidebar
dukui-standard-navigate-back = Back
dukui-standard-navigate-forward = Forward
dukui-standard-navigate-up = Up
dukui-standard-navigate-home = Home
dukui-standard-object-properties = Properties
dukui-standard-window-minimize = Minimize
dukui-standard-window-maximize = Maximize
dukui-standard-window-close-all = Close All
dukui-standard-window-new-tab = New Tab
dukui-standard-window-show-next-tab = Show Next Tab
dukui-standard-window-show-previous-tab = Show Previous Tab
dukui-standard-window-move-tab-to-new-window = Move Tab to New Window
dukui-standard-window-merge-all-windows = Merge All Windows
dukui-standard-format-bold = Bold
dukui-standard-format-italic = Italic
dukui-standard-format-underline = Underline
dukui-standard-format-strikethrough = Strikethrough
dukui-standard-format-code = Code
dukui-standard-format-link = Link
dukui-standard-format-text-color = Text Color
dukui-standard-format-style = Style
dukui-standard-format-heading = Heading
dukui-standard-format-list = List
dukui-standard-format-quote = Quote
dukui-standard-format-code-block = Code Block
dukui-standard-format-indent = Indent
dukui-standard-format-outdent = Outdent
dukui-standard-format-clear-formatting = Clear Formatting
dukui-standard-code-go-to-line = Go to Line
dukui-standard-code-go-to-definition = Go to Definition
dukui-standard-code-show-completions = Show Completions
dukui-standard-code-toggle-comment = Toggle Comment
dukui-standard-code-fold = Fold
dukui-standard-code-unfold = Unfold
dukui-standard-code-fold-all = Fold All
dukui-standard-code-unfold-all = Unfold All
dukui-standard-code-add-cursor-above = Add Cursor Above
dukui-standard-code-add-cursor-below = Add Cursor Below
dukui-standard-code-add-next-match = Add Next Match
dukui-standard-media-play = Play
dukui-standard-media-pause = Pause
dukui-standard-media-play-pause = Play/Pause
dukui-standard-media-stop = Stop
dukui-standard-media-next = Next
dukui-standard-media-previous = Previous
dukui-standard-media-seek = Seek
dukui-standard-media-skip-forward = Skip Forward
dukui-standard-media-skip-back = Skip Back
dukui-standard-media-set-volume = Set Volume
dukui-standard-media-set-rate = Set Speed
dukui-standard-media-set-muted = Mute
dukui-standard-media-set-loop = Loop
dukui-standard-media-set-shuffle = Shuffle
dukui-standard-media-set-shuffle-order = Set Shuffle Order
dukui-standard-media-set-pause-at-end = Pause at End
dukui-standard-media-set-captions = Captions
dukui-standard-media-set-audio-track = Audio Track
dukui-standard-media-set-queue = Set Queue
dukui-standard-media-insert-in-queue = Add to Queue
dukui-standard-media-move-in-queue = Move in Queue
dukui-standard-media-remove-from-queue = Remove from Queue
dukui-standard-media-play-item = Play Item
dukui-standard-media-set-effect = Set Effect
dukui-standard-media-choose-output = Choose Output

# The command palette (section 20.5).

dukui-palette-title = Command Palette
dukui-palette-search = Search commands
dukui-palette-placeholder = Type a command
dukui-palette-none = No command matches.
dukui-palette-unavailable = This command cannot run right now.

# The window that lists every shortcut (section 9.6).

dukui-shortcuts-title = Keyboard Shortcuts
dukui-shortcuts-search = Search shortcuts
dukui-shortcuts-placeholder = Type to search the shortcuts
dukui-shortcuts-none = No shortcut matches.
dukui-shortcuts-gamepad = Controller: { $buttons }
dukui-shortcuts-group-app = App
dukui-shortcuts-group-file = File
dukui-shortcuts-group-edit = Edit
dukui-shortcuts-group-view = View
dukui-shortcuts-group-navigate = Navigate
dukui-shortcuts-group-object = Object
dukui-shortcuts-group-window = Window
dukui-shortcuts-group-format = Format
dukui-shortcuts-group-code = Code
dukui-shortcuts-group-media = Media
# The clipboard (section 16.5).
dukui-clipboard-nothing-to-paste = There is nothing on the clipboard that can be pasted here.
# Undo and redo (section 9.10).
dukui-undo-nothing-to-undo = There is nothing to undo.
dukui-undo-nothing-to-redo = There is nothing to redo.
dukui-undo-named = Undo { $step }
dukui-redo-named = Redo { $step }
dukui-undo-gone = { $step } can no longer be undone: { $reason }

# Numbers, dates, lists and sizes (section 14.3). A language's translation
# changes the words around a value; ICU4X gives the value its form.
dukui-format-number = { NUMBER($value) }
dukui-format-percent = { NUMBER($value, style: "percent") }
dukui-format-size-byte = { $value ->
    [one] { NUMBER($value) } byte
   *[other] { NUMBER($value) } bytes
}
dukui-format-size-kilobyte = { NUMBER($value, maximumFractionDigits: 1) } kB
dukui-format-size-megabyte = { NUMBER($value, maximumFractionDigits: 1) } MB
dukui-format-size-gigabyte = { NUMBER($value, maximumFractionDigits: 1) } GB
dukui-format-size-terabyte = { NUMBER($value, maximumFractionDigits: 1) } TB
dukui-format-size-petabyte = { NUMBER($value, maximumFractionDigits: 1) } PB
dukui-format-date-short = { DATETIME($when, dateStyle: "short", timeZone: "UTC") }
dukui-format-date-medium = { DATETIME($when, dateStyle: "medium", timeZone: "UTC") }
dukui-format-date-long = { DATETIME($when, dateStyle: "long", timeZone: "UTC") }
dukui-format-date-full = { DATETIME($when, dateStyle: "full", timeZone: "UTC") }
dukui-format-time = { DATETIME($when, timeStyle: "short", timeZone: "UTC") }
dukui-format-weekday-short = { DATETIME($when, weekday: "short", timeZone: "UTC") }
dukui-format-weekday-long = { DATETIME($when, weekday: "long", timeZone: "UTC") }
dukui-format-month-year = { DATETIME($when, year: "numeric", month: "long", timeZone: "UTC") }
dukui-format-list = { LIST($items) }

# How long ago or from now an instant is (section 14.3).
dukui-format-relative-now = now
dukui-format-relative-minutes-ago = { $count ->
    [one] { $count } minute ago
   *[other] { $count } minutes ago
}
dukui-format-relative-minutes-in = { $count ->
    [one] in { $count } minute
   *[other] in { $count } minutes
}
dukui-format-relative-hours-ago = { $count ->
    [one] { $count } hour ago
   *[other] { $count } hours ago
}
dukui-format-relative-hours-in = { $count ->
    [one] in { $count } hour
   *[other] in { $count } hours
}
dukui-format-relative-days-ago = { $count ->
    [one] { $count } day ago
   *[other] { $count } days ago
}
dukui-format-relative-days-in = { $count ->
    [one] in { $count } day
   *[other] in { $count } days
}
dukui-format-relative-weeks-ago = { $count ->
    [one] { $count } week ago
   *[other] { $count } weeks ago
}
dukui-format-relative-weeks-in = { $count ->
    [one] in { $count } week
   *[other] in { $count } weeks
}
dukui-format-relative-months-ago = { $count ->
    [one] { $count } month ago
   *[other] { $count } months ago
}
dukui-format-relative-months-in = { $count ->
    [one] in { $count } month
   *[other] in { $count } months
}
dukui-format-relative-years-ago = { $count ->
    [one] { $count } year ago
   *[other] { $count } years ago
}
dukui-format-relative-years-in = { $count ->
    [one] in { $count } year
   *[other] in { $count } years
}

# Number fields (section 14.6).
dukui-number-not-a-number = Enter a number.
# A bound shows every digit it has, not the three NUMBER keeps by default.
dukui-number-range = Enter a number from { NUMBER($min, maximumFractionDigits: 20) } to { NUMBER($max, maximumFractionDigits: 20) }.
dukui-number-percent-range = Enter a percentage from { NUMBER($min, style: "percent", maximumFractionDigits: 18) } to { NUMBER($max, style: "percent", maximumFractionDigits: 18) }.

# Saving a document in an encoding that cannot spell all of its text (section 14.6).
dukui-document-unencodable = { $encoding } cannot spell the character { $character } on line { $line }.

# Choices and the combo box's list (section 12).
dukui-choice-none = No choices
dukui-choice-count = { $count ->
    [one] { $count } choice
   *[other] { $count } choices
}

# The list of suggestions under a search field, a combo field or a token
# field (section 12).
dukui-suggestions-count = { $count ->
    [one] { $count } suggestion
   *[other] { $count } suggestions
}

# What the screen reader hears of a calendar's day besides its date
# (section 12).
dukui-calendar-today = Today
dukui-calendar-marked = Has entries

# The token field (section 12).
dukui-token-added = Added { $name }
dukui-tokens-added = { $count ->
    [one] Added { $count } item
   *[other] Added { $count } items
}
dukui-token-already = { $name } is already in the field
dukui-token-removed = Removed { $name }
dukui-token-most = This field holds at most { $count } items.

# The emoji and symbols picker (section 14.6).
dukui-emoji-title = Emoji & Symbols
dukui-emoji-search = Search emoji and symbols
dukui-emoji-placeholder = Search by name
dukui-emoji-none = No emoji or symbol matches.
dukui-emoji-recent = Recent
dukui-emoji-tones = Skin tone
dukui-emoji-toned = { $name }: { $tone }
dukui-emoji-tone-plain = default skin tone
dukui-emoji-tone-light = light skin tone
dukui-emoji-tone-medium-light = medium-light skin tone
dukui-emoji-tone-medium = medium skin tone
dukui-emoji-tone-medium-dark = medium-dark skin tone
dukui-emoji-tone-dark = dark skin tone
dukui-emoji-group-smileys = Smileys & Emotion
dukui-emoji-group-people = People & Body
dukui-emoji-group-animals = Animals & Nature
dukui-emoji-group-food = Food & Drink
dukui-emoji-group-travel = Travel & Places
dukui-emoji-group-activities = Activities
dukui-emoji-group-objects = Objects
dukui-emoji-group-symbols = Symbols
dukui-emoji-group-flags = Flags
dukui-emoji-group-arrows = Arrows
dukui-emoji-group-math = Math
dukui-emoji-group-currency = Currency
dukui-emoji-group-punctuation = Punctuation
dukui-emoji-group-letters = Letters with Marks

# The steps a text control's edits make, which Undo and Redo name by
# the kind of edit that began them (section 9.10).
dukui-undo-edit-typing = Typing
dukui-undo-edit-delete = Delete
dukui-undo-edit-paste = Paste
dukui-undo-edit-cut = Cut
dukui-undo-edit-drop = Drop
dukui-undo-edit-formatting = Formatting
dukui-undo-edit-replace = Replace
dukui-undo-edit-completion = Completion
dukui-undo-edit-check = Check
dukui-undo-edit-input = Input

# The text fields (section 10.2): what a field says when it holds back
# what a person did, and why a command on its text is unavailable.
dukui-field-length-limit =
    { $count ->
        [one] No more than { NUMBER($count) } character
       *[other] No more than { NUMBER($count) } characters
    }
dukui-field-paste-cut = Only the first part was pasted
dukui-field-copied = Copied
dukui-field-nothing-selected = Nothing is selected.
dukui-field-secret-not-copied = A password is never copied.
dukui-field-read-only = This text is read-only.
dukui-field-caps-lock = Caps Lock is on.
# A count at the end of a row (section 13.1): "Inbox, 3 unread".

dukui-badge-count = { $count }
dukui-badge-unread = { $count } unread

# Lists (section 13.1): a section's header tells the screen reader how many
# items the section holds.

dukui-list-section-items =
    { $count ->
        [one] 1 item
       *[other] { $count } items
    }

# Tables (section 13.2): a column's header tells the screen reader how the
# table is sorted by it, and its place when it is sorted by several keys.

dukui-table-sorted =
    { $direction ->
        [descending] Sorted descending
       *[ascending] Sorted ascending
    }{ $keys ->
        [one] {""}
       *[other] , key { $place } of { $keys }
    }

# Trees (section 13.3): the row under an expanded item whose children are
# not loaded yet, which the screen reader reads, and the one under an
# expanded item with no children.

dukui-tree-loading = Loading
dukui-tree-empty = Empty

# A list's scroll bar marks (section 11.6): the reader's menu of the scroll
# bar counts the marks by kind.

dukui-list-marks-menu = Marks on the scroll bar
dukui-list-marks-errors =
    { $count ->
        [one] 1 error
       *[other] { $count } errors
    }
dukui-list-marks-warnings =
    { $count ->
        [one] 1 warning
       *[other] { $count } warnings
    }
dukui-list-marks-changes =
    { $count ->
        [one] 1 change
       *[other] { $count } changes
    }
dukui-list-marks-matches =
    { $count ->
        [one] 1 match
       *[other] { $count } matches
    }

# A list's index of its sections (section 13.1): the reader hears the
# sections as a list of links.

dukui-list-index = Sections

# Dialogs and the undo bar (sections 20.3 and 17.4): DukUI's own Cancel,
# the task dialog's details, and the bar at a window's foot.

dukui-dialog-cancel = Cancel
dukui-dialog-show-details = Show details
dukui-dialog-hide-details = Hide details
dukui-bar-undo = Undo

# What DukUI tells the person of the app itself (section 21.1), in a bar at
# a window's foot: that writing its files fails, and that a damaged file was
# renamed.

dukui-notice-not-saved = Your changes are not being saved. { $reason }
dukui-notice-try-again = Try Again
dukui-notice-set-aside = A settings file was damaged, so its settings are back to the defaults. The damaged file was kept as { $file }.
dukui-notice-seen = OK
dukui-notice-not-restored = Your windows from last time were not opened, because the app quit while it was opening them.
dukui-notice-restore = Restore Windows

## Links

# { $site } is the host of a web address, such as "example.org".
dukui-link-no-app = No app on this computer opens links to { $site }.
dukui-notice-not-now = Not Now
dukui-notice-updated = { $app } was updated. Restart to use the new version.
dukui-notice-restart = Restart
dukui-notice-close = Close
dukui-quit-saving = { $app } is saving { $what }.
dukui-quit-settings = its settings
dukui-quit-keep-waiting = Keep Waiting
dukui-quit-stop = Stop

## Notifications

# The last line of a notification that something other than the person
# asked for: { $client } is a client's name, and { $site } the host of a
# web address.
dukui-notification-client = At { $client }'s client's request
dukui-notification-page = At { $site }'s request

## Signing in

dukui-sign-in-canceled = Signing in was canceled.
dukui-sign-in-busy = Another sign-in is open.
dukui-sign-in-no-browser = Signing in needs a web browser, and none is installed yet.

# Menus (section 20.1): the standard menus' titles, the Find submenu, and
# the reason of a standard item that nothing in the window handles.

dukui-menu-file = File
    .access-key = F
dukui-menu-edit = Edit
    .access-key = E
dukui-menu-view = View
    .access-key = V
dukui-menu-format = Format
    .access-key = o
dukui-menu-window = Window
    .access-key = W
dukui-menu-help = Help
    .access-key = H
dukui-menu-find = Find
dukui-menu-unhandled = Nothing here handles this now.
dukui-menu-show-details = Show Details

# Command bars (sections 12 and 20.1): the button that holds the entries
# that do not fit, and the dialog that arranges a bar.

dukui-bar-more = More
dukui-bar-customize = Customize Toolbar
dukui-bar-customize-shown = In the toolbar
dukui-bar-customize-available = Available
dukui-bar-customize-reset = Reset
dukui-bar-customize-done = Done
dukui-bar-customize-unavailable = Nothing to change here.
dukui-bar-customize-add = Add
dukui-bar-customize-add-entry = Add { $entry }
dukui-bar-customize-remove = Remove
dukui-bar-customize-remove-entry = Remove { $entry }
dukui-bar-customize-up = Up
dukui-bar-customize-up-entry = Move { $entry } up
dukui-bar-customize-down = Down
dukui-bar-customize-down-entry = Move { $entry } down

# Breadcrumbs (section 12): the name of the region the screen reader moves
# to, and of the button that holds the folded part of a path.

dukui-breadcrumb = Path
dukui-breadcrumb-folded = Earlier places

# Page stacks and splits (sections 11.5, 11.7 and 11.9): the Back button that
# names the page below, why Back or Forward cannot run at a stack's ends, a
# split's handle, and the page of a pane without a title in a compact room.

dukui-pages-back-to = Back to { $page }
dukui-pages-first = This is the first page.
dukui-pages-last = There is no page to go forward to.
dukui-split-resize = Resize panes
dukui-split-pane = Pane { $number }

# Meters (section 12): what the screen reader says after a meter's value
# outside the middle of its range, and what its color means.

dukui-meter-low = { $value }, low
dukui-meter-high = { $value }, high
dukui-meter-good = Good
dukui-meter-fair = Could be better
dukui-meter-poor = Needs attention

# Avatars (section 12): where a person is, which the screen reader says
# after their name.

dukui-presence-online = Online
dukui-presence-away = Away
dukui-presence-busy = Busy
dukui-presence-offline = Offline

# What the screen reader finds in place of content that is loading
# (`.placeholder_while`, section 12).

dukui-loading = Loading

# Pictures (section 22.5): why one is not shown, and what an animated one says.
dukui-image-missing = The picture was not found.
dukui-image-unreadable = The picture's file could not be read.
dukui-image-invalid = The picture's size or pixels are not valid.
dukui-image-unknown = The file is not a picture in a format this system reads.
dukui-image-extra-codecs = The picture's format needs the extra codecs, which are not installed.
dukui-image-damaged = The picture's file is damaged.
dukui-image-too-large = The picture is larger than pictures may be.
dukui-image-retry = Try Again
dukui-image-play = Play
dukui-image-pause = Pause
dukui-image-playing = Playing
dukui-image-paused = Paused

# Files (section 20.6): why a file call failed.
dukui-file-not-found = The file was not found.
dukui-file-denied = You are not allowed to do that with this file.
dukui-file-exists = Something with that name is already there.
dukui-file-full = The disk is full.
dukui-file-gone = The drive or network folder with the file is no longer there.
dukui-file-too-large = The file is too large.
dukui-file-damaged = The disk could not read the file.
dukui-file-failed = The file could not be used.

# What the reader says of a drag (section 16.4).
dukui-drag-started = { $count ->
    [one] Dragging { $count } item
   *[other] Dragging { $count } items
}
dukui-drag-copied = { $count ->
    [one] Copied { $count } item to { $target }
   *[other] Copied { $count } items to { $target }
}
dukui-drag-moved = { $count ->
    [one] Moved { $count } item to { $target }
   *[other] Moved { $count } items to { $target }
}
dukui-drag-linked = { $count ->
    [one] Linked { $count } item in { $target }
   *[other] Linked { $count } items in { $target }
}
dukui-drag-copied-nameless = { $count ->
    [one] Copied { $count } item
   *[other] Copied { $count } items
}
dukui-drag-moved-nameless = { $count ->
    [one] Moved { $count } item
   *[other] Moved { $count } items
}
dukui-drag-linked-nameless = { $count ->
    [one] Linked { $count } item
   *[other] Linked { $count } items
}
dukui-drag-canceled = Drag canceled
dukui-drag-failed = The dropped items could not be made: { $reason }
dukui-drag-not-made = The dropped items could not be made.
dukui-drag-gone = The place the items were dropped on closed before they arrived.

# The About window (section 9.6).
dukui-about-title = About { $name }
dukui-about-version = Version { $says }
dukui-about-publisher = Published by { $says }
dukui-about-license = License: { $says }
dukui-about-website = Website: { $says }
dukui-about-support = Support: { $says }
dukui-about-system = This app is part of Dukovo.
dukui-about-licenses = Licenses
dukui-about-components = Components
dukui-about-loading = Loading…
dukui-about-none = This app lists no components.
dukui-about-unread = The licenses could not be read: { $reason }
dukui-about-no-text = The app came with no text for this component.

# The file and folder choosers (section 20.6).
dukui-chooser-open-title = Open a file
dukui-chooser-open-many-title = Open files
dukui-chooser-save-title = Save as
dukui-chooser-folder-title = Choose a folder
dukui-chooser-open = Open
dukui-chooser-save = Save
dukui-chooser-choose = Choose
dukui-chooser-go = Go
dukui-chooser-create = Create
dukui-chooser-replace = Replace
dukui-chooser-up = Up
dukui-chooser-new-folder = New Folder
dukui-chooser-home = Home
dukui-chooser-places = Places
dukui-chooser-files = Files
dukui-chooser-kinds = File type
dukui-chooser-name = Name
dukui-chooser-size = Size
dukui-chooser-modified = Modified
dukui-chooser-file-name = File name:
dukui-chooser-folder-name = Folder name:
dukui-chooser-path = Folder:
dukui-chooser-loading = Loading
dukui-chooser-empty = This folder is empty.
dukui-chooser-no-type = No files of this type here.
dukui-chooser-choose-first = Choose a file first.
dukui-chooser-bad-name = A name cannot be empty, “.” or “..”, or hold “/”.
dukui-chooser-exists = “{ $name }” is already here. Replace it?
dukui-chooser-cut = Only the first { $count } entries of this folder are listed.
dukui-chooser-all-kinds = All supported files
dukui-chooser-all-files = All files
dukui-chooser-kind-folder = Folder
dukui-chooser-kind-text = Text
dukui-chooser-kind-markdown = Markdown
dukui-chooser-kind-html = Web pages
dukui-chooser-kind-pdf = PDF documents
dukui-chooser-kind-csv = CSV
dukui-chooser-kind-json = JSON
dukui-chooser-kind-png = PNG pictures
dukui-chooser-kind-jpeg = JPEG pictures
dukui-chooser-kind-image = Pictures
dukui-chooser-kind-video = Videos
dukui-chooser-kind-audio = Audio
dukui-chooser-kind-captions = Captions
