// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder for what programs of the app's keep for a while.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// How many folders of one process are tried before there is no place for
/// another.
const FOLDERS_MOST: u32 = 1000;

/// A folder of this process's own among what is temporary, which goes with
/// this and with all that is in it.
#[derive(Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// One whose name begins with `name`. Nobody else on the computer sees
    /// what is in it: the app's pictures, and what was typed in it.
    ///
    /// # Errors
    ///
    /// When it cannot be made.
    pub fn new(name: &str) -> io::Result<Folder> {
        let mut number = 0;
        loop {
            let name = format!("{name}-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match own().create(&path) {
                Ok(()) => return Ok(Folder(path)),
                // It is another of this process's, or was left by one that
                // had its number.
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && number < FOLDERS_MOST =>
                {
                    number += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// What makes a folder that its owner alone enters. Windows has what is
/// temporary in a folder of each person's own.
fn own() -> fs::DirBuilder {
    #[cfg_attr(not(unix), expect(unused_mut, reason = "it is made as it is there"))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("{} stays: {error}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_new_each_time_and_goes_with_what_is_in_it() {
        let [one, other] = [(); 2].map(|()| Folder::new("app-watch-folder").unwrap());
        assert_ne!(one.path(), other.path());
        fs::write(one.path().join("a"), "").unwrap();
        let path = one.path().to_owned();
        drop(one);
        assert!(!path.exists() && other.path().exists());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_on_the_computer_sees_what_is_in_it() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = Folder::new("app-watch-own").unwrap();
        let mode = fs::metadata(folder.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
