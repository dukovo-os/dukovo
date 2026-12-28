// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app says of its documents (section 21.4 of the design): the
//! trait [`Document`], what reading one gives ([`Loaded`]), and why reading
//! or writing one failed ([`DocumentError`]).

use std::fmt;
use std::io::{self, Read, Write};

use super::package::{Package, PackageWriter};
use super::streams::{DocumentReader, DocumentWriter};
use crate::command::AnyCommand;
use crate::component::Declare;
use crate::file::READ_MOST;
use crate::print::PrintJob;
use crate::{Commands, FileError, FileErrorKind, FileKind, Reason, Text};

/// An app's document: what its windows open, edit and save. An app says in
/// `main` which window shows one ([`App::documents`](crate::App::documents)),
/// and DukUI does what every such app shares: the File menu, saving by
/// itself, drafts, earlier versions, and what to do when another program
/// changes the file.
///
/// `Default` is a new document with nothing in it. DukUI writes a copy, so
/// that the person goes on meanwhile: what is large belongs in a structure
/// that shares its memory, such as a [`TextDocument`](super::TextDocument),
/// an [`Image`](crate::image::Image) or an `Arc`, and the copy costs
/// nothing.
///
/// ```ignore
/// impl Document for Page {
///     fn reads() -> Vec<FileKind> {
///         vec![FileKind::Markdown, FileKind::Text]
///     }
///
///     fn writes() -> Vec<FileKind> {
///         vec![FileKind::Markdown]
///     }
///
///     fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Page>, DocumentError> {
///         let decoded = TextDocument::decode(bytes);
///         let lossy = decoded.lossy();
///         Ok(Loaded::new(Page { text: decoded.into_document() }).lossy(lossy))
///     }
///
///     fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
///         Ok(self.text.to_string().into_bytes())
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a document",
    note = "write `impl Document for {Self}`, and derive `Clone` and `Default` for it"
)]
pub trait Document: Clone + Default + Send + 'static {
    /// The kinds of file it opens.
    fn reads() -> Vec<FileKind>;

    /// The kinds it can be saved as and gone on with, its own first. One
    /// that cannot hold everything a document can is
    /// [`FileKind::lossy`].
    fn writes() -> Vec<FileKind>;

    /// The kinds that File > Export makes a copy in, while the window stays
    /// with its file. None unless this says otherwise. A document with a
    /// [`print_job`](Document::print_job) exports a PDF as well.
    fn exports() -> Vec<FileKind> {
        Vec::new()
    }

    /// Reads a file of `kind`, one of [`reads`](Document::reads). It is
    /// called in a task.
    ///
    /// # Errors
    ///
    /// When the bytes are no such document. The window says why.
    fn read(bytes: &[u8], kind: &FileKind) -> Result<Loaded<Self>, DocumentError>;

    /// Writes the document as a file of `kind`, one of
    /// [`writes`](Document::writes). It is called in a task, on a copy.
    ///
    /// # Errors
    ///
    /// When a file of the kind cannot hold the document as it is. The file
    /// is left alone, a draft keeps the work, and the window says why.
    fn write(&self, kind: &FileKind) -> Result<Vec<u8>, DocumentError>;

    /// Makes the copy that File > Export writes, of `kind`, one of
    /// [`exports`](Document::exports). It is called in a task, on a copy.
    ///
    /// # Errors
    ///
    /// When there can be no such copy.
    fn export(&self, kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        self.write(kind)
    }

    /// Whether a file of `kind`, a [`lossy`](FileKind::lossy) one, holds the
    /// document as it is now, as a PNG holds a drawing of one layer. Once it
    /// does not, DukUI writes that file no more until the person says so.
    fn fits(&self, kind: &FileKind) -> bool {
        let _ = kind;
        true
    }

    /// When it is written. As the person chose in Settings unless this says
    /// otherwise.
    fn autosave(&self) -> Autosave {
        Autosave::Setting
    }

    /// Whether earlier versions of it are kept. A document that must leave
    /// no copies, such as a password vault, answers `false`: it has no
    /// versions, and its drafts are gone as its window closes.
    fn keeps_versions(&self) -> bool {
        true
    }

    /// What Print and Save as PDF print of it: usually a ready-made job of
    /// [`print`](crate::print). With none, the window has no Print.
    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        None
    }

    /// What it begins with, such as its first line. It tells the document
    /// from others while it has no name: in the list of Settings of what was
    /// never saved, and in the name that Save offers. The first line of it
    /// with words counts, as far as there is room. Nothing unless this says
    /// otherwise.
    fn begins_with(&self) -> Option<String> {
        None
    }

    /// How much it holds, as "46 words", for the question that closing a
    /// document with no name asks. Nothing unless this says otherwise.
    fn summary(&self) -> Option<Text> {
        None
    }

    /// Reads a file in parts, for a document that is too large to have its
    /// bytes in memory as well. [`read`](Document::read) reads all of them,
    /// up to [`READ_MOST`](crate::file::READ_MOST), unless this says
    /// otherwise. It is called in a task, on a thread that may wait.
    ///
    /// # Errors
    ///
    /// As [`read`](Document::read).
    fn read_from(
        reader: &mut DocumentReader,
        kind: &FileKind,
    ) -> Result<Loaded<Self>, DocumentError> {
        if reader.size()? > READ_MOST {
            return Err(DocumentError::of_file(FileError::of(FileErrorKind::TooLarge)));
        }
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::read(&bytes, kind)
    }

    /// Writes a file in parts, with the file that the document was read from
    /// or written to last, if that is as it was, for a format that takes
    /// over what did not change.
    /// [`write`](Document::write) gives the whole file unless this says
    /// otherwise. It is called in a task, on a thread that may wait.
    ///
    /// # Errors
    ///
    /// As [`write`](Document::write). The old file is whole then.
    fn write_to(
        &self,
        writer: &mut DocumentWriter<'_>,
        kind: &FileKind,
        previous: Option<&mut DocumentReader>,
    ) -> Result<(), DocumentError> {
        let _ = previous;
        Ok(writer.write_all(&self.write(kind)?)?)
    }

    /// Reads a document that is a folder of files, whose kind is a
    /// [`FileKind::package`]. It is called in a task, on a thread that may
    /// wait.
    ///
    /// # Errors
    ///
    /// As [`read`](Document::read).
    fn read_package(package: &Package, kind: &FileKind) -> Result<Loaded<Self>, DocumentError> {
        let _ = package;
        Err(DocumentError::not_a_package(kind))
    }

    /// Writes a document that is a folder of files, each kept as it was or
    /// written anew. It is called in a task, on a copy.
    ///
    /// # Errors
    ///
    /// As [`write`](Document::write). The old folder is whole then.
    fn write_package(
        &self,
        writer: &mut PackageWriter,
        kind: &FileKind,
    ) -> Result<(), DocumentError> {
        let _ = writer;
        Err(DocumentError::not_a_package(kind))
    }

    /// What the document offers besides its window's commands: its queries,
    /// which a client reads with the person's yes. No client is given them
    /// yet.
    fn declare(d: &mut Declare<Self>) {
        let _ = d;
    }
}

/// When a document is written to its file (section 21.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Autosave {
    /// By itself, two seconds after a change and at least every thirty
    /// seconds, and as its window closes. The person is never asked about
    /// changes.
    InPlace,
    /// When the person presses Save. A draft keeps the work meanwhile. For
    /// what other programs read as it changes: source code, scripts,
    /// configuration.
    Drafts,
    /// As the person chose in Settings, which is by itself unless they
    /// chose otherwise.
    #[default]
    Setting,
}

/// A document read from a file, and whether all of the file is in it.
#[derive(Clone, Debug)]
pub struct Loaded<T> {
    pub(super) document: T,
    /// Why not, if it is not.
    pub(super) lossy: Option<Text>,
}

impl<T> Loaded<T> {
    /// All of the file.
    #[must_use]
    pub fn new(document: T) -> Loaded<T> {
        Loaded { document, lossy: None }
    }

    /// Whether some of the file could not be read. The window says so, and
    /// the file is written only once the person presses Save.
    #[must_use]
    pub fn lossy(self, lossy: bool) -> Loaded<T> {
        if lossy { self.lossy_because(Text::message("dukui-document-lossy")) } else { self }
    }

    /// What could not be read, in the app's words, such as "Layers made by a
    /// newer Paint were left out."
    #[must_use]
    pub fn lossy_because(self, reason: impl Reason) -> Loaded<T> {
        Loaded { lossy: Some(reason.reason()), ..self }
    }
}

/// Why a document could not be read or written, as the person reads it.
/// Every [`Reason`] turns into one with `?`, and so does an error of the
/// system's.
pub struct DocumentError {
    reason: Text,
    /// The app's command that puts it right.
    pub(super) fix: Option<Box<dyn AnyCommand>>,
    /// Why the file itself failed, if it was that.
    pub(super) file: Option<FileError>,
}

impl DocumentError {
    /// `reason`, in the app's words.
    #[must_use]
    pub fn new(reason: impl Reason) -> DocumentError {
        DocumentError { reason: reason.reason(), fix: None, file: None }
    }

    /// "The file is damaged."
    #[must_use]
    pub fn damaged() -> DocumentError {
        DocumentError::new(Text::message("dukui-document-damaged"))
    }

    /// "The file was made by a newer version of the app."
    #[must_use]
    pub fn newer_version() -> DocumentError {
        DocumentError::new(Text::message("dukui-document-newer-version"))
    }

    /// Has the bar that says it offer `command`, a command of the window
    /// that shows the document, such as one that changes the encoding.
    #[must_use]
    pub fn fix<C: Commands>(self, command: C) -> DocumentError {
        DocumentError { fix: Some(Box::new(command)), ..self }
    }

    /// The file itself failed.
    pub(super) fn of_file(error: FileError) -> DocumentError {
        DocumentError { file: Some(error.clone()), ..DocumentError::new(error) }
    }

    /// The reason, as a sentence.
    #[must_use]
    pub fn reason(&self) -> Text {
        self.reason.clone()
    }

    /// Its document's type says that `kind` is a folder of files, and has no
    /// functions for one.
    fn not_a_package(kind: &FileKind) -> DocumentError {
        crate::log::bug(format_args!(
            "{kind:?} is a package, and its document has no `read_package` and `write_package`"
        ));
        DocumentError::damaged()
    }
}

impl Clone for DocumentError {
    fn clone(&self) -> DocumentError {
        DocumentError {
            reason: self.reason.clone(),
            fix: self.fix.as_ref().map(|fix| fix.clone_command()),
            file: self.file.clone(),
        }
    }
}

impl<R: Reason> From<R> for DocumentError {
    fn from(reason: R) -> DocumentError {
        DocumentError::new(reason)
    }
}

impl From<io::Error> for DocumentError {
    fn from(error: io::Error) -> DocumentError {
        DocumentError::of_file(FileError::from(error))
    }
}

impl fmt::Debug for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentError")
            .field("reason", &self.reason)
            .field("fix", &self.fix.as_ref().map(|fix| fix.id()))
            .finish_non_exhaustive()
    }
}
