# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# DukUI's own messages. Every ID begins with `dukui-`, a prefix that no app
# or library may use (dukui-reserved(7)).

dukui-no-answer = No answer came.
dukui-task-stopped = The task was stopped.
dukui-refused-not-scriptable = This command is not open to scripts or clients.
dukui-refused-undeclared = This chain did not declare { $identifier }, which a command in it uses.
dukui-refused-marked = The person did not allow { $identifier } for this chain.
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
