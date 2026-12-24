# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# These messages serve DukUI's sample app, appendix A.1's Notes app,
# in the dukui-notes crate.

note-new = New note
note-delete = Delete
note-set-pinned = Pinned
note-set-title = Title
    .undo = Rename
note-set-text = Text
    .undo = Typing
note-save-again = Save again

note-still-loading = The notes are still loading.
note-nothing-selected = No note is selected.
note-missing = The note is gone.
note-all-saved = Every note is saved.

note-untitled = Untitled
note-pinned = Pinned
note-none = No notes yet
note-no-match = No notes match your search
note-pick-one = Pick a note, or make a new one
note-list-name = Notes
note-section-pinned = Pinned
note-section-rest = Other notes

notes-window-open = Open
notes-window-set-search = Search notes

note-order-changed = Last changed
note-order-title = Title

note-error-disk-full = The disk is full.
note-error-unreadable = Their folder does not open.
note-error-unwritable = The note could not be written.
note-load-error = Your notes could not be read. { $reason }
note-some-unread = { $count ->
        [one] One note could not be read. Its file is still in the notes' folder.
       *[other] { $count } notes could not be read. Their files are still in the notes' folder.
    }
note-save-error = Some notes could not be saved. { $reason }
note-window-title = { $title } - Notes
menu-note = Note
menu-sort-by = Sort By
prefs-title = Notes Preferences
prefs-order = Sort notes by
prefs-show-dates = Show the day each note changed
prefs-preview-lines = Lines of text to show
note-prompt-summarize-note = Summarize the attached note in three sentences, then list anything it asks me to do.
    .description = Summarize a note and the tasks in it
note-query-text = Note text
    .card = Read the text of { $note }
