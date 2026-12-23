// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files of an app's folder, which may hold anything: each is read up to a
//! size its reader names, so that no file makes `dukovo` take all memory.

use std::io::Read;
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};

/// The text of `path`, of at most `most` bytes.
///
/// # Errors
///
/// If it cannot be read, is not UTF-8, or is larger.
pub fn read(path: &Path, most: u64) -> Result<String> {
    let context = || format!("reading {}", path.display());
    let file = std::fs::File::open(path).context(context)?;
    let mut text = String::new();
    // One byte more than is allowed tells a larger file from one that fits.
    file.take(most + 1).read_to_string(&mut text).context(context)?;
    if text.len() as u64 > most {
        return Err(Error::new(format!("{} is larger than {most} bytes", path.display())));
    }
    Ok(text)
}

/// The folder of the Cargo workspace that `folder` belongs to: the nearest
/// at or above it whose `Cargo.toml` has a `[workspace]` table.
#[must_use]
pub fn workspace_of(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|folder| {
            read(&folder.join("Cargo.toml"), CARGO_TOML_MOST)
                .ok()
                .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
                .is_some_and(|document| document.contains_key("workspace"))
        })
        .map(Path::to_path_buf)
}

/// Far more than a `Cargo.toml` written by a person holds.
pub const CARGO_TOML_MOST: u64 = 1 << 20;

/// A folder of a test's own, gone when the test ends.
#[cfg(test)]
pub struct Scratch(pub PathBuf);

#[cfg(test)]
impl Scratch {
    /// An empty folder; `name` is one test's alone.
    pub fn new(name: &str) -> Scratch {
        let folder =
            std::env::temp_dir().join(format!("dukovo-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    /// Writes `text` to `path` below the folder.
    pub fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// What is in `path` below the folder.
    pub fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.join(path)).unwrap()
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_larger_than_its_reader_takes_is_refused() {
        let folder = Scratch::new("outside");
        folder.write("a", "12345");
        assert_eq!(read(&folder.0.join("a"), 5).unwrap(), "12345");
        let why = read(&folder.0.join("a"), 4).unwrap_err();
        assert!(why.message.ends_with("is larger than 4 bytes"), "{why}");
    }

    #[test]
    fn a_workspace_is_the_nearest_folder_that_says_it_is_one() {
        let folder = Scratch::new("workspace");
        folder.write("Cargo.toml", "[workspace]\nmembers = [\"app\"]\n");
        folder.write("app/Cargo.toml", "[package]\nname = \"app\"\n");
        assert_eq!(workspace_of(&folder.0.join("app")), Some(folder.0.clone()));
    }
}
