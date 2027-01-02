<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Files

A `FileRef` is the right to one file, or to a folder and everything in it.
An app gets one from a file chooser, a drop, a paste or a launch. It follows
the file rather than the path, so a file that another program renames in its
folder is still the same file.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:chooser}}
```

## Choosers

`cx.choose_file`, `cx.save_file` and `cx.choose_folder` ask the person, and
send the answer back as a command. `None` means the person canceled.
`FileRequest::open()` answers with one `FileRef`, and with a list after
`.multiple()`. `.kinds(..)` shows files of those kinds, though the person
may still pick "All files". `FileRequest::save(name)` offers a name, and
replacing a file is asked first. `.beside(&file)` begins in the folder of a
file that the app has, and else a chooser begins where the person chose last.
`FolderRequest::new()` gives the right to a folder and all that is in it. An app
that changes nothing there asks with `.read_only()`: the chooser tells the person
so, and the app gets no more.

A chooser does not open for a command that a client or a web page began: the
answer is `None` at once.

On Dukovo's desktop the chooser is a small Atlas over the app's window, which
shows all of the person's files, also for an app in a sandbox. The app gets
what the person chose there and learns nothing else. It may change the file,
and finds it again after a restart by its token, until the person takes it back
in Settings. Without a desktop, and for a program that runs as root, DukUI's own
dialog opens, and shows what the app can see.

A name that stands in a file may be somebody else's: a million letters, or a
mark that turns the words around it. `dukui::text::safe_name(name, 40)` gives
what can be shown of it and kept, at most 40 letters, or `None` if that is
nothing.

## Read and write

Calls that read the disk are async, for tasks. Each has a blocking twin,
such as `read_blocking`, for work on the blocking pool. A `view` or a `run`
calls neither.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:add_line}}
```

`write` writes a new copy beside the file and renames it into place, so a
failed write leaves the old file as it was. `read` takes files of up to
1 GiB. `read_part` reads some of a file's bytes, for one that
is too large to hold, or for what was added to a log. Read a video in parts
through `open`, which gives a `FileHandle`, and flush it before relying on
what you wrote.

## Files of the system's

A person may open a file that only an administrator changes, such as a service's.
`file.saving()` tells an app how a file is saved, so that it can say so before anybody types:

- `Freely`: `write` saves it.
- `AsAdministrator`: `cx.save_as_administrator` asks for one.
- `NotAdministrator`: the person is none. Offer to save a copy.
- `Never(why)`: nobody saves it so. `why.reason()` is the sentence for the person, and says where a
  link leads.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/files/system.rs:FileCheck}}
```

- Dukovo asks, on a screen of its own, and says how many lines change. The app says nothing there.
  It never learns the password.
- The app must have read the whole file with `read`. If another program changed it since, the
  answer is `NotSaved::Changed`, and the file stays as it is.
- The owner, the rights and the access list of the file stay as they were.
- `cx.undo_as_administrator` puts back what was there, and asks again. Dukovo keeps the last few
  saves until the person signs out.
- `cx.check_file` has the program that reads such a file look for mistakes:
  `FileCheck::Service(name)` or `FileCheck::Sshd`. Each comes with its line, where the program knows
  it. A mistake keeps nothing from being saved: the app decides.
- An app whose question was closed three times within 10 minutes asks no more for a while:
  `NotSaved::Busy`. One that goes because its task was canceled counts too.
- None of it happens in a command that a client or a web page began. The answer is
  `NotSaved::NotAllowed`.

In a test, `file.is_saved_by(FileSaving::AsAdministrator)` makes a file one of the system's.
`app.administrator_question()` is what the person is asked, with the text, and
`app.answer_administrator(Ok(()))` says yes: the file is written. `Err(NotSaved::Canceled)` is a no.
`app.check_question()` and `app.answer_check(Ok(mistakes))` stand in for the program that checks.

## Folders

`children` gives a folder's files one at a time. A file that cannot be read
gives its error and the rest follow.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:pictures}}
```

`create`, `create_folder`, `child`, `rename` and `delete` work under a
folder's right. None reaches outside the folder: a `RelativePath` has no
`..`, and a link that leads out is refused. A file that the person handed
over alone cannot be renamed or deleted.

## Follow a file

`watch(file, make)` in a component's `subscriptions` tells it what becomes of a
file, or of the names in a folder, whichever program did it. Look again at
`Changed`, take the file that comes with `Renamed`, and say so at `Removed`.
What changed since the app last read the file comes first.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/files/folder.rs:FileChange}}
```

A window whose document is a file needs none of this: it follows its file
[by itself](dukui-documents.md).

## Follow a folder with all in it

`watch_tree(folder, leave_out, make)` tells a component what changes anywhere
below a folder, for an app that shows a whole tree of them, such as a project's
sources. Give `leave_out` what the app does not show, as a build's output: it
is not watched, which leaves room for the rest.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:watch_tree}}
```

The changes come gathered, as paths within the folder. `Path` names a file or
folder that differs. `Again` asks to read a folder anew, which comes first and
whenever changes were lost. `Unwatched` names a folder that has no watch, as
the system had no room for one: read it again when it matters, such as when the
window gets the focus, until `Again` names it. `Gone` says that the folder
itself is no longer where it was, and is the last. A file that a program keeps
open and writes to is named too, once a second while it does. A change that
another computer makes on a network drive is not told.

## Show a file in its folder

`cx.show_in_folder(&file)` opens Atlas at the folder that the file is in, with
the file chosen there. A folder is shown the same way, in the folder around it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:show}}
```

Atlas opens over the person's work, so only the person has it opened: a press,
a key or a menu shows the file, while a timer's command or an AI client's does
nothing.

An app in a sandbox can show what the person handed to it and nothing else, one
file at a time and only while the person works in the app. It
learns neither where that is nor what lies beside it. A file that the app keeps
for itself is in no folder of the person's: a note at the foot of the window
then says that it cannot be shown. In a test, `shown_in_folders()` gives what
the app showed.

## Keep a file for later

`keep` gives a `FileToken`, which serde stores, and `open` gives the file
back in a later session. To name the window that shows a file in
`Restore::name`, use the token's `window_name()`: printing a token gives the
file's name alone, which two files may share.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:reopen}}
```

## Work inside a folder

A `FileRef` to a folder is enough to read and write what is in it. A tool that
starts other programs there, follows links or takes locks needs the folder where
everybody has it. `FolderRequest::new().in_place()` asks for that, and then
`folder.path()` is the folder's own path, for `std::fs` and for each program
that the app starts.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/works_in.rs:app}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-works-in.ftl}}
```

Name the permission in `bundle.toml`. A person reads your sentence as they
install the app, and is asked about each folder in the chooser:

```toml
[permissions]
"files.in-place" = "Works on your projects."
```

- The chooser says that what the app changes there can run later, in the
  system's words. A title of yours does not show there.
- It refuses some folders and says why: the whole home, one with keys in it or
  with files that programs start from, one that belongs to the system or to
  another app, one on a drive or on another computer, and one that is reached by
  a link. Sockets in the folder cannot be connected to.
- Store the token of the folder. At the next start `open` has the system look
  through the folder again, which may take seconds, and has it there. Nobody is
  asked. `FileErrorKind::Gone` says that the folder was moved, or that the person
  took it back. Any other error is one to show, and the token stays good.
- `cx.give_back(&folder)` gives the folder back: its token opens nothing from
  then on. Once the app has closed, the folder is out of its reach, and off the
  list in Settings.
- An app that is started at a terminal gets no folder this way.

An app that works inside a folder can change everything in it. When you build
there, open a terminal there or use Git there, you may run what it wrote. Tell
people to choose the folder of one project, not the folder that holds all of
them. A folder that a person takes back is out of the app's reach once the app
has closed: Dukovo closes it, with all that it started. What it copied before,
it has. A program that the app starts has the folder too. One that needs less
[gets less](dukui-children.md).

A test answers the chooser as for any folder. `app.take_back(path)` plays the
person in Settings, and `app.has_given_back(path)` says what the app gave back.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/works_in.rs:test}}
```

## Files from other programs

A target that takes `DataKind::Files` gets the files that the person drops on it
from Atlas, the desktop or another app, and `cx.clipboard()` those that they
copied. They come to be read, or to be changed too if the person holds Alt as
they drop.

An app gives files away the same way: `DragData::files` in a drag, and
`ClipboardData::files` for the clipboard. It can only give what it has itself.

## Open files and links

A person starts an app with a file by opening the file. `.opens_files` gives
each file a window, and with `.unique(file)` a file that is open already
comes forward. `.on_open` sends the rest, or everything without
`.opens_files`, as one command that holds an `Opened`, with its `files()`
and `links()`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:open}}
```

`.opens_links(open)` gives a window to each link that `open` returns one for, as for a page of
the app that has a window of its own. It is called once for each kind of window.
`.opens_together(open)` gives one window to all the files and links of one request that `open`
returns one for, as for pictures that are looked at one after the other. Arguments that begin with
`-` are the app's own, from `std::env::args_os`; after `--` everything is a file.
`.opens_files_at(open)` does as `.opens_files` for an app that shows text, and gives `open` the line
that `--line N` names, so that another program can lead to a line of a file.

A link does not say on its own who sent it, and any page or message can hold one. So the command
of `.on_open` runs with the origin of who had it opened, which `cx.origin()` tells. It is
`Origin::Person` when a press of the person's led to it, in another app, on the desktop or in a
terminal; `Origin::Client` when an AI client had another app open it; and `Origin::App` when
another app opened it by itself, and its window then opens behind the person's work. `Opened::sender()`
names that app. The system says all of this, and the app that sends the link cannot. Show what a
link asks for, and let the person decide before anything is deleted, sent or paid. A test sends one
with `app.open_link(address, origin)` or `app.open_link_from(app, address, origin)`.

Files that start the app come as soon as its window has started, which can be before a model has
read what it keeps on the disk: `ready()` holds back scripts and AI clients, and not what the
person opens. Where the files need that model, keep them in the state and take them once a
subscription to `changes(&self.shelf, ..)` tells that the model has it.

The app says in its `bundle.toml` which files those are. Then it is one of
the apps under **Open with** in Atlas, and a person can have it open such
files always:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/opens.toml:opens}}
```

`role` is `"edit"` for an app that changes the files and `"view"` for one
that only shows them. A kind of file that only this app has goes into
`[[types]]`, and links into an item of `opens` with `schemes`; see
bundle.toml(5). An app can be tried with any file, whatever it says here, and
it needs no permission for a file that a person opens with it.

An app can also have up to four lines of its own in the menu of files, for one thing that it does
with them:

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/file_actions.toml:file_actions}}
```

The person reads the line in their language where `translations.LANGUAGE.entries` has
`file_actions.count`.

With `folders = [".git"]` the line is only where a folder holds that entry, itself or one above
it: in the menu of such a folder, and of the files of its `types` that lie in one. It needs no
`types` if it is for folders alone.

Atlas and the desktop show the line where it is for every file chosen. The app starts with
`arguments` before the files, and gets them as it gets those that it opens. The person can take the
lines out of their menu.

An app is one process: a second launch hands its files and links to the one that runs, and ends.
With neither, it opens a new window, or brings forward the one window of a `.single_window()` app.
`.launch_and_wait()` instead of `.launch()` returns only once the windows of its files are closed,
wherever they opened: an editor calls it for a `--wait` of its own, and can then be the `EDITOR` of
Git.

A link is at most 8192 bytes and has no line end, space or invisible character, and none holds
code, as `javascript:` does: what breaks this reaches no app. `cx.open_url` hands the address to
the system, which starts the app whose manifest names its scheme, while the person is in your app
and at most once a second. The system's own schemes, `settings:`, `manual:` and `file:` among them,
no app sends another.

In a test, `app.open_files([&file])` and `app.open_link(address, Origin::Person)` play the person,
and start the app where nothing did before. `app.launch_again()` is a launch with neither.
A document is read while its window shows already: `app.settle()` waits until it is there.

## Documents

An app whose windows are files, as a text editor's are, does not do all this
by hand. It says how its document becomes the bytes of a file and back, and
DukUI has the rest: a window for each, the File menu, saving by itself,
drafts, earlier versions and printing.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/documents.rs:app}}
```

[Documents](dukui-documents.md) makes one step by step, and
`dukovo new --from markdown` starts from a whole app of this kind.

## Pictures

`image(ImageSource::file(&file), description)` shows a picture from a file,
decoded at the size it is shown, so that a folder of large photos does not
fill memory. The description is what a screen reader says in its place.
Every `image` takes one.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:image}}
```

`ImageSource::url(address)` shows a picture from the web. DukUI fetches it, so
an app writes no request for an avatar or a cover:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:web}}
```

- The app's manifest asks for `network.outbound`. Without it the picture's
  place says that the app may not use the network, and the log names the
  permission.
- Only `https`, and only addresses on the internet: a name that leads to the
  computer or to the person's own network is refused, at each redirect too.
- PNG, JPEG, GIF and WebP, 8 MiB at most, decoded at 2048 pixels a side at
  most. A picture that moves shows its first frame.
- It is fetched once, when a view first shows it, and kept in the app's cache
  of pictures in memory. Nothing is kept on the disk. Where a page has more
  pictures than the cache holds, those on screen are kept no larger than about
  twice the place they show in.
- Six are fetched at once, and each has a minute to come.
- No cookie and no referrer is sent. The server still learns the address of the
  person's network and when the picture was fetched, and by an address made for
  one reader (`cover.png?reader=ada`) who that is. An app that shows what others
  wrote asks the person first, as `rich_text` does with
  `.remote_pictures(RemotePictures::Ask)`.

Give a failed picture its own element with `.failed(..)`, and
`retry_button` in it to fetch again. In a test no picture reaches a network:
`app.set_web_picture(address, bytes)` gives the bytes, and
`app.take_asked_web_pictures()` says which addresses the app asked for, so that
a test can hold that there are none before the person said yes.

## Errors

Every call fails with a `FileError`. Its `kind()` is for your code, and
`reason()` is a sentence for the person, ready for an `info_bar`. Keep the
error in your state, show it beside what failed, and clear it when the next try
works.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:error}}
```

## Testing

`test_folder()` gives a folder of the test's own, removed when the test
ends. `folder.file(path, bytes)` makes a file that the test can change as
another program would. `answer_file_chooser` picks files in the open
chooser, and `cancel_file_chooser` closes it. This test presses the buttons as a
person does and then reads the file from disk.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/files.rs:test}}
```

## Troubleshooting

- A chooser does not appear: a client or a web page began the command, or
  the window already has a chooser open.
- A file cannot be renamed: the person handed over the file alone. Ask for
  its folder with `cx.choose_folder`.
- A kind of your own is not selected in the chooser: no file name gives it.
  The chooser then starts at "All files".
