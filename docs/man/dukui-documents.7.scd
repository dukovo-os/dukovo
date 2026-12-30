dukui-documents(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-documents - an app whose windows are documents: files, saving, earlier versions

# DESCRIPTION

An app that a person makes something in, such as a letter, a drawing or a list,
says what its document is and how it becomes the bytes of a file. DukUI does
the rest: a window for each document, the File menu, saving by itself, drafts
of what has no name yet, earlier versions, printing, and what to do when
another program changes the file or the computer stops.

The sample _markdown_ is a whole app of this kind: *dukovo new --from markdown*
(see *dukovo*(1)).

# A DOCUMENT

```
/// What goes into the bag.
#[derive(Clone, Default)]
struct Packing {
    things: Vec<Thing>,
}
...
const PACKING: FileKind = FileKind::named("application/x-packing").ending("packing");
...
fn reads() -> Vec<FileKind> {
    vec![PACKING, FileKind::Text]
}

fn writes() -> Vec<FileKind> {
    vec![PACKING, FileKind::Text.lossy()]
}
```

_Document_ is a trait on the app's own type. _Default_ is a new document with
nothing in it. DukUI saves a copy while the person goes on, so what is large
belongs in something that shares its memory: a _TextDocument_, an _Image_ or an
_Arc_.

_reads_, _writes_
	The kinds of files it opens, and those it can be saved as and gone on
	with, its own first. *.lossy()* marks a kind that cannot hold
	everything a document can.

_read_(_bytes_, _kind_), _write_(_kind_)
	Make a document of a file, and a file of a document. Both run on
	another thread.

An app may say more, and each of these has an answer that serves:

_fits_(_kind_)
	Whether a lossy kind can hold this document as it is now. Where it
	cannot, nothing is written until the person says so.

_exports_, _export_(_kind_)
	The kinds that Export makes a copy in, while the window stays with its
	file. A document that prints exports a PDF as well.

_begins_with_
	Its first line with words, by which one without a name is known, and
	which Save offers as the name.

_summary_
	How much it holds, in a few words: _46 words_.

_print_job_
	What Print prints; see *dukui-print*(7).

_autosave_
	_Autosave::Setting_, as the person has it in Settings, unless the kind
	must not be saved by itself: _Drafts_ then. _InPlace_ always is.

_keeps_versions_
	Whether earlier versions of it may be kept. A file of passwords says
	no. It has no versions, and its draft is gone as its window closes, so
	the app asks before it ends over changes that are in no file.

_placed_in_(_file_)
	The document is in this file from now on. For one that goes by where
	it is, such as an editor that keeps no versions of a key.

_finished_
	The document as it is when the person presses Save, if that is another
	one: with no spaces at the ends of its lines. It is a step they can
	undo.

_begins_files_
	Whether a file that is not there is begun as a new document, which the
	first save makes. Without it such a file says that it is not there.

_has_lines_
	Whether another program can lead to a line of it. The app takes
	*--line* _N_ then, and hears _DocChange::ToLine_.

_system_file_
	What is known of a file that a program of the system reads; see FILES
	OF THE SYSTEM.

# ITS WINDOW

```
fn packing() -> App {
    App::new("org.example.packing")
        .documents(|packing: Doc<Packing>| PackingWindow { packing, chosen: 0 })
}
```

The app's component shows one document, which it holds as a _Doc_. *get*()
reads it, and *edit*() changes it:

```
PackingCommand::Pack { thing, packed } => {
    for its in self.packing.edit().things.iter_mut().filter(|its| its.name == thing) {
        its.packed = packed;
    }
    cx.undo(PackingCommand::Pack { thing, packed: !packed });
}
```

A change without a *cx.undo* of its own can be undone as well: DukUI keeps the
document from before it. Give one all the same where the document is large or
the step has a name.

Both give a guard. Let go of it before a call that may read the document, and
do not keep it.

The document can change without the component: its file was read again, or the
person took an earlier version back. *doc_changes* tells, so that what the
component keeps beside the document is put right:

```
PackingCommand::Replaced(_) => {
    let last = self.packing.get().things.len().saturating_sub(1);
    self.chosen = self.chosen.min(last);
}
...
fn subscriptions(&self) -> Subscriptions<PackingCommand> {
    subscriptions![doc_changes(&self.packing, PackingCommand::Replaced)]
}
```

_Doc_ also says its *name*, its *file* and its *state*: _Saved_, _Edited_,
_Saving_ or _Conflict_. *doc_states* sends a command when that changes.
*saves_itself* and *is_only_read* say how the file is saved, and *trouble* why
it was not. *save* does what File > Save does, for a command that a client has
the app run.

An app can read the file in another way, as an editor does when the person says
which encoding it has. *Doc::reread* puts what it read in the document's place,
which is no change to save. After *reads_again(false)* DukUI leaves alone what
another program writes, for a window that follows a log.

*cx.new_document_with* opens a window with a new document of the app's making.

# WHAT THE PERSON HAS

The File menu, *menu::file!*, has these without a line of the app's:

[[ *Line*
:[ *Keys*
:[ *What it does*
|  New
:  Ctrl+N
:  a new document in a window of its own
|  Open...
:  Ctrl+O
:  a file, in this window if nothing is in it yet
|  Open recent
:  none
:  the files the person opened last
|  Save
:  Ctrl+S
:  writes the file now, and asks for a name if there is none
|  Save as...
:  Ctrl+Shift+S
:  goes on in another file, or as another kind
|  Export...
:  none
:  a copy as another kind
|  Move to...
:  none
:  another folder
|  Revert to...
:  none
:  the earlier versions
|  Print or save as PDF...
:  Ctrl+P
:  the pages
|  Close
:  Ctrl+W
:  the window

The window's title is the document's name. While the file is behind the window
a dot stands before it and in the close button. A press on the name opens a
small sheet with the name, the folder, when it was saved, Earlier versions and
Copy as new.

The app opens the files it is started with, each in its window. A file that has
a window already comes to the front instead.

# SAVING

A document is written two seconds after the person pauses, and every 30 seconds
while they do not. In Settings, Apps > Documents, they can choose to save when
they press Save instead (*documents.json*(5)).

A file is written beside the old one and takes its place once all of it is on
the disk, so a computer that goes off leaves the one or the other whole. It has
the permissions of the old one, and its group and its access list where the
writer may give it that group. _user.\*_ attributes are kept by docd alone, which
saves for an app in a sandbox. docd also writes to a file in a folder where
nothing new can be made; without it such a file is not saved. A file with two
names is saved under the one it was opened by, and the other name keeps the old
file.

What cannot go to a file goes to a draft in the app's own data: a document with
no name, one that is saved when the person says so, one whose file is in the
way. After the app or the computer stopped, each window comes back with what it
had and says when it was brought back. Settings lists the drafts of documents
that were never saved. One write runs at a time: while a file server does not
answer, what is typed is in no draft yet.

A window closes without a question when nothing would be lost. For a document
without a name, or one saved by hand, it asks: save, don't save, or go back.
What is left out is kept as an earlier version if the document has a file, and
the question says so when it cannot be. As the app ends nothing is asked: the
windows wait for what they write, and come back with what is in no file.

A bar under the menus says what is in the way, and what can be done:

- Another program changed the file as well: Keep both, Use the other, Keep mine.
  A file that changed while nothing was typed is read again.
- The file is in the Trash, or gone: Put it back, or Save it again. Save does
  the same for a file that is gone, and asks where to for one in the Trash.
- The drive was taken out, or is full.
- The file can be read but not written: Save as.
- The kind cannot hold all of it: keep the kind, or save as another.
- Some of the file could not be read: it is saved when the person presses Save.
- The file has an old encoding, which cannot spell all of the text: it gets
  another one when the person presses Save.

# EARLIER VERSIONS

DukUI asks docd to keep a version when a file is first changed after it was
opened, when the person presses Save, and when they go on after ten minutes of
rest. Revert to shows them on a line of time: the document as it is at one side,
the chosen version at the other, both drawn by the app's own component. Restore
can be undone.

Versions stand on the drive that the document is on, in a folder that no app
reads. They follow a file that is renamed or moved. All of a day are kept, one
an hour for a week, one a day for a month and one a week after that, within ten
times the size of the document and the room that Settings gives an app's
versions on a drive, 5 percent as built. See *docd*(8).

# WHEN IT CANNOT BE READ OR WRITTEN

```
fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Packing>, DocumentError> {
    let words = std::str::from_utf8(bytes).map_err(|_| DocumentError::damaged())?;
```

_DocumentError::damaged_(), _DocumentError::newer_version_()
	The sentences most apps need.

_DocumentError::new_(_reason_)
	One of the app's own.

*.fix(*_command_*)*
	A command of the app that puts it right. Its button stands in the
	message.

	Said again, it offers another beside the first.

A file that could be read in part gives _Loaded::new(..)_ with *.lossy(true)*.
It shows, and is written over only when the person presses Save. With
*.only_to_read(*_reason_*)* it is never written over: Save asks for another file.

# FILES OF THE SYSTEM

A file that belongs to the system opens like any other. A bar says that saving
asks for an administrator, and Save shows the system's own question. The app
never has an administrator's rights. Such a file is not saved by itself.

Some files are read by a program that can say whether it takes them.
_system_file_ names it:

```
fn system_file(&self) -> Option<SystemFile> {
    self.is_sent.then(|| {
        SystemFile::new()
            .checked_by(FileCheck::Service("post".into()))
            .then(t!("letter-goes-out"))
            .command("service reload post")
    })
}
```

DukUI has the program look at the document before each save. Where it finds a
mistake the person is asked, and *Doc::mistakes* has what it said, of which
_DocChange::Checked_ tells. After the save a bar says what is still to be done,
offers the command for it, and can put the file back as it was.

# LARGE DOCUMENTS AND FOLDERS

_read_from_ and _write_to_ take the place of _read_ and _write_ for a document
that should not be in memory twice: they have a reader and a writer, and
_write_to_ also has the file that the document was read from or written to
last, to copy from, if no other program changed it since. _read_ takes files of
up to 1 GiB.

A kind marked *.package()* is a folder that people see as one file, such as a
project with its pictures. It has _read_package_ and _write_package_, which read
and write the files in it by name. *PackageWriter::keep* takes over one that did
not change, so a save writes only what did.

# STARTING

An app that is started without a file begins with a new document. With a start
page it shows the documents opened last, and buttons for a new one and for the
others:

```
packing().start_page(|| Window::new(StartPage::new()).size(640.0, 380.0))
```

*recent_documents*() gives the same list to a page of the app's own, which opens
one with *cx.open_document* and a new one with *cx.new_document*.

An app is offered for files of other apps, under Open with, once its
*bundle.toml*(5) names their types under *opens*.

# TESTING

```
let mut app = TestApp::new(packing());
let file = app.open_document("lake.packing", "Tent");
app.click(Role::CheckBox, "Tent");
assert_eq!(app.window(0).doc_state(), DocState::Edited);
app.advance(Duration::from_secs(3));
assert_eq!(file.bytes(), b"[x] Tent");
```

_TestApp::open_document_ makes a file and opens it as the person would. Writing
to the _TestFile_ it gives is what another program does. *save_when_asked* has
the person choose to save by hand, *keep_hourly_version* gives the file an
earlier version of the computer's, *keep_no_versions* has the person turn
earlier versions off, and *never_saved* lists the drafts. A component can be tested alone with _Doc::new_, which is saved nowhere.

# SEE ALSO

*dukovo*(1), *bundle.toml*(5), *documents.json*(5), *dukui*(7),
*dukui-print*(7), *docd*(8)
