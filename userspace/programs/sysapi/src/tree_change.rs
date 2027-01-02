// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a watch of a tree of folders tells (`watch::WatchTree`). It is a
//! module of its own so that an app previewed on another system has the
//! type too.

use std::path::PathBuf;

/// A change in a watched tree. Each path is within the folder watched, and
/// the empty path is that folder itself.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TreeChange {
    /// The file or folder here was made, written, taken away, moved or given
    /// other rights. A folder stands for all that is in it. By the time it is
    /// looked at, something else may be there, or a link on the way to it.
    Path(PathBuf),
    /// Anything in this folder may have changed, and no more can be said:
    /// look at it again. Where the folder was told as unwatched, it and what is
    /// in it are watched from now on, but for those told as unwatched with it.
    Again(PathBuf),
    /// This folder and what is in it are not watched, as there is no room
    /// for more watches or it cannot be read: look at it again now, and
    /// whenever it matters, until [`TreeChange::Again`] names it or a folder
    /// above it.
    Unwatched(PathBuf),
    /// The folder watched is gone, or it or a folder above it has another
    /// name. Nothing more is told.
    Gone,
}
