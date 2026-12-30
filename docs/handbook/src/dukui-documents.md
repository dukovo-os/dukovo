<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Documents

An app that a person makes something in, such as a letter, a drawing or a
list, says what its document is and how it becomes the bytes of a file.
DukUI does the rest: a window for each document, the File menu, saving by
itself, drafts of what has no name yet, earlier versions, and what to do when
another program changes the file or the computer stops.

`dukovo new --from markdown` starts from a whole app of this kind. This page
makes a small one, a list of what to pack.

## The document

`Document` is a trait on a type of your own. `Default` is a new document with
nothing in it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:document}}
```

- `reads` and `writes` are the kinds of files that it opens, and those it can
  be saved as, its own first. `.lossy()` marks a kind that cannot hold all
  that a document can, and `fits` says whether it holds this one. If it does
  not, nothing is written until the person says so.
- `read` and `write` run on another thread. DukUI saves a copy while the
  person goes on, so what is large belongs in something that shares its
  memory: a `TextDocument`, an `Image` or an `Arc`.
- `begins_with` and `summary` tell one document without a name from another.
- `print_job` is what Print prints ([Printing](dukui-printing.md)).

## Its window

The app's component shows one document, which it holds as a `Doc`. `get()`
reads it, and `edit()` changes it. A change without a `cx.undo` of its own can
be undone as well, since DukUI keeps the document from before it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:window}}
```

`doc_changes` tells the component that the document changed without it: its
file was read again, or the person took an earlier version back. Here it puts
the chosen row right.

The app opens such a window for each document:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:app}}
```

## What the person has

`menu::file!` has New, Open, Open recent, Save, Save as, Export, Move to,
Revert to, Print and Close without a line of yours. The title is the
document's name, with a dot before it while the file is behind the window. A
press on it opens a small sheet to rename the file, to find its folder and to
look at earlier versions.

A document is written two seconds after the person pauses. In Settings, Apps,
Documents they can choose to save when they press Save instead. What is in no
file goes to a draft, so each window comes back with what it had after the app
or the computer stopped.

A bar under the menus says what is in the way of saving, and what can be done:
another program changed the file as well, the file is in the Trash, the drive
was taken out or is full. A person who keeps both versions gets a second file
beside the first. An app in a sandbox has no place beside a file that was handed
over by itself, so there they are asked where to save it, beginning in the
folder of the first.

Versions from before are kept as the person works, on the drive that the
document is on. `keeps_versions` says no for a document that must leave no
copies, such as a file of passwords.

## A file that a program reads

An app may open a file of the system's. A bar says that saving asks for an
administrator, and the system asks: the app itself never has those rights. If
the file is one that a program of Dukovo's reads, such as the settings of a
service, `system_file` names the program. It looks at the document before each
save, and the person decides about what it cannot use:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/files/letters.rs:SystemFile}}
```

## A start page

An app begins with a new document. With a start page it shows the documents
opened last, and a button for a new one:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:start}}
```

## In a test

`open_document` makes a file and opens it as the person would. Writing to the
`TestFile` it gives is what another program does.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:test}}
```

## Troubleshooting

- The app stops and says that the document "is read while its own command
  runs": the guard of an `edit()` was still held. It lasts to the end of its
  statement unless it is given a name.
- A document is never saved by itself: `fits` says no for its kind, or the
  person chose to save by hand. `Doc::state` says what stands in the way.
- The app is not offered for a file under Open with: its `bundle.toml` does
  not name the file's type under `opens`.

dukui-documents(7) has the rest: large documents, folders that people see as
one file, and errors that a command of the app puts right.
