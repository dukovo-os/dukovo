// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a recording holds of the documents that were read (`recording/`):
//! the bytes of their files, which [`Document::read_from`] makes the
//! documents of again. A replay so reads no file, whatever is where the
//! file was.

use std::any::Any;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;

use super::contract::{Document, DocumentError, Loaded};
use super::disk::{Done, FileNow, Found, Moved, NotInFile, NotWritten};
use super::drafts::About;
use super::streams::DocumentReader;
use super::window::{Came, CameDraft};
use crate::recording::KEPT;
use crate::recording::kept::{self, Own, Unkept, own_by_serde, own_record, own_variants};
use crate::{FileKind, Text, context};

/// The most bytes of one document that a recording holds, of the 64 MB that
/// it has room for.
pub(super) const MOST: u64 = 4 << 20;

/// The bytes that a document was read from and the kind they are of, or why
/// no recording holds them.
#[derive(Clone)]
pub(super) struct Raw(Result<(String, Vec<u8>), Unkept>);

impl Raw {
    /// What `file` holds, which was read as `kind`.
    pub(super) fn of_file(file: &Arc<File>, kind: FileKind) -> Raw {
        if !KEPT {
            return Raw(Err(Unkept("a document")));
        }
        let mut bytes = Vec::new();
        let read = DocumentReader::new(Arc::clone(file)).take(MOST + 1).read_to_end(&mut bytes);
        Raw(match read {
            Ok(_) if bytes.len() as u64 > MOST => Err(Unkept("a document of more than 4 MB")),
            Ok(_) => Ok((kind.id().to_owned(), bytes)),
            Err(_) => Err(Unkept("a document that was not to be read twice")),
        })
    }

    /// That of a document that is a folder of files.
    pub(super) fn of_package() -> Raw {
        Raw(Err(Unkept("a document that is a folder of files")))
    }

    /// The document, read from the bytes.
    fn read<T: Document>(&self) -> Option<Loaded<T>> {
        let (mut reader, kind) = self.reader::<T>()?;
        T::read_from(&mut reader, &kind).ok()
    }

    /// The same, of a draft's bytes.
    fn read_draft<T: Document>(&self) -> Option<T> {
        let (mut reader, kind) = self.reader::<T>()?;
        T::read_draft(&mut reader, &kind).ok()
    }

    /// What reads the bytes, and the kind they are of.
    fn reader<T: Document>(&self) -> Option<(DocumentReader, FileKind)> {
        let (id, bytes) = self.0.as_ref().ok()?;
        let kind = T::reads().into_iter().chain(T::writes()).find(|kind| kind.id() == id)?;
        Some((DocumentReader::of_memory(bytes.clone()), kind))
    }
}

impl Own for Raw {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        self.0.as_ref().map_err(|why| *why)?.keep()
    }

    fn back(from: &serde_json::Value) -> Option<Raw> {
        Own::back(from).map(|raw| Raw(Ok(raw)))
    }
}

impl<T: Document> Own for Found<T> {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        kept::record([
            ("raw", self.raw.keep()),
            ("stamp", Own::keep(&self.stamp)),
            ("written", self.written.keep()),
            ("saving", self.saving.keep()),
        ])
    }

    fn back(from: &serde_json::Value) -> Option<Found<T>> {
        let raw = Raw::back(from.get("raw")?)?;
        let stamp = Own::back(from.get("stamp")?)?;
        let written = Own::back(from.get("written")?)?;
        let saving = Own::back(from.get("saving")?)?;
        Some(Found { loaded: raw.read()?, raw, stamp, written, saving })
    }
}

impl<T: Document> Own for CameDraft<T> {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        kept::record([
            ("id", self.id.keep()),
            ("raw", self.raw.keep()),
            ("about", self.about.keep()),
            ("written", self.written.keep()),
            ("file", self.file.keep()),
        ])
    }

    fn back(from: &serde_json::Value) -> Option<CameDraft<T>> {
        let raw = Raw::back(from.get("raw")?)?;
        Some(CameDraft {
            id: Own::back(from.get("id")?)?,
            value: raw.read_draft::<T>()?,
            raw,
            about: Own::back(from.get("about")?)?,
            written: Own::back(from.get("written")?)?,
            file: Own::back(from.get("file")?)?,
        })
    }
}

own_by_serde!(About);

own_variants!(Came<T: Document> {
    Nothing;
    File(file, found, unread),
    Draft(draft),
    Not(file, error),
});

own_record!(Moved { file, stamps });

own_variants!(Done {
    InDraft;
    InFile { stamp, written },
    NotInFile { why, in_draft },
    Nowhere(error),
});

own_record!(NotInFile { why, stamp });

own_variants!(NotWritten { Changed, Gone; NotKept(why), Failed(error) });

own_record!(FileNow { file, stamp, saving });

/// The commands that help are the app's, which the desk knows.
impl Own for DocumentError {
    fn keep(&self) -> Result<serde_json::Value, Unkept> {
        let fixes = self.fixes.iter().map(|fix| Ok((fix.id(), fix.write_down()?)));
        let fixes = fixes.collect::<Result<Vec<_>, Unkept>>()?;
        kept::record([
            ("reason", self.reason().keep()),
            ("fixes", Ok(serde_json::json!(fixes))),
            ("file", self.file.keep()),
        ])
    }

    fn back(from: &serde_json::Value) -> Option<DocumentError> {
        let fixes = kept::list(from.get("fixes")?, |fix| {
            let [id, with] = fix.as_array()?.as_slice() else { return None };
            context::desk()?.fix_back(id.as_str()?, with)
        })?;
        let mut error = DocumentError::new(Text::back(from.get("reason")?)?);
        (error.fixes, error.file) = (fixes, Own::back(from.get("file")?)?);
        Some(error)
    }
}

/// A version of a document that was read, or why it was not.
pub(super) type Version<T> = Result<(Loaded<T>, Raw), DocumentError>;

/// The form of `read`, a [`Came`] or a [`Version`] of the document `T`.
pub(super) fn keep<T: Document>(read: &(dyn Any + Send)) -> Result<serde_json::Value, Unkept> {
    if let Some(came) = read.downcast_ref::<Came<T>>() {
        return kept::under("window", came.keep());
    }
    let Some(version) = read.downcast_ref::<Version<T>>() else { return Err(Unkept("a document")) };
    kept::under(
        "version",
        match version {
            Ok((_, raw)) => kept::under("Ok", raw.keep()),
            Err(error) => kept::under("Err", error.keep()),
        },
    )
}

/// What [`keep`] gave `from` for.
pub(super) fn back<T: Document>(from: &serde_json::Value) -> Option<Box<dyn Any + Send>> {
    if let Some(came) = from.get("window") {
        return Some(Box::new(Came::<T>::back(came)?));
    }
    let read = |raw: &serde_json::Value| {
        let raw = Raw::back(raw)?;
        Some((raw.read::<T>()?, raw))
    };
    let version: Version<T> = kept::answer(from.get("version")?, read, DocumentError::back)?;
    Some(Box::new(version))
}
