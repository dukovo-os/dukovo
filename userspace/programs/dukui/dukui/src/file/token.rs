// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileToken`], a file kept for a later session.

use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::follow::in_its_folder;
use super::job::on_pool;
use super::{At, FileError, FileErrorKind, FileRef, Identity, Seen, uri, within};
use crate::stored::disk::digest;

/// Holds what an app stores to open a file again later, as a list of recent
/// files does ([`FileRef::keep`]). It is opaque: it prints the file's name
/// and no more. Two are equal when they keep the same place, so a file an
/// editor saved anew is in the list once.
#[derive(Clone)]
pub struct FileToken {
    path: PathBuf,
    /// The file's number on its disk and when it was made, in nanoseconds
    /// from 1970, by which it is found under another name; unknown for a
    /// file that was kept before any call looked at it, and on a disk that
    /// keeps no creation times. The disk's own number is not kept: it may
    /// be another after a restart.
    number: Option<(u64, u64)>,
}

impl PartialEq for FileToken {
    fn eq(&self, other: &FileToken) -> bool {
        self.path == other.path
    }
}

impl Eq for FileToken {}

impl Hash for FileToken {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.path.hash(state);
    }
}

impl FileToken {
    pub(super) fn new(path: PathBuf, identity: Option<Identity>) -> FileToken {
        let number = identity.and_then(|file| Some((file.number, file.created?)));
        FileToken { path, number }
    }

    /// A name for a window that shows the file
    /// ([`Restore::name`](crate::Restore::name)): two tokens have the same
    /// one only when they are equal, though their files share a name. It
    /// says nothing of the path, since a window's name is in the app's log.
    #[must_use]
    pub fn window_name(&self) -> String {
        digest(self.path.as_os_str().as_encoded_bytes())
    }

    /// The file's name as it was kept.
    pub(crate) fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// The file at the path it was kept with, wherever it is now. Reads
    /// nothing.
    pub(crate) fn as_kept(&self) -> FileRef {
        FileRef::at(self.path.clone())
    }

    /// The file again: the one at the path, or, where the path holds
    /// nothing, the same file under another name in the same folder.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::Gone`] when the file is
    /// not to be found, and [`FileErrorKind::Denied`] when the system
    /// refuses.
    pub async fn open(&self) -> Result<FileRef, FileError> {
        let token = self.clone();
        on_pool(move || token.open_blocking()).await
    }

    /// [`FileToken::open`], on a thread of the blocking pool.
    ///
    /// # Errors
    ///
    /// As [`FileToken::open`].
    pub fn open_blocking(&self) -> Result<FileRef, FileError> {
        let gone = |error: io::Error| {
            if error.kind() == io::ErrorKind::NotFound {
                FileError::of(FileErrorKind::Gone)
            } else {
                error.into()
            }
        };
        within::reaches(&self.path)?;
        let (path, metadata) = match fs::metadata(&self.path) {
            Ok(metadata) => (self.path.clone(), metadata),
            Err(error) => {
                let found = match self.number {
                    Some((number, created)) if error.kind() == io::ErrorKind::NotFound => {
                        in_its_folder(&self.path, None, number, Some(created)).map_err(gone)?
                    }
                    _ => None,
                };
                let path = found.ok_or_else(|| gone(error))?;
                let metadata = fs::metadata(&path).map_err(gone)?;
                (path, metadata)
            }
        };
        let file = FileRef::seen(At::Path(path), Seen::of(&metadata), true);
        // One file comes back for one.
        Ok(FileRef::told(vec![file.clone()]).pop().unwrap_or(file))
    }
}

impl fmt::Debug for FileToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        f.debug_tuple("FileToken").field(&name).finish()
    }
}

/// How a token is stored.
#[derive(Serialize, Deserialize)]
struct Record {
    /// Percent-escaped, since a path need not be UTF-8.
    path: String,
    /// In decimal digits: it may not fit a stored file's integers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<String>,
    /// In nanoseconds, as decimal digits too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<String>,
}

impl Serialize for FileToken {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let path = uri::escaped(self.path.as_os_str().as_encoded_bytes());
        let digits = |(number, created): (u64, u64)| (number.to_string(), created.to_string());
        let (number, created) = self.number.map(digits).unzip();
        Record { path, number, created }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FileToken {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<FileToken, D::Error> {
        let record = Record::deserialize(deserializer)?;
        let path = uri::unescaped(&record.path).ok_or_else(|| de::Error::custom("not a path"))?;
        let parsed = |digits: String| {
            digits.parse().map_err(|_| de::Error::custom("not a file's number or time"))
        };
        let number = record.number.map(parsed).transpose()?;
        let created = record.created.map(parsed).transpose()?;
        Ok(FileToken { path, number: number.zip(created) })
    }
}
