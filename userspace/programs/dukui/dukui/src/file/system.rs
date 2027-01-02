// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the files' calls ask of a Unix: a file's number and the disk's, how
//! many names it has, and reads and writes at a place.

use std::ffi::OsString;
use std::fs::{self, File, FileType, Metadata};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::path::PathBuf;

/// The number of the disk that holds the file, and the file's there.
pub(super) fn numbers(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

/// When the file's content last changed, in seconds and nanoseconds.
pub(super) fn changed(metadata: &Metadata) -> (i64, i64) {
    (metadata.mtime(), metadata.mtime_nsec())
}

/// Whether the file has no name left in any folder.
pub(super) fn is_nameless(metadata: &Metadata) -> bool {
    metadata.nlink() == 0
}

/// Whether opening the file may wait for another program.
pub(super) fn waits(kind: FileType) -> bool {
    kind.is_fifo() || kind.is_socket() || kind.is_char_device()
}

/// Reads up to `part` of `file` from `at`, wherever others read it.
pub(crate) fn read_at(file: &File, part: &mut [u8], at: u64) -> io::Result<usize> {
    file.read_at(part, at)
}

/// Writes all of `part` to `file` from `at`.
pub(super) fn write_all_at(file: &File, part: &[u8], at: u64) -> io::Result<()> {
    file.write_all_at(part, at)
}

/// Where the open `file` is now, where the system says so: Linux does. On
/// Dukovo docd knows it, of the files that it serves.
pub(super) fn path_of(file: &File) -> io::Result<PathBuf> {
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// The path of these `bytes`, which any are on a Unix.
#[expect(clippy::unnecessary_wraps, reason = "Windows has no path of some bytes")]
pub(super) fn path_from(bytes: Vec<u8>) -> Option<PathBuf> {
    Some(PathBuf::from(OsString::from_vec(bytes)))
}
