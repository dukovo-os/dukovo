// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an error of the system means to the person whose files a job works
//! on.

use std::io;

use file_work::said::Why;

/// What `error` says of the file it came from.
#[must_use]
pub fn why(error: &io::Error) -> Why {
    if let Some(Because(why)) = error.get_ref().and_then(|inner| inner.downcast_ref()) {
        return why.clone();
    }
    let Some(number) = error.raw_os_error() else {
        return match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Why::Full,
            // A name with a zero in it never gets to the kernel.
            io::ErrorKind::InvalidInput => Why::Name,
            _ => Why::Other(error.to_string()),
        };
    };
    match number {
        libc::EACCES | libc::EPERM => Why::Denied,
        libc::ENOENT | libc::ESTALE => Why::Missing,
        libc::EIO | libc::EUCLEAN => Why::Unreadable,
        libc::ENOSPC | libc::EDQUOT => Why::Full,
        libc::EROFS => Why::ReadOnly,
        // What FAT, exFAT and NTFS say of a character they do not take.
        libc::EINVAL | libc::ENAMETOOLONG | libc::EILSEQ => Why::Name,
        libc::EFBIG => Why::TooLarge,
        libc::EBUSY | libc::ETXTBSY => Why::InUse,
        libc::EEXIST | libc::ENOTEMPTY => Why::Taken,
        // A name that was a folder or a file a moment ago and is not now.
        libc::ELOOP | libc::ENOTDIR | libc::EISDIR => Why::Changed,
        libc::ENXIO | libc::ENODEV => Why::DriveGone,
        libc::ETIMEDOUT
        | libc::EHOSTDOWN
        | libc::EHOSTUNREACH
        | libc::ENETDOWN
        | libc::ENETUNREACH
        | libc::ENOTCONN
        | libc::ECONNRESET
        | libc::ECONNABORTED
        | libc::ECONNREFUSED
        | libc::EPIPE => Why::ServerGone,
        _ => Why::Other(error.to_string()),
    }
}

/// Whether a filesystem says by `error` that it does not do what it was
/// asked at all, so that asking again for another file is of no use.
#[must_use]
pub fn is_unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EOPNOTSUPP | libc::EINVAL | libc::ENOSYS | libc::ENOTTY | libc::EXDEV)
    )
}

/// An error of the system, by its number.
#[must_use]
pub fn error(number: i32) -> io::Error {
    io::Error::from_raw_os_error(number)
}

/// What a job found out by itself, on the way an error of the system goes.
#[derive(Debug)]
struct Because(Why);

impl std::fmt::Display for Because {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

impl std::error::Error for Because {}

/// An error for which [`why`] says `why`.
#[must_use]
pub fn because(why: Why) -> io::Error {
    io::Error::other(Because(why))
}

#[cfg(test)]
mod tests {
    use file_work::said::Why;

    use super::{because, error, is_unsupported, why};

    #[test]
    fn an_error_is_told_in_the_persons_terms() {
        assert_eq!(why(&error(libc::EACCES)), Why::Denied);
        assert_eq!(why(&error(libc::EDQUOT)), Why::Full);
        assert_eq!(why(&error(libc::ENXIO)), Why::DriveGone);
        assert_eq!(why(&std::io::Error::other("odd")), Why::Other("odd".into()));
        assert_eq!(why(&std::io::ErrorKind::InvalidInput.into()), Why::Name);
        assert_eq!(why(&because(Why::NoLinks)), Why::NoLinks);
        assert!(is_unsupported(&error(libc::EXDEV)));
        assert!(!is_unsupported(&error(libc::EIO)));
    }
}
