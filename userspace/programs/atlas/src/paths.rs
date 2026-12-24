// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The paths of the files that DukUI hands over, from the clipboard, a drop
//! or a window that asks for a folder.

use std::fs;
use std::path::Path;

use dukui::FileRef;

/// The path of `file`, unless it has a name that is no text, which docd
/// cannot be told.
#[must_use]
pub fn of(file: &FileRef) -> Option<String> {
    // Atlas sees every file by its own path, so it is what leads to it from
    // the top.
    let below = FileRef::at("/").path_of(file)?;
    Some(format!("/{}", below.as_str()))
}

/// What the file or folder at `path` takes, in bytes, with everything in it:
/// what cannot be looked at counts for nothing.
#[must_use]
pub fn taken(path: &str) -> u64 {
    /// The bytes that what is at `path` takes, with all in it.
    fn of(path: &Path) -> u64 {
        let Ok(facts) = fs::symlink_metadata(path) else { return 0 };
        if !facts.is_dir() {
            return facts.len();
        }
        let inside = fs::read_dir(path).into_iter().flatten().flatten();
        inside.map(|entry| of(&entry.path())).sum()
    }
    of(Path::new(path))
}

#[cfg(test)]
mod tests {
    use dukui::FileRef;

    use super::{of, taken};
    use crate::scratch::Scratch;

    #[test]
    fn a_file_has_the_path_it_was_named_by() {
        assert_eq!(of(&FileRef::at("/a/b c")).as_deref(), Some("/a/b c"));
    }

    #[test]
    fn a_folder_takes_what_its_files_do() {
        let scratch = Scratch::new();
        scratch.write("old/a.txt", "12345");
        scratch.write("old/deep/b.txt", "123");
        assert_eq!(taken(&scratch.path("old")), 8);
        assert_eq!(taken(&scratch.path("old/a.txt")), 5);
        assert_eq!(taken(&scratch.path("gone")), 0);
    }
}
