// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files in which the app and the web engine hand each other what is
//! longer than a message.

use std::fs::File;
use std::io;

#[cfg(any(target_os = "linux", target_os = "radix"))]
pub(super) use window_protocols::client::web::sealed as put;

/// A file that holds `bytes`, and how many they are. A developer's own system
/// has no engine to send it to: only a test's reads it.
///
/// # Errors
///
/// When they are more than `most`, or the file can't be made.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
pub(super) fn put(bytes: &[u8], most: u32) -> io::Result<(File, u32)> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static LAST: AtomicU64 = AtomicU64::new(0);
    let size = u32::try_from(bytes.len()).ok().filter(|size| *size <= most);
    let size = size.ok_or(io::ErrorKind::FileTooLarge)?;
    let number = LAST.fetch_add(1, Ordering::Relaxed);
    let place = std::env::temp_dir().join(format!("dukui-web-{}-{number}", std::process::id()));
    let mut options = File::options();
    let mut file = options.read(true).write(true).create_new(true).open(&place)?;
    // Where a file that is open can't go, the system's own cleaning takes it.
    let _ = std::fs::remove_file(&place);
    file.write_all(bytes)?;
    Ok((file, size))
}

/// The first `size` bytes of `file`, which is refused when they are more than
/// `most`.
///
/// # Errors
///
/// When it holds fewer, or can't be read.
pub(super) fn take(file: &File, size: u32, most: u32) -> io::Result<Vec<u8>> {
    if size > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    // A stranger says how many there are, so the memory comes only with them.
    let wanted = u64::from(size);
    if file.metadata()?.len() < wanted {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let mut bytes = vec![0; usize::try_from(size).map_err(|_| io::ErrorKind::FileTooLarge)?];
    read_at(file, &mut bytes, 0)?;
    Ok(bytes)
}

/// Fills `bytes` from the place `at` of `file` on.
///
/// # Errors
///
/// When the file ends before, or can't be read.
#[cfg(unix)]
pub(super) fn read_at(file: &File, bytes: &mut [u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, at)
}

/// Fills `bytes` from the place `at` of `file` on, which has one reader.
///
/// # Errors
///
/// When the file ends before, or can't be read.
#[cfg(not(unix))]
pub(super) fn read_at(mut file: &File, bytes: &mut [u8], at: u64) -> io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};

    file.seek(SeekFrom::Start(at))?;
    file.read_exact(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_put_in_comes_out_and_no_more_than_was_said() {
        let (file, size) = put(b"Hello, page", 64).unwrap();
        assert_eq!(take(&file, size, 64).unwrap(), b"Hello, page");
        assert_eq!(take(&file, 5, 64).unwrap(), b"Hello");
        assert!(take(&file, size, 4).is_err(), "more than it may be");
        assert!(take(&file, size + 1, 64).is_err(), "more than there is");
        assert!(put(b"Hello, page", 4).is_err());
    }
}
