# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# What the Text editor's checks say (design section 7.1): one whole sentence
# for each thing they find (What::id) and the words of each fix's button
# (FixKind::id). The arguments are the facts of What::facts. At the end stand
# why a file was not tidied (NotTidied::id) and why a schema cannot be used
# (SchemaError::id).

## JSON

comma-missing = A comma is missing after “{ $after }”.
colon-missing = A colon is missing after “{ $key }”.
value-missing = A value is missing after “{ $after }”.
key-missing = A name is missing here.
comma-trailing = No comma belongs after the last item.
comma-extra = There is a comma too many here.
comment-in-json = This is a JSON file, which cannot hold comments.
comment-not-closed = This comment is never closed with “*/”.
string-not-closed = This text is never closed with a quote.
bad-escape = “{ $escape }” is not something a backslash can stand before.
control-in-string = A tab or other control character ({ $code }) cannot stand inside quotes as it is.
single-quotes = Text goes in double quotes here, not single ones.
curly-quotes = Text goes in straight double quotes ("), not curly ones.
comment-sign = A comment starts with “{ $sign }” here, not with “{ $found }”.
key-not-quoted = The name “{ $name }” needs double quotes around it.
not-a-value = “{ $word }” is not a value. Text needs quotes; true, false and null are written in small letters.
bad-number = “{ $number }” is not written as a number can be.
not-closed =
    The “{ $closer }” that closes what starts on line { $line } is missing.
closer-wrong = “{ $expected }” belongs here, not “{ $found }”.
closer-extra = This “{ $found }” closes nothing.
unexpected = “{ $found }” cannot stand here.
empty = There is nothing here to read: a value is missing.
extra-after-value = The value has ended, and more follows it.
empty-line = This line is empty, and every line should hold a value.

## Every kind

odd-space = This is not an ordinary space ({ $code }), though it looks like one.
hidden-character = A character that you cannot see ({ $code }) is here. It can make text read as something it is not.
mixed-endings =
    { $count ->
        [one] Line endings differ: { $count } line ends in another way than the rest.
       *[other] Line endings differ: { $count } lines end in another way than the rest.
    }
return-alone = Lines end with a carriage return alone here, which is not read as the end of a line.
too-large = This file is too large for every check.
key-twice = “{ $name }” is already set on line { $line }.

## TOML

table-twice = “{ $name }” is already defined on line { $line } and cannot be added to here.
equals-missing = An “=” is missing after “{ $key }”.
not-quoted = “{ $word }” needs quotes around it.
written-as = “{ $word }” is written “{ $with }” here.
bad-date = There is no such date or time as “{ $date }”.
number-too-large = “{ $number }” is too large a number.
control-character = A control character ({ $code }) cannot stand here.
too-deep = This is nested too deeply to be read.

## YAML

tab-indent = A tab cannot indent a line here. Use spaces.
colon-in-value = A value that holds “: ” needs quotes around it.
space-missing = A space is missing after the colon in “{ $word }”.
bad-indent = This line is not indented like the lines around it.
flow-broken = A comma or “{ $closer }” is missing here.
unknown-alias = This points to a name that was never set.
not-yaml = This cannot be read as YAML.
old-bool = Some programs read “{ $word }” as true or false. Put quotes around it if you mean the word.
old-octal = Programs read “{ $number }” in different ways, since it starts with 0. Put quotes around it if you mean the digits.

## Schemas

schema-wrong-type =
    { $expected ->
        [string] This should be text
        [integer] This should be a whole number
        [number] This should be a number
        [boolean] This should be true or false
        [object] This should be a group of settings
        [array] This should be a list
        [null] This should be null
       *[other] This should be another kind of value
    }{ $or ->
        [none] .
        [string] {" "}or text.
        [integer] {" "}or a whole number.
        [number] {" "}or a number.
        [boolean] {" "}or true or false.
        [object] {" "}or a group of settings.
        [array] {" "}or a list.
        [null] {" "}or null.
       *[other] {" "}or another kind of value.
    }
schema-key-required = The setting “{ $name }” is missing here.
schema-one-required = One of these settings is missing here: { $names }.
schema-key-unknown = There is no setting called “{ $name }” here.
schema-key-misspelled = There is no setting called “{ $name }” here. Did you mean “{ $meant }”?
schema-not-allowed = This should be one of: { $allowed }.
schema-number-below = This should be { $limit } or more.
schema-number-not-above = This should be more than { $limit }.
schema-number-above = This should be { $limit } or less.
schema-number-not-below = This should be less than { $limit }.
schema-not-multiple = This should be a multiple of { $of }.
schema-too-short =
    { $least ->
        [one] This should have at least { $least } character.
       *[other] This should have at least { $least } characters.
    }
schema-too-long =
    { $most ->
        [one] This should have no more than { $most } character.
       *[other] This should have no more than { $most } characters.
    }
schema-not-matching = This does not have the form that is wanted here ({ $pattern }).
schema-too-few-items =
    { $least ->
        [one] This list should have at least { $least } item.
       *[other] This list should have at least { $least } items.
    }
schema-too-many-items =
    { $most ->
        [one] This list should have no more than { $most } item.
       *[other] This list should have no more than { $most } items.
    }
schema-too-few-keys =
    { $least ->
        [one] This should hold at least { $least } setting.
       *[other] This should hold at least { $least } settings.
    }
schema-too-many-keys =
    { $most ->
        [one] This should hold no more than { $most } setting.
       *[other] This should hold no more than { $most } settings.
    }
schema-item-twice = This item is in the list twice.
schema-item-missing = This list lacks an item that it must have.
schema-no-form-fits = This is not in any of the forms that are taken here.
schema-several-forms-fit = This fits more than one form, and only one can be meant.
schema-forbidden = This cannot be used here.
date-not-text = This is read as a date. Put quotes around it if text is wanted.
schema-too-slow = This schema is too large to check with.

## The fixes

fix-add-comma = Add the comma
fix-add-colon = Add the colon
fix-remove-comma = Remove the comma
fix-remove-comments = Take out the comments
fix-add-space = Add the space
fix-add-quote = Add the quote
fix-quote = Put in quotes
fix-unquote = Take out the quotes
fix-add-equals = Add “=”
fix-double-quotes = Use double quotes
fix-quote-key = Quote the name
fix-escape = Write it with a backslash
fix-replace = Change to “{ $with }”
fix-close = Add “{ $closer }”
fix-remove = Remove it
fix-plain-space = Use a plain space
fix-use-spaces = Use spaces
fix-same-endings = Make all endings the same

## Why a file was not tidied

not-tidied-kind = Only JSON and TOML files can be tidied up.
not-tidied-mistake = There is a mistake in this file. Mend it first, then tidy up.
not-tidied-too-deep = This is nested too deeply to be indented.
not-tidied-comment = This comment cannot go on one line with the rest.
not-tidied-selection = Only part of a value is selected. Select all of it, or nothing to tidy up the whole file.

## Why a schema cannot be used

schema-too-large = This schema is larger than 2 MB, which is more than can be checked with.
schema-too-deep = This schema is nested too deeply to check with.
schema-not-json = This schema cannot be read, since it is not written as JSON.
schema-reference-outside = This schema needs another one (“{ $to }”), and only one that stands alone can be used.
schema-reference-missing = This schema points to a part that it does not have (“{ $to }”).

## What follows a save (After::id), beside the button that copies the command

after-service = Saved. The service takes it in when it is started again.
after-updates = Saved. The updater takes it in at its next check.
after-shares = Saved. Sharing takes it in by itself, within a second.
after-session = Saved. It counts once the sign-in service is started again, which locks every session.
after-windowd = Saved. The desktop takes it in by itself, a moment later.
after-backup = Saved. Backup takes it in at its next round, within an hour.
after-jobs = Saved. It counts from the next job on.
after-admin = Saved. Sign-in and the console take it in within 30 seconds; a new port or certificate needs the console started again.
after-alerts = Saved. Alerts take it in when they are reloaded.
after-blocking = Saved. Blocking takes it in before the next sign-in it answers.
after-logforward = Saved. Log forwarding takes it in when it is reloaded.
after-metrics = Saved. The metrics service takes it in when it is reloaded.
after-report = Saved. Reporting takes it in when it is started again.
after-snap = Saved. Snapshots take it in at the next round, within an hour.
after-tune = Saved. It counts once the tune service is started again.
after-shell = Saved. It counts in the next shell you start.
after-desktop = Saved. The desktop takes it in by itself, a moment later.
after-files = Saved. Files and the desktop take it in by themselves.
after-bundle = Saved. It counts when the app is next built.
after-sshd = Saved. sshd uses it once it is reloaded.
