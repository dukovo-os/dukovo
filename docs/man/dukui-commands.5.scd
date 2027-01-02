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

The bundle build makes the *actions* of the app's manifest from it
(*manifest.json*(5)), which is what AI clients are offered, and checks it on
the way (see *THE BUNDLE BUILD*).

A command's ID is its prefix and its name in kebab case: *note.set-pinned*.

In Rust the test that *#[derive(Commands)]* generates compares the file
with the enum and with what the group's owner declares:

- A missing file is written and the test passes.
- A file that differs fails, and the report shows each differing line,
  marked as in the file or from the code.
- *DUKUI_COMMANDS=write cargo test* writes the file from the code. So does
  *DUKUI_BLESS=1*, which writes the golden images too.
- With *CI* set (to anything but *false*, *0* or nothing), a missing
  file is not written: it fails as a difference does. These two still
  write it.
- The commands of a test's own component are no part of the app: no file is
  written for a group in a module whose name is *tests* or ends so, nor in a
  crate of the _tests_ folder. A file that is there is compared all the same.
- A file is written whole or not at all, so a test that reads the folder
  while another writes it never sees half a file.

A developer has *dukovo*(1) for this. *dukovo test* writes the files. *dukovo
run* does so beside the app when the program it built declares something
else than they hold, and *dukovo pack* and *dukovo publish* before they make
the bundle, so an app never leaves without a command that its code offers.
What a setting is at first no derive sees, so an app with pages in Settings has
its folder compared again for each new program that is packed.
With *CI* set they write nothing, and refuse a folder that differs. The
commands of another crate than the app's own, such as a library of its
workspace, are offered to no script or AI client, and *dukovo check* says so.

Where a type is written depends on the other files (see *TYPES*), and
each group's test reads them as it finds them. So when two new groups use
one type, or a change moves a type from one file to another, the first run
of *cargo test* that writes the files may leave one that the next run
reports, and writes when it is run once more. *dukovo* does that by itself.
When a group is removed, remove its file too: it would still be offered, and
its types are taken as written there.

The same test checks that the group's prefix is not one DukUI keeps
(*dukui-reserved*(7)), that the owner declares everything it offers, and
that the English Fluent messages of its sensitive queries and prompts
exist (see *FLUENT MESSAGES*).

# FILE LAYOUT

A file is written in this order, and the same bytes every time: *format*,
*prefix*, *owner* and *uses*; the *[commands.<id>]* tables in the order
of the enum; then *[internal.<id>]*, *[queries.<id>]*, *[prompts.<id>]*,
*[stored.<name>]* and *[types.<id>]*, the types sorted by ID. Within a table the keys come
in a fixed order: *standard*, *icon*, *flags*, *description*, *args*,
*value*, *returns*, *uses*, *shortcut*, *global-shortcut*, *gamepad*,
*bind*, *range*, *id*, *message*, *card-leaves-out*. *args* is one array of
inline tables, and strings are TOML basic strings.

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

[commands.set-zoom]
description = "Sets how large the notes are drawn."
args = [{ name = "zoom", type = "f32" }]
value = "zoom"
bind = { "Ctrl+0" = 1.0 }
range = "0.25..=4.0"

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

*prefix =* _"name"_, *owner =* *"model"* | *"component"* | *"document"*, *uses =* _[..]_
	The group's prefix, which may not be one DukUI keeps; whether a
	model, a component or a document type runs the group; and the groups
	whose commands its views may show. A document type has queries and
	prompts alone, each with a first argument *document*. In a model's
	file, *uses* also names the first window's group, whose commands the
	model's notifications carry.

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
	answers MCP's completion. *description = "<text>"* is what the
	argument's own doc comment says, which a client reads beside it.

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
	*private* keeps a query for the app's own tests. *local* promises that
	the work sends nothing out, so that what a client puts in an argument
	makes no card. The system takes that promise from the sealed image and
	the Dukovo catalog alone: in any other bundle, the person sees a card
	for a *local* query or *view* command that would need one without the
	flag.

*standard*, *icon*, *shortcut*, *global-shortcut*, *gamepad*, *bind*, *range*, *id*
	The attributes of a command. *gamepad* is its game controller
	binding, *global-shortcut* the key it proposes for working from
	anywhere, and *id* the name that differs from the variant's. *bind*
	is a table of keys, each with the *value* that key sends, written as
	*VALUES* says.

*message =* _"note-pin"_
	The ID of the command's Fluent message, when *id* gives the command
	another name than its variant's. Without it the ID is the prefix, *-*
	and the command's name.

*card-leaves-out =* _["title", ..]_
	The arguments that the *.card* text of the command's English message
	does not place. The card shows each on a line of its own below the
	text. An argument that only chooses a variant of a select counts as
	placed when it is a *bool* or an enum, whose value the select shows.
	A command without a *.card* leaves none out: its card is its label
	followed by every argument.

*description =* _"text"_
	The English description for developers and clients: the doc comment.

*[types.<id>]*
	An argument type, a query's value, or a part of a stored model.
	*type* makes a newtype of a built-in, *variants* an enum (a variant
	is a name, or a table with a *name* and the *fields* it carries), and
	*fields* a record. _<id>_ is the type's name in kebab case with an
	acronym as one word, so *NoteId* and *NoteID* are both *note-id*.

*[stored.<name>]*
	The model of the group, when it is one of settings that the app keeps in
	_<name>.toml_: the *version* of the file's form, *checked = true* when the
	code holds the values to a rule of its own beside their types and ranges,
	and *defaults*, a table of what each setting is until the person changes
	it, as the file has it. The app's pages in Settings are made from it
	(*bundle.toml*(5), PAGES IN SETTINGS). A field that a file without it and
	a missing file give two values is left out.

*[widgets.<name>]*
	A widget. It goes in the file of the group whose model it reads.

*c*, *cpp*, *c-init*, *c-include*, *cpp-include*
	Hints for the C and C++ generators, which read the folder. Other
	languages neither write nor read them.

# TYPES

The built-in types are *bool*, *i8* to *i128*, *u8* to *u128*, *f32*,
*f64*, *decimal*, *string*, *char*, *duration*, *date*, *time*,
*date-time*, *time-zone*, *weekday*, *hour-cycle*, *key-code*, *color*,
*point*, *vector*, *url*, *secret*, *quoted*, *file-ref*, *keys*, *edit*,
*rich-text*, *rich-edit*, *option*, *list*, *tuple* and *native*, and the
types DukUI's own controls and calls hand a command.

A wrapper is written with *of*: *{ type = "keys", of = "note-id" }*. A
*tuple* has *of* as an array of types: *{ type = "tuple", of = ["u8",
"string"] }*. A *result* is what a *.then* maker receives: the reply, of
the type *of* names (no *of* for a command without *returns*), or the
translated reason the command was refused or failed.

*quoted* is text that somebody else wrote: the subject of a letter, the name
of a file, a page's title. It is for what a command returns, alone or in a
record, and never for an argument. An AI client is handed such words apart from
the answer, as data (see *actionsd*(8)), so an app gives each text that did not
come from the person or from the app itself this type.

*secret* is a password or a key, which only the person gives, by typing it. A
command with an argument of this type is *not-scriptable* whether or not the
app says so, no message uses the argument, and a client that calls the command
is told to ask the person to type it.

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

# VALUES

A value of a command crosses to another program in one of two forms, each
made by the types above.

*The encoding* is deterministic CBOR (RFC 8949, section 4.2), which gives
each value exactly one form, so two commands are equal when their IDs and
bytes are. An integer has its shortest form, a float the width of its
type, an enum its variant's name or a map of that name to its fields, and
a record a map of its fields. *option* is null or the value, a *date* its
days from 1970-01-01, and a *time*, a *date-time* and a *duration* their
nanoseconds. A float that is not a number has no form, so a command that
carries one is refused.

A reader skips a field that it does not know, and gives a field that is
missing its empty value: zero, no text, an empty list or nothing. An ID, an
enum, a date, a *transform* and the types below that are text have none, so
one that is missing is an error that names it. A value is at most 16 MiB
long and 64 levels deep, and its lists hold at most 1,048,576 items
together, counting each field that the reader fills in.

These types are text in both forms. The encoding takes only the text that
DukUI writes, as it stands here, and JSON and TOML every text that has the
same meaning, such as *"#FFF"* for the color:

[[ *Type*
:- *Its text*
|  *decimal*
:  Its digits and its places, *"12.50"*
|  *url*
:  The address as it was given, *"https://example.org/a"*
|  *relative-path*
:  The names from the folder down, *"photos/2026/one.jpg"*
|  *color*
:  Its CSS text: *"#0a84ff"* or *"#0a84ff80"* for a color of 8 bits a
   channel, and otherwise *"color(display-p3 1 0.25 0.1 / 0.5)"*
|  *time-zone*
:  Its IANA name, *"America/Denver"*
|  *weekday*
:  Its English name, *"Friday"*
|  *hour-cycle*
:  *"H12"* or *"H23"*
|  *key-code*
:  The web's name of a key's place, *"KeyW"*

*Text*, which is JSON and the TOML of this folder, holds the same values
with these differences. So does a stored file for the types that a command
can take; the fields of a stored type of the app's own are written as serde
has them.

[[ *Type*
:- *In JSON and TOML*
|  *i64*, *u64* and wider
:  A decimal string, *"18446744073709551615"*. A number is read too, when
   it fits
|  *f32*, *f64*
:  A number, or *"Infinity"* and *"-Infinity"*
|  *date*, *time*, *date-time*
:  ISO 8601, *"2026-12-22"*
|  *duration*
:  ISO 8601, *"PT1M30S"*
|  *option* that holds nothing
:  *null* in JSON, *{ none = true }* in TOML

There a field that is missing is an error, unless it is an *option*, which
then holds nothing.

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

# TEST RECORDS

Each kind of chain that an app's tests run (*testing::run*,
*testing::run_as* and a *TestApp*) leaves a file in _commands/.tests_,
whether its test passes or fails. The bundle build holds the marks of the
commands to what the files say. A repository leaves the folder out (*dukui
new* writes a _.gitignore_ that does), since any run of the tests makes it
again, and the folder's own test does not look at it.

```
format = 1
folder = "7f514b0a07b357285af74c6992d16685cc7f2f7c44bc5ba1f8686c3dd4c695c3"
first = "mail.send"
ran = ["mail.send", "draft.sent"]
uses = ["network.outbound"]

[[own]]
command = "draft.sent"
uses = ["network.outbound"]
```

*format =* _1_
	The version of the record's format.

*folder =* _"digest"_
	The digest of the commands folder the test ran with. A record with
	another was made before the commands changed: it is passed over, and
	removed when the tests leave the next record.

*first =* _"id"_
	The command that began the chain, or what began one that no command
	did: *start*, *subscription*, *undo*, *redo*, or *link.open* for what
	another app had this one open. Only *own* says anything of the app's
	commands in such a chain, as in one whose first command is internal.

*ran =* _["id", ..]_
	The commands of the chain in order from the first, each once. After
	them come the stricter ones that a chain reached which it set going
	apart: a client's call is refused those as its own.

*uses =* _["network.outbound", ..]_
	What the work of the whole chain used, its tasks among it.

*[[own]]*
	A *command* whose own work used something, and what it *uses*. A
	command that used nothing has no table.

*bare =* _["id", ..]_
	The commands of *ran* for which the app's *acts_on* named nothing as
	they ran. It is left out when there are none.

A reader passes over a key it does not know. The digest is the SHA-256, in
hex, of the folder's _\*.toml_ files in the order of their names' bytes: for
each its name, a zero byte, its length in decimal, a zero byte and its
bytes. The digest above is that of a folder with _a.toml_, which holds *one*
and a line's end, and _b.toml_, which holds *two* and a line's end.

A file is named by the first 16 hexadecimal digits of the SHA-256 of its
text, and is written whole or not at all. No record is written for an app
without a _commands/_ folder, for a chain that ran none of the app's
commands, or with *CI* set (to anything but *false*, *0* or nothing) unless
*DUKUI_RECORD=1*. A folder that cannot be written fails no test.

# THE LAST RELEASE

_commands/.released_ holds a copy of the folder's _\*.toml_ files as the
app's last release had them, and the file _version_ with that release's
version. *./ob app* _FOLDER_ *--released* writes it when an app is released
(*ob*(1)), and it is kept in the source tree with the rest of the folder.

A command's name and its arguments are in key bindings and scripts, so a
version that takes away a command, a query or a prompt, or takes less for
its arguments, is refused unless its major version is another, or its minor
version while the major is 0. A version may add an *option* argument, make
an argument an *option*, add a variant to an enum an argument takes, widen a
*range*, and rename a type.

# THE BUNDLE BUILD

*dukovo check*, *dukovo pack*, *./ob app*, *dukui run* and *./ob build* hold
the folder to these rules. Each
line they print names the command, the rule and what to do. An *error* stops
the build, a *warning* or a *note* does not.

*folder-format*, *folder-file*
	Error: a file is of a later format; does not read, holds a key the
	format does not have or is not named by its prefix; or declares a type
	that another file declares otherwise.

*prefix-reserved*, *prefix-twice*
	Error: a prefix is one DukUI keeps, or begins with *dukui-*
	(*dukui-reserved*(7)), or two
	groups of the app and its libraries have it. A prefix that the last
	release had is a warning, since DukUI may come to keep one an app
	has.

*flag-unknown*, *uses-unknown*, *standard-unknown*
	Error: a flag, a permission in *uses* or a standard command that does
	not exist.

*argument-name*
	Error: an argument's name is not in kebab case. Names that begin with
	*\_* are DukUI's. A field with no name of an internal command has its
	place for one, *0* for the first.

*type-unknown*
	Error: a command, a query or a prompt that is not internal has a type
	that no script or client can write.

*event-field*
	Error: a field of an event is no ID.

*shortcut-unread*, *shortcut-shared*
	Error: a shortcut does not read. Warning: commands of two groups have
	the same one. Escape may be the way out of each.

*short-name*
	Error: the last part of the app's ID is not lowercase letters and
	digits alone, and the app names no *short_name*.

*name-too-long*, *name-shared*, *name-read-two-ways*
	Error: the name a client calls an action by, _note\_set\_pinned_ for
	*note.set-pinned*, has more than 44 characters with the app's short
	name and *\_* in front; is that of another action, or with those in
	front that of a tool of actionsd's own (*apps*, *request\_access*,
	*call*); or is that of another with the short name and *\_* in
	front.

*description-too-long*, *description-characters*
	Error: a description has more than 1000 characters, or the app's own
	more than 500; or holds one that does not show, such as a control
	character or one that turns the text's direction.

*choices-query*
	Error: *choices* names no query of the owner, or a private one.

*view-takes-link*
	Error: a *view* command that is not *local* takes a *url*, since
	opening a link sends data out.

*local-sends*
	Error: a *local* command or query names in *uses* a permission that
	sends data out.

*sends-unasked*
	Note: a command that sends data out, and that a client may call, is
	not *confirm*, *always-ask* or *destructive*.

*card-leaves-out*
	Warning, and an error for a command that sends data out: the text of
	a card does not place every argument.

*schedule-send*
	Warning: beside a command that sends data out and is always asked
	about is one of the same group that a client may call without being
	asked about each time. What it changes may be sent later.

*command-removed*, *command-changed*
	Error: the version takes away from the last release (see *THE LAST
	RELEASE*).

*commands-not-recorded*
	Warning: the app's sources in _src_ derive *Commands*, and _commands_
	has no file, so the bundle offers none of them. *dukovo test* or *cargo
	test* in the app's folder writes the files, or *DUKUI_COMMANDS=write
	cargo test* where *CI* is set; then build again.

*tests-not-run*
	Warning: there is no record of a test with this folder.

*record-unreadable*
	Warning: a file in _commands/.tests_ is no record.

*tests-saw-uses*, *tests-saw-chain-uses*
	Error: a test saw the work of a command, or the whole chain of one a
	client may call, use a permission that its *uses* leaves out.

*acts-on-missing*
	Warning: a command that sends data out or cannot be undone ran in the
	tests, and the app's *acts_on* named nothing for it in any of them.

*chain-stricter*
	Warning: a command that a client may call runs another that has a
	stricter mark than its own: the other is *always-ask* or
	*destructive* and the first is not; the other's *uses* names
	*device.camera*, *device.microphone*, *location*, *screen.capture* or
	*system.elevate* and the first's does not; or the other is *confirm*,
	which is always said, whatever the first is, since its question is
	its own.

*kind-unknown*
	Error: *kinds* in the app's *[actions]* names none of the kinds of
	*manifest.json*(5).

*skill-file*, *skill-head*, *skill-characters*, *skill-too-big*, *skills-too-big*
	Error: a skill in _skills_ holds a link or no _SKILL.md_; the head of
	its _SKILL.md_ gives another name than its folder's, or lists a tool
	that is not the app's; a file or its name holds a character that does
	not show;
	or it has more than 64 files or 1 MiB, or all of them more than 4
	MiB.

*own-sockets*, *sockets-unchecked*
	Warning: the app's program opens sockets with *std::net* or
	*tokio::net* and never calls *dukui::outbound*, so DukUI does not see
	what it sends; or it has no table of names to look in.

# FILES

_commands/<prefix>.toml_
	A group's file.

_commands/.tests/<16 digits>.toml_
	What the tests saw of one kind of chain.

_commands/.released/_
	The folder of the app's last release.

_i18n/en-US/_
	The English messages the check reads.

# SEE ALSO

*bundle*(1), *dukui*(1), *ob*(1), *manifest.json*(5), *dukui-reserved*(7)
