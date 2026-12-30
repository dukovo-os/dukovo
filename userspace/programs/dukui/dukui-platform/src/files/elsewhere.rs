// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file call asks of a developer's macOS or Windows, where an app
//! is previewed. A file's extended attributes are left out, as on a
//! filesystem that keeps none, and its permissions are those of a new file
//! of the developer's.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
use std::time::SystemTime;

use super::FileErrorKind;

/// What the system's error `code` means to a person: its `io::ErrorKind`
/// says it.
pub(super) fn kind_of(_code: i32) -> Option<FileErrorKind> {
    None
}

pub(super) fn set_attribute(_path: &Path, _name: &str, _value: &[u8]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn attribute(_path: &Path, _name: &str) -> io::Result<Option<Vec<u8>>> {
    Err(io::ErrorKind::Unsupported.into())
}

/// What of a file's permissions a new one in its place keeps: nothing.
pub(super) struct Mode;

#[expect(clippy::unnecessary_wraps, reason = "Dukovo's can fail")]
pub(super) fn mode_of(_path: &Path, _metadata: &Metadata) -> io::Result<Mode> {
    Ok(Mode)
}

#[expect(clippy::unnecessary_wraps, reason = "Dukovo's can fail")]
pub(super) fn set_mode(_file: &File, _mode: &Mode) -> io::Result<()> {
    Ok(())
}

/// Has a file that was written keep the time of that as it is closed.
/// Windows sets it once more then, as if the file had changed after what was
/// said of it, unless the time was set by hand.
pub(super) fn keep_time(written: &File) {
    // Where it cannot be set, a person may be asked about a change that was
    // the app's own, and nothing is lost.
    let _ = written.set_modified(SystemTime::now());
}

/// Whether what the system says of `one` and `other` is of the same file, as
/// far as the standard library tells on Windows, which has no number of it.
pub(super) fn has_same_number(_one: &Metadata, _other: &Metadata) -> bool {
    true
}

/// Makes the file `path`, which must not be there.
pub(super) fn create_new(path: &Path, _private: bool) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create_new(true).open(path)
}

/// Windows opens no folder as a file; a name that a power cut takes from a
/// developer's preview is made again by the next.
#[expect(clippy::unnecessary_wraps, reason = "Dukovo's can fail")]
pub(super) fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}

/// The error of a path whose links lead to no end.
pub(super) fn too_many_links() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "the link leads back to itself")
}

/// `name`, or as many of its characters as fit `most` bytes.
pub(super) fn cut(name: &OsStr, most: usize) -> OsString {
    if name.len() <= most {
        return name.to_owned();
    }
    let name = name.to_string_lossy();
    name[..name.floor_char_boundary(most)].into()
}
