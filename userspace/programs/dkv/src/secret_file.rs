// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writing the file of a secret key: only its owner may read it, it is
//! there whole or not at all, and it takes the place of no other. A key
//! lost to another, or cut short by a full disk, signs nothing again.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// Makes the file `path`, which must not be there, and which on Unix only
/// its owner may read. It is there with all of `text` or not at all, so that
/// neither a full disk nor another program that reads it finds half a key.
///
/// # Errors
///
/// If it is there already ([`ErrorKind::AlreadyExists`]), or cannot be
/// written.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    let beside = beside(path);
    match fs::remove_file(&beside) {
        // Left by a process of the same number that was stopped.
        Ok(()) => {}
        Err(why) if why.kind() == ErrorKind::NotFound => {}
        Err(why) => return Err(why),
    }
    let made = write_new(&beside, text).and_then(|()| {
        // A link takes the place of no file, which moving one would.
        match fs::hard_link(&beside, path) {
            // A USB stick's file system has no links.
            Err(why) if why.kind() != ErrorKind::AlreadyExists => write_new(path, text),
            done => done,
        }
    });
    // What cannot be removed only its owner may read, as the key.
    let _ = fs::remove_file(&beside);
    made
}

/// The file beside `path` that this process writes first.
fn beside(path: &Path) -> PathBuf {
    let mut beside = path.as_os_str().to_owned();
    beside.push(format!(".{}.new", std::process::id()));
    PathBuf::from(beside)
}

/// Writes `text` to the file `path`, which must not be there, and takes it
/// away again if it cannot be written whole.
fn write_new(path: &Path, text: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    if written.is_err() {
        // The write's failure is what is told, whether or not this works.
        let _ = fs::remove_file(path);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_file_is_written_whole_and_takes_the_place_of_none() {
        let folder = std::env::temp_dir().join(format!("dkv-secret-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let path = folder.join("a.key");
        // What a stopped process left is no obstacle.
        fs::write(beside(&path), "half").unwrap();
        write(&path, "one").unwrap();
        #[cfg(unix)]
        {
            let mode = std::os::unix::fs::MetadataExt::mode(&fs::metadata(&path).unwrap());
            assert_eq!(mode & 0o777, 0o600);
        }
        let again = write(&path, "two").unwrap_err();
        assert_eq!(again.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&path).unwrap(), "one");
        assert!(!beside(&path).exists());
        fs::remove_dir_all(&folder).unwrap();
    }
}
