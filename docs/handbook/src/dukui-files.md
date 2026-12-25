<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Files in DukUI apps

A `FileRef` is the right to one file, or to a folder and everything in
it. An app gets one from a drop or a paste, from a folder it was given,
or, for files of its own, from `FileRef::at`. It follows the file rather
than the path, so a file that another program renames in its folder is
still the same file.

Calls that read the disk are async, for tasks. Each has a blocking twin,
such as `read_blocking`, for a closure on the blocking pool. A `view` or
a `run` calls neither: it may use `name`, `kind` and `path_of`, which
read nothing.

## Read and write

```rust
use dukui::prelude::*;

/// Puts `line` on the end of a text file, keeping the file whole if the
/// disk fills up on the way.
async fn add_line(file: FileRef, line: String) -> Result<(), FileError> {
    let mut bytes = file.read().await?;
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    file.write(bytes).await
}
```

`read` takes files of up to 1 GiB. A video, a disk image or a long log
is read in parts through `open`, which gives a `FileHandle` for tokio's
`AsyncRead`, `AsyncSeek` and `AsyncWrite`. Flush a handle before relying
on what was written through it.

`write` writes a new copy beside the file and renames it into place, so
a failed write leaves the old file as it was.

## Folders

`children` gives a folder's files one at a time. A file that cannot be
read gives its error and the rest follow.

```rust
use dukui::prelude::*;
use dukui::{Files, RelativePath};

async fn pictures(folder: FileRef) -> Vec<RelativePath> {
    let mut found = Vec::new();
    let mut files: Files = folder.children();
    while let Some(file) = files.next().await {
        let Ok(file) = file else { continue };
        if file.kind().is(FileKind::Image)
            && let Some(path) = folder.path_of(&file)
        {
            found.push(path);
        }
    }
    found
}
```

`create`, `create_folder`, `child`, `rename` and `delete` work under a
folder's right. None of them reaches outside the folder: a
`RelativePath` has no `..`, and a link that leads out is refused. A file
the person handed over alone cannot be renamed or deleted.

## Keep a file for later

`keep` gives a `FileToken`, which serde stores, and `open` gives the
file back in a later session. For the lasting name of a window that shows
the file (`Restore::name`), use the token's `window_name()`: printing a
token gives the file's name alone, which two files may share.

```rust
use dukui::prelude::*;

async fn reopen(recent: Vec<FileToken>) -> Vec<FileRef> {
    let mut found = Vec::new();
    for token in recent {
        if let Ok(file) = token.open().await {
            found.push(file);
        }
    }
    found
}
```

## Choosers

`cx.choose_file`, `cx.save_file` and `cx.choose_folder` ask the person
for a file or a folder, and send the answer back as a command. `None`
means the person canceled.

```rust
use dukui::prelude::*;

#[derive(Commands)]
enum EditorCommand {
    /// Opens text files.
    Open,
    #[command(internal)]
    OpenChosen(Option<Vec<FileRef>>),
}

struct Editor {
    files: Vec<FileRef>,
}

impl Component for Editor {
    type Command = EditorCommand;

    fn view(&self) -> Element<EditorCommand> {
        button(EditorCommand::Open).into_element()
    }

    fn run(&mut self, command: EditorCommand, cx: &mut Cx<Editor>) {
        match command {
            EditorCommand::Open => cx.choose_file(
                FileRequest::open()
                    .kinds([FileKind::Text, FileKind::Markdown])
                    .multiple(),
                EditorCommand::OpenChosen,
            ),
            EditorCommand::OpenChosen(Some(files)) => self.files = files,
            EditorCommand::OpenChosen(None) => {}
        }
    }
}
```

- `FileRequest::open()` answers with one `FileRef`, and with a list after
  `.multiple()`. `.kinds(..)` shows only files of those kinds, and
  `.title(..)` names the dialog. When opening, the person may still pick
  "All files", and the dialog starts there if no file name gives one of
  the kinds asked for, as with a kind of the app's own.
- `FileRequest::save(name)` offers a name. The answer names a file that
  the app's own write makes; replacing a file that is there is asked
  first.
- `FolderRequest::new()` asks for a folder, and the answer is the right to
  everything in it.

On Dukovo's desktop the chooser is a small Atlas over the app's window, which shows
all of the person's files also for an app in a sandbox. The app gets what the
person chose there and learns nothing else. It may change the file, and finds it
again after a restart by its token, until the person takes it back in Settings.
Without a desktop, and for a program
that runs as root, DukUI's own dialog opens, and shows what the app can see. A
chooser never opens for a command that a client or a web page began: the answer is
`None` at once. A window has one chooser at a time.

A test answers the open chooser with `app.answer_file_chooser([path])`, or
cancels it with `app.cancel_file_chooser()`. `app.set_home(folder)` gives
the dialog a home folder of the test's own.

## Files from other programs

A target that takes `DataKind::Files` gets the files that the person drops on it
from Atlas, the desktop or another app, and `cx.clipboard()` those that they
copied. They come to be read, or to be changed too if the person holds Alt as
they drop.

An app gives files away the same way: `DragData::files` in a drag, and
`ClipboardData::files` for the clipboard. It can only give what it has itself.

## Open files and links

A person starts an app with a file by opening the file, or with
`bundle run org.example.editor plans.txt`. An app that says how gets
them:

```rust
use dukui::prelude::*;
use dukui::Opened;

fn main() -> dukui::Result {
    App::new("org.example.editor")
        .window(|| Editor::empty())
        .opens_files(|file| Window::new(Editor::of(file.clone())).unique(file))
        .on_open(EditorCommand::Opened)
        .launch()
}
```

- `.opens_files(open)` gives each file a window. With `.unique(file)`, as
  here, a file that is open already comes forward, also after the app
  saved it. A window that `Restore` brought back is still the file's.
- `.opens_links(open)` gives a window to each link that `open` returns one
  for, as for a page of the app that has a window of its own. It is called
  once for each kind of window.
- `.on_open(make)` sends the rest, or everything without the other
  two, as one command that holds an `Opened`: its `files()`
  and `links()`. It goes to the window the person used last whose
  component takes the command, or to a model.
- Arguments that begin with `-` are the app's own, from
  `std::env::args_os`. After `--` everything is a file.

The app says in its `bundle.toml` which files those are. Then it is one of
the apps under **Open with** in Atlas, and a person can have it open such
files always:

```toml
[[opens]]
types = ["text/markdown", "text/plain"]
role = "edit"
```

`role` is `"edit"` for an app that changes the files and `"view"` for one
that only shows them. A kind of file that only this app has goes into
`[[types]]`, and links into an item of `opens` with `schemes`; see
bundle.toml(5). An app can be tried with any file, whatever it says here, and
it needs no permission for a file that a person opens with it.

An app is one process. A second launch hands its files and links to the
one that runs and ends. With neither, it opens a new window, or brings
forward the one window of a `.single_window()` app.

A test opens files with `app.open_files([&file])` and a link with
`app.open_link(address, Origin::Person)`. Before anything else, they start
the app with them. `app.launch_again()` is a launch with neither.

## Pictures

`image(ImageSource::file(&file), description)` shows a picture from a
file, decoded at the size it is shown.

## Errors

Every call fails with a `FileError`. Its `kind()` is for the app's code,
and its reason is a sentence for the person, so `info_bar` and `t!` take
the error as it is.

## Tests

`app.test_folder()` gives a folder of the test's own, removed when the
test ends. `folder.file(path, bytes)` makes a file, whose `write`,
`rename` and `remove` change it as another program would, and
`dukui::testing::file_ref(path)` hands it to the app. A file's modified
time is the test clock's.
