// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`RelativePath`], the names from a folder down to a file inside it.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{FileError, FileErrorKind};
use crate::CommandArg;
use crate::folder::{FolderType, TypeRef, Types};

/// Holds the names below a folder that lead to a file inside it, as
/// `Albums/Blue/01.flac`. It cannot name anything outside the folder.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelativePath(String);

/// Whether `name` is one name of a folder's entry.
pub(crate) fn is_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\0'])
}

impl RelativePath {
    /// The path `path` spells, its names separated by `/`.
    ///
    /// # Errors
    ///
    /// [`FileError`] of the kind [`FileErrorKind::Denied`] when a name is
    /// empty, `.` or `..`, which a leading `/` makes, or holds a NUL.
    pub fn new(path: impl Into<String>) -> Result<RelativePath, FileError> {
        let path = path.into();
        if path.split('/').all(is_name) {
            Ok(RelativePath(path))
        } else {
            Err(FileError::of(FileErrorKind::Denied))
        }
    }

    /// The path as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RelativePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for RelativePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for RelativePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RelativePath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<RelativePath, D::Error> {
        let path = String::deserialize(deserializer)?;
        RelativePath::new(path).map_err(|_| serde::de::Error::custom("not a path inside a folder"))
    }
}

impl FolderType for RelativePath {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("relative-path")
    }
}

impl CommandArg for RelativePath {}
