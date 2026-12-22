dukui-commands(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-commands - the commands folder of a DukUI app

# SYNOPSIS

_commands/<prefix>.toml_

# DESCRIPTION

An app's *commands/* folder, beside its *Cargo.toml* or the project file of
its language, holds one TOML file for each command group, named by the
group's prefix: *commands/note.toml*. The file records the group's
commands with their IDs, flags and argument schemas, its internal
commands, and the queries and prompts its owner declares. It is the same
in every language, and key bindings, the palette, actionsd, the bundle
build and the conformance suite read it. It is kept in the source tree so
that a change to an app's interface shows up in review.

A command's ID is its prefix and its name in kebab case: *note.set-pinned*.

In Rust the test that *#[derive(Commands)]* generates compares the file
with the enum and with what the group's owner declares:

- A missing file is written and the test passes.
- A file that differs fails, and the report shows each differing line,
  marked as in the file or from the code.
- *DUKUI_BLESS=1 cargo test* writes the file from the code.
- With *CI* set (to anything but *false*, *0* or nothing), a missing
  file is not written: it fails as a difference does. *DUKUI_BLESS=1*
  still writes it.
- A file is written whole or not at all, so a test that reads the folder
  while another writes it never sees half a file.

Where a type is written depends on the other files (see *TYPES*), and
each group's test reads them as it finds them. So when two new groups use
one type, or a change moves a type from one file to another, the first run
that writes the files may leave one that the next run reports: run
*DUKUI_BLESS=1 cargo test* once more. When a group is
removed, remove its file too, since its types are still taken as written
there.

The same test checks that the group's prefix is not one DukUI keeps
(*dukui-reserved*(7)), that the owner declares everything it offers, and
that the English Fluent messages of its sensitive queries and prompts
exist (see *FLUENT MESSAGES*).

# FILE LAYOUT

A file is written in this order, and the same bytes every time: *format*,
*prefix*, *owner* and *uses*; the *[commands.<id>]* tables in the order
of the enum; then *[internal.<id>]*, *[queries.<id>]*, *[prompts.<id>]*
and *[types.<id>]*, the types sorted by ID. Within a table the keys come
in a fixed order: *standard*, *icon*, *flags*, *description*, *args*,
*value*, *returns*, *uses*, *shortcut*, *global-shortcut*, *gamepad*,
*bind*, *range*, *id*. *args* is one array of inline tables, and strings
are TOML basic strings.

```
format = 1
prefix = "note"
owner = "model"

[commands.delete]
standard = "Delete"
description = "Moves notes to the trash."
args = [{ name = "notes", type = "keys", of = "note-id" }]

[commands.set-pinned]
icon = "pin"
description = "Pins a note to the top of the list, or unpins it."
args = [{ name = "note", type = "note-id" }, { name = "pinned", type = "bool" }]
value = "pinned"

[internal.loaded]
args = [{ name = "value", type = "native" }]
value = "value"

[queries.text]
flags = ["sensitive"]
description = "The full text of one note."
args = [{ name = "note", type = "note-id" }]
returns = "string"

[types.note-id]
type = "u64"
```

# KEYS

*format =* _number_
	The version of the file format. A file without it is format 1. A
	check from an older DukUI refuses a newer format and says that a
	newer DukUI wrote it. A newer check reads every older format and
	writes the newest only when it writes the file.

*prefix =* _"name"_, *owner =* *"model"* | *"component"*, *uses =* _[..]_
	The group's prefix, which may not be one DukUI keeps; whether a model
	or a component runs the group; and the groups whose commands its
	views may show. In a model's file, *uses* also names the first
	window's group, whose commands the model's notifications carry.

*[commands.<id>]*
	A command that people, scripts and clients may send. _<id>_ is the
	kebab-case name.

*[internal.<id>]*
	An internal command. It has no *description*, in any language, because
	it never reaches a person, a script or a client.

*[queries.<id>]*
	A query of the group's owner.

*[prompts.<id>]*
	A prompt the app offers to clients that speak MCP, with its
	*description* and *args* written as a query's are.

*[events.<name>]*
	An event the app offers to clients that follow the Events extension,
	with *fields* written as a record's are. Each field is an ID, never a
	name or content, and *sensitive = true* marks an event a client is
	asked about. An event has no *args*.

*args =* _[{ name = .., type = .. }, ..]_
	The arguments in order, each with a *name* in kebab case and a
	*type*. A wrapper type has *of*: *keys*, *list*, *option*,
	*selection-change*, *changed*, *result*, *move*, *place* and
	*visible*; a *move* or a *place* has *section* beside it for the
	section key. *choices = "<query>"* names the query that lists the
	values the argument may take now, and for a prompt's argument it also
	answers MCP's completion.

*value =* _"name"_
	The argument the command sets. A value control fills it, undo merges
	on it, and *bind* fixes it. On an internal command it is the argument
	a task's result or a maker fills.

*returns =* _type_
	The type of a command's or a query's answer.

*uses =* _["network.outbound", ..]_
	The app permissions the command's or the query's work relies on. Any
	identifier the permission table does not list fails the build.

*flags =* _["destructive", ..]_
	Any of *destructive*, *confirm*, *always-ask*, *view*, *local*,
	*long*, *not-scriptable*, *no-merge*, *sensitive*, *private*,
	*bridge* and *while-locked*. *sensitive* marks a query that returns
	the person's own content, and the person is asked before each call.
	*private* keeps a query for the app's own tests.

*standard*, *icon*, *shortcut*, *global-shortcut*, *gamepad*, *bind*, *range*, *id*
	The attributes of a command. *gamepad* is its game controller
	binding, *global-shortcut* the key it proposes for working from
	anywhere, and *id* the name that differs from the variant's.

*description =* _"text"_
	The English description for developers and clients: the doc comment.

*[types.<id>]*
	An argument type, a query's value, or a part of a stored model.
	*type* makes a newtype of a built-in, *variants* an enum (a variant
	is a name, or a table with a *name* and the *fields* it carries), and
	*fields* a record. _<id>_ is the type's name in kebab case with an
	acronym as one word, so *NoteId* and *NoteID* are both *note-id*.

*[widgets.<name>]*, *[stored.<name>]*
	A widget and a stored model. They go in the file of the group whose
	model they read or are.

*c*, *cpp*, *c-init*, *c-include*, *cpp-include*
	Hints for the C and C++ generators, which read the folder. Other
	languages neither write nor read them.

# TYPES

The built-in types are *bool*, *i8* to *i64*, *u8* to *u64*, *f32*, *f64*,
*decimal*, *string*, *char*, *duration*, *date*, *time*, *date-time*,
*color*, *point*, *vector*, *url*, *secret*, *file-ref*, *keys*, *edit*,
*rich-text*, *rich-edit*, *option*, *list*, *tuple* and *native*, and the
types DukUI's own controls and calls hand a command.

A wrapper is written with *of*: *{ type = "keys", of = "note-id" }*. A
*tuple* has *of* as an array of types: *{ type = "tuple", of = ["u8",
"string"] }*. A *result* is what a *.then* maker receives: the reply, of
the type *of* names (no *of* for a command without *returns*), or the
translated reason the command was refused or failed.

*native* is any value of the app's own language that never leaves the
app: an internal command's argument whose type is not wholly built in or
declared, wrappers included. It is written *{ type = "native" }*.

DukUI's own types are *selection-change*, *changed*, *result*, *move*,
*place*, *transform*, *files*, *report*, *print-outcome*,
*pictures-allowed*, *visible*, *system-event*, *trashed*,
*image-metadata*, *media-metadata*, *queue-key*, *task-end*,
*permission-state*, *verified*, *file-token*, *relative-path*,
*file-change*, *drop-data*, *drop-operation*, *sorts*, *column-layout*,
*frame*, *doc-change*, *connection*, *clipboard-data*, *link*,
*code-request*, *font-family*, *capture-stream*, *audio-output* and
*camera-session*. Those of DukUI's shell are named in Rust only:
*shell-window-id*, *app-id*, *shell-window*, *press-phase*, *shell-key*,
*banner-event*, *notification-ref*, *widget-ref*, *control-ref*,
*status-item-ref*, *app-ref*, *search-result-ref*, *player-ref*, *size*
and *rect*.

# RULES

*A payload without a label is the value.* A language with payloads that
have no label makes the payload the command's value, and names its
argument *value* unless the command names it. A command whose only
argument is named *value* sets it with no mark, and any other argument
sets it only when marked. A command with named arguments and no mark sets
nothing.

*A type is written once, in one place.* A declared type goes in the file
of the first group, in alphabetical order of the prefixes, whose
commands, queries or prompts use it, and a file may use the types of
every other file in the folder. A group's test reads the folder's other
files to decide, so the rule holds when every file is written. A type no
group uses is not written.

*Names a language reserves.* The folder's names belong to no language, so
a command, an argument, a type or a variant may be *delete*, *from* or
*default*. Where a language reserves a name, its projection escapes it,
and the folder keeps the plain name.

# FLUENT MESSAGES

The test checks the English messages of the group's owner, in
the *.ftl* files of *i18n/en-US*, which only it can check because it knows the prefix:

- A sensitive query *<prefix>-query-<name>* has a message with a *.card*
  attribute, which says what a client would read.
- A prompt *<prefix>-prompt-<name>* has a message with a value, which is
  the prompt's text, and a *.description* attribute, which is how a
  client lists it.
- Each variable such a message uses is the name of an argument of the
  query or the prompt.

An error names the file and the line to add.

# FILES

_commands/<prefix>.toml_
	A group's file.

_i18n/en-US/_
	The English messages the check reads.

# SEE ALSO

*dukui-reserved*(7)
