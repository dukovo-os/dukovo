// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileKind`], what a file holds (section 20.6 "Kinds of file").

use std::ffi::OsStr;

use dukui_platform::files::{content_type, extensions_of, names_content_type};

/// Names what a file holds, by its content type. The shared kinds are
/// constants, so every app means the same by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileKind(&'static str);

// The constants are named as the design's kinds, as variants are.
#[allow(non_upper_case_globals)]
impl FileKind {
    /// Plain text.
    pub const Text: FileKind = FileKind("text/plain");
    /// Markdown.
    pub const Markdown: FileKind = FileKind("text/markdown");
    /// A web page.
    pub const Html: FileKind = FileKind("text/html");
    /// A PDF document.
    pub const Pdf: FileKind = FileKind("application/pdf");
    /// Comma-separated values.
    pub const Csv: FileKind = FileKind("text/csv");
    /// JSON.
    pub const Json: FileKind = FileKind("application/json");
    /// A PNG picture.
    pub const Png: FileKind = FileKind("image/png");
    /// A JPEG picture.
    pub const Jpeg: FileKind = FileKind("image/jpeg");
    /// Any picture.
    pub const Image: FileKind = FileKind("image/*");
    /// Any video.
    pub const Video: FileKind = FileKind("video/*");
    /// Any audio.
    pub const Audio: FileKind = FileKind("audio/*");
    /// Captions, `WebVTT` or `SubRip`.
    pub const Captions: FileKind = FileKind("text/vtt");
    /// A folder.
    pub const Folder: FileKind = FileKind("inode/directory");
    /// Anything else.
    pub const Other: FileKind = FileKind("application/octet-stream");

    /// An app's own kind, declared in its bundle's manifest, or a kind of
    /// the shared list, by its identifier.
    #[must_use]
    pub const fn named(id: &'static str) -> FileKind {
        FileKind(id)
    }

    /// The content type, which names a kind DukUI has no words for.
    pub(crate) fn id(self) -> &'static str {
        self.0
    }

    /// Whether this is `family` or one of its kinds: a PNG is an
    /// [`FileKind::Image`], and Markdown is [`FileKind::Text`].
    #[must_use]
    pub fn is(self, family: FileKind) -> bool {
        if self == family {
            return true;
        }
        let under = |prefix: &str| self.0.starts_with(prefix);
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
        let families = [FileKind::Text, FileKind::Image, FileKind::Video, FileKind::Audio];
        families.contains(&self)
            || [FileKind::Folder, FileKind::Other].contains(&self)
            || names_content_type(self.0)
    }

    /// The extensions of the files of this kind, without their dots: none
    /// for a kind that no name tells, as an app's own.
    pub(crate) fn extensions(self) -> Vec<&'static str> {
        extensions_of(|content| FileKind(content).is(self))
    }

    /// The kind of a file named `name`.
    pub(super) fn of_name(name: &OsStr) -> FileKind {
        content_type(name).map_or(FileKind::Other, FileKind)
    }
}
