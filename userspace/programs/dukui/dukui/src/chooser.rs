// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plain file and folder choosers (section 20.6 of the design, ADR
//! 1042): what `cx.choose_file`, `cx.save_file` and `cx.choose_folder` ask
//! for, and the dialog that answers them until the system's file portal
//! does.
//!
//! The dialog is a component of DukUI's own (`component`), which the
//! runtime keeps for the asking window as a part of no component
//! (`runtime/chooser.rs`) and the host shows as an attached modal dialog
//! (`host/dock.rs`). Folders are read on the blocking pool (`listing`).
//! When a chooser does not open, look in the log for the line that names a
//! client's or a page's chain; when it shows the wrong folder, compare
//! `Choosers::last_folder` and `Choosers::home`.

mod component;
mod listing;

use std::marker::PhantomData;

pub(crate) use component::{Chooser, Cmd, Mode, Setup, kind_name};

use crate::file::{FileKind, FileRef};
use crate::text::Text;

/// A request to open one file, the default kind of [`FileRequest`].
#[derive(Clone, Copy, Debug)]
pub struct OpenOne;

/// A request to open any number of files.
#[derive(Clone, Copy, Debug)]
pub struct OpenMany;

/// A request for a name and a place to save.
#[derive(Clone, Copy, Debug)]
pub struct SaveAs;

/// What a file chooser is asked for: `FileRequest::open()`, which
/// `.multiple()` lets pick several, or `FileRequest::save(name)`.
///
/// ```
/// use dukui::prelude::*;
///
/// #[derive(Commands)]
/// enum EditorCommand {
///     #[command(internal)]
///     Open,
///     #[command(internal)]
///     OpenChosen(Option<Vec<FileRef>>),
/// }
///
/// struct Editor {
///     files: Vec<FileRef>,
/// }
///
/// impl Component for Editor {
///     type Command = EditorCommand;
///
///     fn view(&self) -> Element<EditorCommand> {
///         button(EditorCommand::Open).into_element()
///     }
///
///     fn run(&mut self, command: EditorCommand, cx: &mut Cx<Editor>) {
///         match command {
///             EditorCommand::Open => cx.choose_file(
///                 FileRequest::open()
///                     .kinds([FileKind::Text, FileKind::Markdown])
///                     .multiple(),
///                 EditorCommand::OpenChosen,
///             ),
///             EditorCommand::OpenChosen(Some(files)) => self.files = files,
///             EditorCommand::OpenChosen(None) => {}
///         }
///     }
/// }
/// ```
#[derive(Clone, Debug)]
pub struct FileRequest<A = OpenOne> {
    pub(crate) name: String,
    pub(crate) kinds: Vec<FileKind>,
    pub(crate) title: Option<Text>,
    pub(crate) beside: Option<FileRef>,
    answer: PhantomData<fn() -> A>,
}

impl<A> FileRequest<A> {
    fn new(name: String) -> FileRequest<A> {
        FileRequest { name, kinds: Vec::new(), title: None, beside: None, answer: PhantomData }
    }

    /// Shows only files of `kinds`, which the person may narrow to one of
    /// them. Folders always show. When opening, the person may also ask for
    /// every file.
    #[must_use]
    pub fn kinds(mut self, kinds: impl IntoIterator<Item = FileKind>) -> Self {
        self.kinds = kinds.into_iter().take(MOST_KINDS).collect();
        self
    }

    /// The dialog's title, in place of DukUI's own.
    #[must_use]
    pub fn title(mut self, title: impl Into<Text>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Begins in the folder that `file` is in, as when the person saves what
    /// is in it under another name. Else it begins where they chose last.
    #[must_use]
    pub fn beside(mut self, file: &FileRef) -> Self {
        self.beside = Some(file.clone());
        self
    }
}

/// The most kinds a request offers in its filter.
const MOST_KINDS: usize = 32;

impl FileRequest<OpenOne> {
    /// A request for a file to open.
    #[must_use]
    pub fn open() -> FileRequest<OpenOne> {
        FileRequest::new(String::new())
    }

    /// Lets the person pick several files, which the answer then lists.
    #[must_use]
    pub fn multiple(self) -> FileRequest<OpenMany> {
        let FileRequest { name, kinds, title, beside, .. } = self;
        FileRequest { name, kinds, title, beside, answer: PhantomData }
    }
}

impl FileRequest<SaveAs> {
    /// A request for where to save, with `name` offered as the file's.
    #[must_use]
    pub fn save(name: impl Into<String>) -> FileRequest<SaveAs> {
        FileRequest::new(name.into())
    }
}

/// What a folder chooser is asked for.
#[derive(Clone, Debug, Default)]
pub struct FolderRequest {
    pub(crate) title: Option<Text>,
    pub(crate) reads: bool,
    pub(crate) in_place: bool,
}

impl FolderRequest {
    /// A request for a folder.
    #[must_use]
    pub fn new() -> FolderRequest {
        FolderRequest::default()
    }

    /// The dialog's title, in place of DukUI's own.
    #[must_use]
    pub fn title(mut self, title: impl Into<Text>) -> FolderRequest {
        self.title = Some(title.into());
        self
    }

    /// The app only reads what is in the folder: on Dukovo's desktop the
    /// chooser says so, and an app in a sandbox gets no right to change it.
    #[must_use]
    pub fn read_only(mut self) -> FolderRequest {
        self.reads = true;
        self
    }

    /// The app works inside the folder at the folder's own path, to read and
    /// to change: links in it, locks, watches and the programs that the app
    /// starts there work as for any other program.
    ///
    /// On Dukovo an app in a sandbox needs the permission `files.in-place`
    /// for it. The chooser says in the system's words that what the app
    /// changes there can run later, so a title of the app's does not show, and
    /// says why a folder cannot be had: the whole home, one with keys or
    /// start-up files in it, one on a drive. The app has the folder until the
    /// person takes it back in Settings, which closes the app, or the app lets
    /// go of it ([`Cx::give_back`](crate::Cx::give_back)). Store what
    /// [`FileRef::keep`] gives: its `open` has the folder there again at the
    /// next start.
    ///
    /// ```
    /// # use dukui::prelude::*;
    /// # struct Forge;
    /// # #[derive(Commands)]
    /// # enum Command {
    /// #     #[command(internal)]
    /// #     Opened(Option<FileRef>),
    /// # }
    /// # impl Component for Forge {
    /// #     type Command = Command;
    /// #     fn view(&self) -> Element<Command> { Element::empty() }
    /// #     fn run(&mut self, _: Command, cx: &mut Cx<Self>) {
    /// cx.choose_folder(FolderRequest::new().in_place(), Command::Opened);
    /// #     }
    /// # }
    /// ```
    #[must_use]
    pub fn in_place(mut self) -> FolderRequest {
        self.in_place = true;
        self
    }
}

/// What `cx.choose_file` answers a [`FileRequest`] with: one file, or a
/// list of them after `.multiple()`.
pub trait OpenAnswer: private::Sealed {
    /// The type of the answer.
    type Answer: Send + 'static;

    #[doc(hidden)]
    const MANY: bool;

    #[doc(hidden)]
    fn answer(files: Vec<FileRef>) -> Option<Self::Answer>;
}

impl OpenAnswer for OpenOne {
    type Answer = FileRef;
    const MANY: bool = false;

    fn answer(files: Vec<FileRef>) -> Option<FileRef> {
        files.into_iter().next()
    }
}

impl OpenAnswer for OpenMany {
    type Answer = Vec<FileRef>;
    const MANY: bool = true;

    fn answer(files: Vec<FileRef>) -> Option<Vec<FileRef>> {
        Some(files).filter(|files| !files.is_empty())
    }
}

mod private {
    /// The two kinds of open request are DukUI's own.
    pub trait Sealed {}
    impl Sealed for super::OpenOne {}
    impl Sealed for super::OpenMany {}
}
