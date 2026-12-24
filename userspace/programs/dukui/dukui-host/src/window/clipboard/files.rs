// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Copied files as DukUI writes them: a list of `file://` addresses with
//! one on each line (RFC 2483), whose paths are percent-encoded, since a
//! path need not be UTF-8.

use std::fmt::Write;
use std::path::{Path, PathBuf};

/// The list of `files`.
pub(super) fn listed(files: &[PathBuf]) -> String {
    let mut list = String::new();
    for file in files {
        list.push_str("file://");
        for byte in bytes_of(file) {
            if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
                list.push(char::from(byte));
            } else {
                // Writing to a string does not fail.
                let _ = write!(list, "%{byte:02X}");
            }
        }
        list.push_str("\r\n");
    }
    list
}

/// The files of `list` whose addresses are whole.
pub(super) fn files_of(list: &str) -> Vec<PathBuf> {
    list.lines().filter_map(file_of).collect()
}

fn file_of(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file://")?;
    let encoded = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = encoded.as_bytes();
    let mut path = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            path.push(u8::from_str_radix(encoded.get(at + 1..at + 3)?, 16).ok()?);
            at += 3;
        } else {
            path.push(bytes[at]);
            at += 1;
        }
    }
    path_from(path).filter(|path| path.is_absolute())
}

#[cfg(unix)]
fn bytes_of(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn path_from(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(std::ffi::OsString::from_vec(bytes).into())
}

#[cfg(windows)]
fn bytes_of(path: &Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(windows)]
fn path_from(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn files_come_back_as_they_were_listed() {
        let files = [path_from(b"/home/a b/\xffile#1".to_vec()).unwrap(), "/tmp/ä".into()];
        let list = listed(&files);
        assert_eq!(list, "file:///home/a%20b/%FFile%231\r\nfile:///tmp/%C3%A4\r\n");
        assert_eq!(files_of(&list), files);
    }

    #[test]
    fn a_line_that_names_no_file_is_left_out() {
        let list =
            "# a comment\r\nfile://localhost/a\nhttps://dukovo.org/\nfile:///b%2\nfile://c\n";
        assert_eq!(files_of(list), [PathBuf::from("/a")]);
    }
}
