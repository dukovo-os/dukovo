# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The words of the Text editor. What its checks say is in
# text/checks/text-checks.ftl.

text-untitled = Untitled
text-name = Text of { $name }

## The menus

text-menu-file = File
text-menu-edit = Edit
text-menu-view = View
text-menu-window = Window
text-menu-help = Help
text-menu-lines = Lines
text-menu-more = More
text-menu-more-to-read = More to read as
text-menu-save-as = Save as
text-menu-read-again = It looks wrong? Read again as
text-menu-indent-all = Change it in the whole file
text-menu-make-same = Make all the same
text-menu-checked-with = Checked with
# At the end of a menu's line, in gray: what tells this choice from the others.
text-hint-found = found by itself
text-hint-usual = usual
text-hint-guess = best guess
text-hint-lf = Dukovo, Linux, Mac
text-hint-crlf = Windows
text-menu-ends-otherwise =
    { $other ->
        [one] { $other } of { $all } lines ends otherwise
       *[other] { $other } of { $all } lines end otherwise
    }

## What a person can do in a window

text-window-show-in-atlas = Show in Atlas
text-window-open-with = Open with…
text-window-open-anyway = Open anyway
text-window-save-in = Save in this encoding
    .undo = Encoding
text-window-save-in-unicode = Save as UTF-8
text-window-read-end = The end
    .tooltip = The last 20 MB, and what is added
text-window-read-beginning = The beginning
    .tooltip = The first 20 MB
text-window-read-all = All of it
    .tooltip = To be read and changed
text-window-why-secret = Why
text-window-let-clients = Let AI clients use this file
text-window-read-again = Read again in this encoding
text-window-find = Find and replace
text-window-next-in-page = Find the next
text-window-back-in-page = Find the one before
text-window-end-looking = Close
text-window-show-sides = What shows
text-window-show-page = Page
text-window-numbers = Line numbers
text-window-wrap = Wrap lines
text-window-spaces = Show spaces and tabs
text-window-larger = Larger
text-window-smaller = Smaller
text-window-usual-size = Usual size
text-window-only-reading = Only for reading
text-window-be-kind = Kind of file
text-window-find-kind = Find the kind by itself
text-window-follow = Follow
text-window-color-it = Color it
text-window-choose-schema = Choose a schema…
text-window-find-schema = Find the schema by itself
text-window-unchecked = Do not check this file
text-window-copy-address = Copy address
text-window-go-to-letter = Go to it
text-window-show-hidden = Show the first
text-window-take-out-hidden = Take them out
text-window-tidy-in-new-tab = Tidy up in a new tab
text-window-tidy = Tidy up
text-window-one-line = Put on one line
text-window-end-lines = Line endings
text-window-go-to-line = Go to line…
text-window-indent-all-with-tabs = With tabs
    .undo = Indentation
text-window-indent-all-by-two = With 2 spaces
    .undo = Indentation
text-window-indent-all-by-four = With 4 spaces
    .undo = Indentation
text-window-indent = Indentation
text-window-check-now = Check now
text-window-listing = List of what is wrong
text-window-hide-list = Close the list

## The kinds

kind-text = Plain text
kind-markdown = Markdown
kind-json = JSON
kind-json-comments = JSON with comments
kind-json-lines = JSON Lines
kind-toml = TOML
kind-yaml = YAML
kind-ini = INI
kind-log = Log
kind-shell = Shell script
kind-diff = Patch
kind-html = HTML
kind-css = CSS
kind-python = Python
kind-rust = Rust

## The encodings

text-encoding-utf-8 = UTF-8
text-encoding-utf-8-mark = UTF-8 with a mark
text-encoding-utf-16 = UTF-16
text-encoding-utf-16-big = UTF-16 big-endian
text-encoding-western = Western (Windows-1252)
text-encoding-central-european = Central European (Windows-1250)
text-encoding-japanese = Japanese (Shift JIS)
text-encoding-cyrillic = Cyrillic (Windows-1251)
text-encoding-cyrillic-koi = Cyrillic (KOI8-R)
text-encoding-greek = Greek (Windows-1253)
text-encoding-turkish = Turkish (Windows-1254)
text-encoding-hebrew = Hebrew (Windows-1255)
text-encoding-arabic = Arabic (Windows-1256)
text-encoding-chinese = Chinese (GB18030)
text-encoding-chinese-traditional = Traditional Chinese (Big5)
text-encoding-korean = Korean (EUC-KR)

## The foot

text-stands-well = No mistakes
text-stands-advice = { $count } to look at
text-stands-mistakes =
    { $count ->
        [one] { $count } mistake
       *[other] { $count } mistakes
    }
text-stands-both =
    { $mistakes ->
        [one] { $mistakes } mistake
       *[other] { $mistakes } mistakes
    }, { $others } to look at
text-known-ssh = SSH server
text-saved = Saved
text-saving = Saving…
text-not-saved = Not saved
text-saves-itself = Saves by itself
text-new-file = New file
text-only-reading = Only for reading
text-words =
    { $count ->
        [one] { $count } word
       *[other] { $count } words
    }
text-position = Ln { $line }, Col { $column }
text-selected =
    { $count ->
        [one] { $count } letter selected
       *[other] { $count } letters selected
    }
text-selected-lines = { $count } lines selected
text-kind-of = { $kind }: { $name }
text-following = Following
text-new-lines =
    { $count ->
        [one] { $count } new line
       *[other] { $count } new lines
    }
text-ending-lf = LF
text-ending-crlf = CRLF
text-ending-cr = CR
text-ending-mixed = Mixed endings
ends-feed = LF (Dukovo, Linux, Mac)
ends-both = CRLF (Windows)
text-indent-tabs = Tabs
text-indent-spaces = { $count } spaces
# What shows of a Markdown text: itself, the page that it makes, or both.
sides-text = Text
sides-both = Both
sides-page = Page
level-tabs = Tabs
level-two = 2 spaces
level-four = 4 spaces

## The page of a Markdown text

text-page-name = Page of { $name }
text-page-find = Find in the page
text-page-found = { $at } of { $count }
text-page-not-found = Not found
text-page-not-looked = Nothing is being looked for.
text-page-no-file = There is no file “{ $name }” there.

## The list of what is wrong

text-findings = What is wrong
text-findings-none = Nothing is wrong
text-findings-count = { $count } to look at
text-findings-as = Checked as { $kind }
text-findings-next = goes to the next
text-cross = ×
text-findings-more = And { $count } more
text-is-mistake = Mistake
text-is-advice = To look at
text-is-note = Good to know
text-line = Line { $line }

## Why a file is only for reading, or could not be written

text-only-end = This is the end of a large file, only for reading.
text-only-beginning = This is the beginning of a large file, only for reading.
text-only-anyway = This is not a text file, so it is only for reading.
text-only-not-exact = Some of this file cannot be read as text, and saving would lose it. It is open for reading.
text-no-letter = { $encoding } has no “{ $letter }”.
# How much a text holds that has no name yet: "It has 12 lines and no name yet."
text-holds-lines =
    { $count ->
        [one] { $count } line
       *[other] { $count } lines
    }

## The bar over the text

text-bar-unread = This file cannot be opened. { $reason }
text-bar-not-text = This is not a text file.
text-bar-hidden =
    { $count ->
        [one] { $count } character here does not show.
       *[other] { $count } characters here do not show.
    }
text-bar-large = Large file. No colors, and no checks by themselves.
text-bar-one-line = All in one line. { $count } letters.
text-bar-web-schema = This names a schema on the web. Not fetched.
text-bar-schema-unread = The schema for this file cannot be read. { $reason }
text-bar-secret = { $name } holds secrets. AI clients cannot read it.

## The questions

text-ask-secret = { $name } holds secrets
text-ask-secret-detail = Its name or its first line says that it holds a key or a password. No AI client can read it, whatever you allow, and no earlier versions of it are kept.
text-ask-part = { $name } is { $size }
text-ask-part-huge = That is more than can be shown at once with room for the rest.
text-ask-part-full = That is more than fits in memory with room for the rest.
text-ask-part-memory = All of it needs { $needs } of memory, and { $free } are free.
text-ask-part-needs = All of it needs { $needs } of memory.
text-ask-part-detail = { $why } Which part do you want to read? { $memory }
text-program-says = “{ $words }”

## Why something cannot be done

text-no-text = There is no text open.
text-no-page = Only a Markdown text has a page.
text-page-too-long = This text is too long to show as a page.
text-no-file = This text has no file yet. Save it first.
text-cannot-write = This text is only for reading.
text-save-first = Save your changes first, so that they are not lost.
text-is-unicode = The file is in Unicode, and no other encoding fits it.
text-tidy-already = It is tidy already.
text-cannot-follow = Only a file in UTF-8 or in an encoding of single bytes can be followed.
text-follow-beginning = Only the beginning of this file is open. Open its end to follow it.
text-no-schemas = Only settings files are held to a schema.

## What a setting takes

text-log-anew = ─── The log began anew ───
text-manual = The manual has more: { $page }
text-type-text = text, in quotes
text-type-whole-number = a whole number
text-type-number = a number
text-type-yes-no = true or false
text-type-list = a list
text-type-group = a group of settings
text-type-or = { $one }, or { $other }

## Preferences

prefs-title = Text editor preferences
prefs-text = Text
prefs-files = Files
prefs-help = Help while writing
prefs-sample =
    greeting = "Hello, 0O 1lI"  # so it looks
    port = 8080
prefs-sample-name = How it looks
prefs-colors = Colors
prefs-prose = Text and Markdown
prefs-prose-saves = Saved as Settings > Apps > Documents says.
prefs-colors-from = From your theme, as in every app.
prefs-at-once = Changes show at once.
prefs-window-put-back = Put all back as built
prefs-as-built = Everything is as built.
letters-code = The same letters
letters-window = Letters of the windows
lines-close = Less
lines-normal = Normal
lines-wide = More
opens-in-tab = Tabs
opens-in-window = A window each
text-prefs-size = Size of the letters
text-prefs-prose = Text and Markdown in
text-prefs-lines = Space between lines
text-prefs-opens-in = Open files in
text-prefs-brings-back = Bring back what was open
text-prefs-trims = Take out spaces at the ends of lines
text-prefs-ends-with-break = End the file with a line break
text-prefs-checks = Check while I write
text-prefs-explains = Say what a setting does when I rest on it
text-prefs-pairs = Close brackets and quotes by themselves

# What AI clients can do with the documents that are open. A card asks the
# person: "Terminal wants Text editor to: Change colors.json", or, for a look,
# "Terminal wants to read from Text editor: the text of colors.json".
text-replace = Change passages
    .card = Change { $document }
text-insert = Put text in
    .card = Put text into { $document }
text-tidy-up = Tidy up
    .card = Tidy up { $document }
text-create = New document
    .card = Open a new document with this text
text-go-to-line = Go to a line
    .card = Show line { $line } of { $document }
text-save-file = Save
    .card = Save { $document }
text-query-kinds = Read which kinds of text there are
    .card = the kinds of text that the editor knows
text-query-documents = Read which documents are open
    .card = which documents are open
text-query-read = Read the text of a document
    .card = { $from ->
        [none] the text of { $document }
       *[other] the text of { $document }, from line { $from } on
    }
text-query-find-words = Look for words in a document
    .card = the lines of { $document } that have { $words }
text-query-mistakes = Read what is wrong with a document
    .card = what is wrong with { $document }

# The lines on such a card, before and after.
text-client-lines = Lines

# In the window, for what a client did.
text-client-did =
    { $count ->
        [one] { $name }’s client changed { $count } line
       *[other] { $name }’s client changed { $count } lines
    }
text-client-mark = { $name }’s client changed this line.
text-secret-stays = No AI client can use a file of secrets.
text-clients-may-ask = AI clients can ask for this one already.

# What a client hears.
text-client-no-document = No document has this number, or it is one that AI clients cannot use. Ask again which documents are open.
text-client-changed = The text was changed since you read this version. Read it again.
text-client-only-reading = This document can only be read.
text-client-how-many = Give at least one passage and 100 at the most.
text-client-not-there = Passage { $number } is not in the text. Give it as it stands there, with its spaces and line breaks.
text-client-there-twice = Passage { $number } is in the text more than once. Give more of what is around it.
text-client-overlap = Two of the passages overlap. Give them as one.
text-client-same = This changes nothing.
text-client-no-line = There is no such line. The document has { $count }.
text-client-no-file = This document has no file yet. The person says where it is saved.
text-client-not-saved-here = Only the person can save this file.
text-client-busy = The person is being asked something about this document. Try again later.
text-client-file-changed = Another program changed the file since it was opened. The person has to say what is to become of it.
text-client-not-all-saved = It is not all in the file: the person went on writing meanwhile, or the file is no longer there.
text-client-would-not-start =
    { $count ->
        [one] The program that reads this file could not use it, so it was not saved. Ask what is wrong with the document.
       *[other] The program that reads this file could not use it, for { $count } reasons, so it was not saved. Ask what is wrong with the document.
    }
