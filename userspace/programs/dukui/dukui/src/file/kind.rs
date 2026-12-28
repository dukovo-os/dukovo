// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileKind`], what a file holds (section 20.6 "Kinds of file").

use std::ffi::OsStr;
use std::fmt;

use dukui_platform::files::{content_type, extensions_of, names_content_type};

/// Names what a file holds, by its content type. The shared kinds are
/// constants, so every app means the same by them.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileKind {
    id: &'static str,
    /// How the names of an app's own kind end, if the app says so.
    ending: Option<&'static str>,
    /// What an app's document type says of the kind (section 21.4), which no
    /// file's own kind says.
    lossy: bool,
    package: bool,
}

/// The content type alone, with what a document type says of it after.
impl fmt::Debug for FileKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileKind({:?}", self.id)?;
        for (is, word) in [(self.lossy, "lossy"), (self.package, "package")] {
            if is {
                write!(f, ", {word}")?;
            }
        }
        f.write_str(")")
    }
}

// The constants are named as the design's kinds, as variants are.
#[allow(non_upper_case_globals)]
impl FileKind {
    /// Plain text.
    pub const Text: FileKind = FileKind::named("text/plain");
    /// Markdown.
    pub const Markdown: FileKind = FileKind::named("text/markdown");
    /// A web page.
    pub const Html: FileKind = FileKind::named("text/html");
    /// A PDF document.
    pub const Pdf: FileKind = FileKind::named("application/pdf");
    /// Comma-separated values.
    pub const Csv: FileKind = FileKind::named("text/csv");
    /// JSON.
    pub const Json: FileKind = FileKind::named("application/json");
    /// A PNG picture.
    pub const Png: FileKind = FileKind::named("image/png");
    /// A JPEG picture.
    pub const Jpeg: FileKind = FileKind::named("image/jpeg");
    /// Any picture.
    pub const Image: FileKind = FileKind::named("image/*");
    /// Any video.
    pub const Video: FileKind = FileKind::named("video/*");
    /// Any audio.
    pub const Audio: FileKind = FileKind::named("audio/*");
    /// Captions, `WebVTT` or `SubRip`.
    pub const Captions: FileKind = FileKind::named("text/vtt");
    /// A folder.
    pub const Folder: FileKind = FileKind::named("inode/directory");
    /// Anything else.
    pub const Other: FileKind = FileKind::named("application/octet-stream");

    /// An app's own kind, declared in its bundle's manifest, or a kind of
    /// the shared list, by its identifier.
    #[must_use]
    pub const fn named(id: &'static str) -> FileKind {
        FileKind { id, ending: None, lossy: false, package: false }
    }

    /// An app's own kind with the ending of its files' names, without the
    /// full stop, as the bundle's manifest gives it: a new file is named with
    /// it, and a chooser finds the files by it.
    #[must_use]
    pub const fn ending(self, ending: &'static str) -> FileKind {
        FileKind { ending: Some(ending), ..self }
    }

    /// The kind as one that cannot hold everything a document can, as a PNG
    /// holds no layers: for the list of
    /// [`Document::writes`](crate::Document::writes).
    #[must_use]
    pub const fn lossy(self) -> FileKind {
        FileKind { lossy: true, ..self }
    }

    /// The kind as one whose documents are folders of files: for the lists
    /// of [`Document`](crate::Document).
    #[must_use]
    pub const fn package(self) -> FileKind {
        FileKind { package: true, ..self }
    }

    pub(crate) fn is_lossy(self) -> bool {
        self.lossy
    }

    pub(crate) fn is_package(self) -> bool {
        self.package
    }

    /// The kind without what a list says of it alone.
    pub(crate) const fn plain(self) -> FileKind {
        FileKind { lossy: false, ..self }
    }

    /// Whether the two are kinds of the same content.
    pub(crate) fn is_same(self, other: FileKind) -> bool {
        self.id == other.id
    }

    /// The content type, which names a kind DukUI has no words for.
    pub(crate) fn id(self) -> &'static str {
        self.id
    }

    /// Whether this is `family` or one of its kinds: a PNG is an
    /// [`FileKind::Image`], and Markdown is [`FileKind::Text`].
    #[must_use]
    pub fn is(self, family: FileKind) -> bool {
        if self.is_same(family) {
            return true;
        }
        let under = |prefix: &str| self.id.starts_with(prefix);
        match family {
            FileKind::Image => under("image/"),
            FileKind::Video => under("video/"),
            FileKind::Audio => under("audio/"),
            FileKind::Text => under("text/") || self == FileKind::Json,
            _ => false,
        }
    }

    /// Whether some file's name gives this kind, or one that belongs to it.
    pub(crate) fn is_told_by_name(self) -> bool {
        if self.ending.is_some() {
            return true;
        }
        let families = [FileKind::Text, FileKind::Image, FileKind::Video, FileKind::Audio];
        families.contains(&self)
            || [FileKind::Folder, FileKind::Other].contains(&self)
            || names_content_type(self.id)
    }

    /// The extensions of the files of this kind, without their dots: none
    /// for a kind that no name tells, as an app's own that does not say its
    /// ending.
    pub(crate) fn extensions(self) -> Vec<&'static str> {
        if let Some(ending) = self.ending {
            return vec![ending];
        }
        extensions_of(|content| FileKind::named(content).is(self))
    }

    /// Whether a file named `name`, whose name gives the kind `of_name`, is
    /// of this kind.
    pub(crate) fn takes(self, name: &str, of_name: FileKind) -> bool {
        match (self.ending, name.rsplit_once('.')) {
            (Some(ending), Some((_, end))) => end.eq_ignore_ascii_case(ending),
            (Some(_), None) => false,
            (None, _) => of_name.is(self),
        }
    }

    /// The kind of a file named `name`.
    pub(crate) fn of_name(name: &OsStr) -> FileKind {
        content_type(name).map_or(FileKind::Other, FileKind::named)
    }
}
