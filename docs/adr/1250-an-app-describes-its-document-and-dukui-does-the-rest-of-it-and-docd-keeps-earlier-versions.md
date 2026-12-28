<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1250. An app describes its document, DukUI does the rest of it, and docd keeps earlier versions

- Status: Accepted
- Date: 2026-12-24

## Context

Most apps that a person makes something in have the same second half: they
open a file and save it, notice that another program changed it, ask before
a window closes, keep what was not saved through a crash, and print. Each
app that writes this half anew writes some of it wrong, and what goes wrong
is the person's work. No two of them do it alike either, so a person learns
for each app when it is safe to close it.

A file that is saved over is gone. An app that saves by itself, as people
expect today, makes that worse: a mistake is on the disk two seconds after
it was made. So saving by itself needs a past to go back to, one that is
there whichever app wrote the file, that stands on the drive with the file,
and that a confined app cannot read of another.

## Decision

- **An app says what its document is, and nothing of files.** `Document`
  has the kinds it reads and writes, how bytes become a value and a value
  bytes, and a few answers about it: how it is saved, whether versions of
  it may be kept, what it begins with and how much it holds, what Print
  prints. `App::documents(make)` gives a window for each document, and
  DukUI has all else: the File menu's lines, the title with its sheet, the
  bars, the questions, the drafts, the start page.
- **A `Doc<T>` is a handle to a model** (`Shared`), so that tasks, undo,
  the recording and the rule for when a view is built again hold for a
  document without a second machinery. It is read with `get()` and changed
  with `edit()`, which gives a guard. It is no `Deref` to the value: a
  handle that is shared cannot give a plain reference without unsafe code
  or without keeping each value there was.
- **The window of a document is DukUI's, with the app's component in it.**
  What stands under the app's command bar, over its content or in place of
  it is put there by the window. The app's component does not know that it
  is saved, printed or shown as it was yesterday.
- **A document is always somewhere on the disk.** Two seconds after the
  person pauses, and every thirty while they do not, it is written to its
  file. One with no name, one that is saved when the person says so and one
  whose file is in the way go to a draft in the app's own data, which goes
  once a file holds the same. After a crash each window comes back with
  what its draft has, and says why it is back. A draft notes what the file
  will be just before the file is written, so that a crash between that and
  the end of the draft makes no conflict of a document with itself.
- **A file is written beside the old one and takes its place**, after what
  it held was compared with what the app read last. If another program
  changed it, nothing is written, and the person has three answers, none
  of which loses either: theirs, the other's, both. Theirs is written over
  what they were shown, and over nothing that came later. Both is a second
  file beside the first, or where the person says, for an app in a sandbox
  that has the file and not its folder (ADR 1225). A file that is gone, or
  has another name, is not made again unasked: Save writes it where it
  was, and asks where to if it is in the Trash. A package is compared
  member by member, since a change within one shows nowhere else.
- **What the file is after a write is asked by the path that the app has.**
  A drive rounds the time of a file or gives it another number, and docd
  copies what an app in a sandbox saves. So the file at the path is taken for
  the document's own if it holds what was written, and the next write compares
  with what the system says of it there. The number of a file that docd serves
  counts for nothing, since each docd gives its own. Where the disk does not
  say that the new file is there after a power cut, the draft stays, and the
  file is written again after a while.
- **Nothing is lost without the person knowing.** What they leave out of a
  file becomes a version first. Where none can be kept, the window says so
  and why, and does it as they say it again. What the file's kind cannot
  hold, what could not be read of the file, and what is wrong with the file
  itself are kept apart, so that an answer to one is none to another, and a
  draft remembers what the file alone does not tell, such as that the file
  has an old encoding, which cannot spell all of the text. The file keeps it
  until the person presses Save.
- **A window that closes because the app ends waits for its last write**,
  and for the one after it if the person typed meanwhile. It closes once
  the file or the draft has all of the document, and asks where neither
  takes it, or where the document must leave no copies.
- **docd keeps the earlier versions of documents, on the drive that each is
  on.** An app asks for a copy of the file as it is on the disk, and is
  answered once the copy is written out. It never sees where versions are:
  it asks for the list, and for a descriptor of one to read. The folder is
  the person's alone, at the place that the Trash's rule gives
  (`~/.local/share/versions` for the drive of the home, `.Versions-NUMBER`
  at the top of any other), with a folder for each document and in it a
  list and a file for each version.
- **What docd promised is there whole after a crash at any moment.** A
  version is copied under the name of a part, written out, given its number
  and only then listed, and the list is written beside the old one, which
  it replaces; what goes is taken off the list first. What is not listed
  was promised to nobody and is removed. A drive with FAT can lose both lists
  as one replaces the other. So a document without a list loses nothing: its
  list is the one that was to be the new one, or is made of the files and of
  what docd remembers of them, each time that it is needed until it can be
  written. Only a list that was renamed to `index.gone` says that all of the
  document goes.
- **What a file holds does not make it an app's.** If nothing but the content
  says of which file some versions are, a program outside a sandbox gets them
  for a file that holds what the newest one does, and a confined app gets none.
  Nobody knows who kept them, so they have a keeper of their own
  (`Keeper::Found`), and Settings counts and clears them apart. It is written as
  an app without an ID, which a docd that does not know of it counts and clears
  as well.
- **A store is read once, whoever made it.** What is no document in it is
  left alone, and one whose lists would take too much memory counts as one
  that cannot be read.
- **A document is known by its path, or else by its number on the drive and
  the time it was made.** A program that saves over it, renames it or moves
  it leaves it its versions. docd takes them along with what it moves
  itself, also to another drive, and removes them with what is deleted for
  good.
- **Versions thin out as they get older.** All of a day stay, one an hour
  for a week, one a day for a month and one a week after that, the newest
  of each span. Those of a document take ten times its size at the most,
  and those of an app 5 % of the drive, or what the person chose. Within a
  document the versions of the app that keeps one more go first, so that no
  app pushes out what others kept. Which
  version is newer goes by its number, and how old it is by a clock that
  was set, so a clock that is wrong makes none go.
- **A file is moved and renamed for an app by docd**, as a job like any
  other, so that it can be undone. The app may write to the file again once
  it is there, and a question that the job would have for the person is a
  refusal to the app.
- **What the person chooses is one file, documents.json(5), and docd tells
  it.** A confined app cannot read the person's settings, and should not:
  it asks docd, as its first window opens and as the person comes back to
  it. In the same visit it gives the list of its drafts, which Settings
  shows, and hears which of them the person deleted there.
- **The title is a way into the document.** A window whose document has a
  file says to the window server that its title opens something
  (`dukovo_title_bar_v1`, version 5). The frame draws an arrow after it,
  and tells the program of a press on it that did not move the window, once
  it is no double click, which maximizes. A press that raises the window is
  none either. The
  dot of unsaved changes stands before the title of every edited window,
  as well as on its close button, and the taskbar's preview says it in
  words.
- **What is printed is drawn as pages, once.** A `PrintJob` draws on a page
  with DukUI's own text and paint; the preview, the printer and the PDF are
  made from the same drawing. `dukui-pdf` writes a tagged file whose words
  can be searched, copied and read aloud.

## Alternatives

- **A library of helpers for files**, which an app calls where it needs
  them. That is what other toolkits have, and why their apps differ: the
  help is there, and which of it is used, and when, is each app's.
- **Each app keeps its own versions.** Every app would thin them out in its
  own way, none could follow a file that is moved, and they would be gone
  with the app's data.
- **Snapshots of the whole drive.** They keep what nobody asked for, not
  every filesystem has them, and none has one of the moment before the
  first change. The computer's own hourly copies can come into the same
  list later (`Keeper::Computer`).
- **All versions in the home.** Those of a stick would be on another
  computer than the stick, and a large document would be copied from drive
  to drive for each version.
- **Copies in the folder of the document.** The person would see them, send
  them along and throw them away.
- **The person's choices in the app's environment, or pushed to it by the
  window server**, as the formats of dates are. They would be known a
  moment earlier. Neither knows what documents are, and the drafts' list
  needs the way to docd in any case.

## Consequences

- An editor of text files is a value, two functions and a view.
- On a drive that can share data between files a version takes no room and
  no time. On others it is a copy, for which there has to be room for the
  document twice over.
- One write runs at a time. While a file server does not answer, what is
  typed meanwhile is in the window alone, and in no draft.
- What is written beside a file is another file. It gets the old one's
  permissions, its group, its access list and its owner as far as the writer
  may give them, and where the group cannot stay, it may do no more than
  everyone. The `user.*` attributes stay behind, unless docd saves it, as
  for every app in a sandbox. A file in a folder where nothing new can be
  made is written by docd alone.
- A file with two names is saved under the one that it was opened by. The
  other name keeps the file as it was.
- A file that another program deletes cannot be told from one that it moved
  to where docd does not see it. Its versions are kept, are nobody's, and
  go by their age and the room.
- A program that renames a document and puts a new file in its place at
  once, before docd keeps anything of either, leaves the versions to the
  new file, as saving over it does.
- The versions of an app go 30 days after the app, so that one that is
  installed again finds them.
- What a title opens comes half a second after the press, the time in which
  a second would make a double click.
- A choice in Settings reaches a window beside it when the person goes back
  to the app, not at once.
- A kind of document that must leave no copies says so, and has neither
  versions nor drafts after its window closed. The app then does not end
  over changes that are in no file before the person has answered.
