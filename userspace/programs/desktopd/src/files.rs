// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Atlas, the file manager, as the desktop opens it.

use std::path::PathBuf;

/// Atlas's launcher.
pub const ATLAS: &str = "atlas";

/// The task that opens the drives and phones of this computer.
pub const COMPUTER: &str = "computer";

/// The task that opens the folder it is started in.
const HERE: &str = "here";

/// What Atlas is opened for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opens {
    /// A window of this folder.
    Folder(PathBuf),
    /// One with what takes the most room in it first.
    BySize(PathBuf),
    /// The window of the work that runs.
    Work,
    /// The question whether to empty the Trash.
    EmptyTrash,
}

impl Opens {
    /// The task of Atlas's launcher, and the folder it is started in.
    #[must_use]
    pub fn start(self) -> (Option<String>, Option<PathBuf>) {
        let (task, folder) = match self {
            Opens::Folder(folder) => (Some(HERE), Some(folder)),
            Opens::BySize(folder) => (Some("by-size"), Some(folder)),
            Opens::Work => (Some("work"), None),
            Opens::EmptyTrash => (Some("empty-trash"), None),
        };
        (task.map(str::to_owned), folder)
    }

    /// The icon of a line that asks it.
    #[must_use]
    pub fn icon(&self) -> &'static str {
        match self {
            Opens::Folder(_) | Opens::BySize(_) => "folder",
            Opens::Work => "folder-copy",
            Opens::EmptyTrash => "user-trash-full",
        }
    }
}
