// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files of the desktop's own, read within a bound and written so that a
//! reader finds the old file or the new one, never a part of either.

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) use settings_file::replace;

/// The bytes of the regular file `path`, which has at most `most`.
pub(crate) fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    // A named pipe there is not waited for.
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    settings_file::bytes_within(file, most)
}
