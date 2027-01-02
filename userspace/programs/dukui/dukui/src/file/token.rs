// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`FileToken`], a file kept for a later session.

use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use file_work::apps::{NotInPlace, Refused};
use file_work::said::Why;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use super::follow::in_its_folder;
use super::job::on_pool;
use super::service::{NotDone, Service};
use super::{At, FileError, FileErrorKind, FileRef, Identity, Seen, uri, within};
use crate::log;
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
    /// Whether it is a folder that the app works in at the folder's own path:
    /// the system has it there only once the app asked for it again.
    in_place: bool,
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
    pub(super) fn new(path: PathBuf, identity: Option<Identity>, in_place: bool) -> FileToken {
        let number = identity.and_then(|file| Some((file.number, file.created?)));
        FileToken { path, number, in_place }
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
    /// A folder that the app works in
    /// ([`FolderRequest::in_place`](crate::FolderRequest::in_place)) is
    /// looked through by the system first, which may take half a minute, and
    /// is not looked for under another name.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::Gone`] when the file is
    /// not to be found, or the person took the folder back, and
    /// [`FileErrorKind::Denied`] when the system refuses.
    pub async fn open(&self) -> Result<FileRef, FileError> {
        #[cfg(feature = "testing")]
        if crate::task::current_inbox().is_some_and(|inbox| inbox.back.has(&self.path)) {
            return Err(FileError::in_place(NotInPlace::Moved));
        }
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
        if let Some(folder) = self.has_again()? {
            return Ok(folder);
        }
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

    /// The folder, if it is one that the app works in and asks the system for.
    fn has_again(&self) -> Result<Option<FileRef>, FileError> {
        let service = Service::of_the_person().filter(|service| service.is_confined());
        match service.filter(|_| self.in_place) {
            Some(service) => self.has_again_by(&service),
            None => Ok(None),
        }
    }

    pub(super) fn has_again_by(
        &self,
        service: &Arc<Service>,
    ) -> Result<Option<FileRef>, FileError> {
        match service.has_again(&self.path) {
            Ok(folder) => Ok(Some(folder)),
            // It is on the list no more. What the app has by a permission of
            // its own is there all the same.
            Err(NotDone::Refused(Refused::NotYours)) if self.path.exists() => Ok(None),
            Err(NotDone::Refused(Refused::NotYours | Refused::Failed(Why::Missing))) => {
                Err(FileError::in_place(NotInPlace::Moved))
            }
            Err(NotDone::Refused(Refused::InPlace(why))) => Err(FileError::in_place(why)),
            Err(NotDone::Refused(Refused::NotAllowed)) => Err(FileError::of(FileErrorKind::Denied)),
            // The folder may well be there, so the app is not to forget it.
            Err(why) => {
                log::info(format_args!("a folder to work in is not there again: {why}"));
                Err(FileError::in_place(NotInPlace::Failed))
            }
        }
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_place: bool,
}

impl Serialize for FileToken {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let path = uri::escaped(self.path.as_os_str().as_encoded_bytes());
        let digits = |(number, created): (u64, u64)| (number.to_string(), created.to_string());
        let (number, created) = self.number.map(digits).unzip();
        Record { path, number, created, in_place: self.in_place }.serialize(serializer)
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
        Ok(FileToken { path, number: number.zip(created), in_place: record.in_place })
    }
}
