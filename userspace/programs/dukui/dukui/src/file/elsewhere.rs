// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the files' calls have of Windows, for an app shown there to its
//! developer: a file is known again by when it was made, since the
//! standard library gives no number of it.

use std::fs::{File, FileType, Metadata};
use std::io;
use std::os::windows::fs::FileExt;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

pub(super) fn numbers(_metadata: &Metadata) -> (u64, u64) {
    (0, 0)
}

pub(super) fn changed(metadata: &Metadata) -> (i64, i64) {
    let changed = metadata.modified().ok();
    let since = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
    (i64::try_from(since.as_secs()).unwrap_or(i64::MAX), i64::from(since.subsec_nanos()))
}

pub(super) fn is_nameless(_metadata: &Metadata) -> bool {
    false
}

pub(super) fn waits(_kind: FileType) -> bool {
    false
}

pub(crate) fn read_at(file: &File, part: &mut [u8], at: u64) -> io::Result<usize> {
    file.seek_read(part, at)
}

pub(super) fn write_all_at(file: &File, mut part: &[u8], mut at: u64) -> io::Result<()> {
    while !part.is_empty() {
        let written = file.seek_write(part, at)?;
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        part = &part[written..];
        at += written as u64;
    }
    Ok(())
}

pub(super) fn path_of(_file: &File) -> io::Result<PathBuf> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn path_from(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}
