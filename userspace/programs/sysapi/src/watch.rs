// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Waiting for the files of a folder to change, as inotify(7) tells of it
//! (ADR 0615): for a program that reads a small file which another writes
//! beside it and renames into place.

use std::ffi::{c_char, c_int};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::Path;

use crate::{c_path, checked};

// SAFETY: these are the C library's functions as sys/inotify.h declares
// them, in glibc and in mlibc alike; the libc crate names them only for
// Linux.
unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
}

/// `IN_MOVED_TO`: a file was renamed into the folder, or within it.
const MOVED_TO: u32 = 0x80;
/// `IN_DELETE`: a file of the folder was removed.
const DELETE: u32 = 0x200;
/// `IN_ONLYDIR`: the path must be a folder's.
const ONLY_DIR: u32 = 0x0100_0000;

/// A watch of one folder.
#[derive(Debug)]
pub struct Watch {
    file: File,
}

impl Watch {
    /// Watches `folder` from now on for files renamed into place and files
    /// removed.
    ///
    /// # Errors
    ///
    /// If there is no such folder (ENOENT, ENOTDIR), or the account has too
    /// many watches (ENOSPC, EMFILE).
    pub fn folder(folder: &Path) -> io::Result<Watch> {
        let path = c_path(folder)?;
        // IN_CLOEXEC and IN_NONBLOCK are O_CLOEXEC and O_NONBLOCK.
        // SAFETY: inotify_init1 takes a number and gives a new descriptor.
        let fd = checked(unsafe { inotify_init1(libc::O_CLOEXEC | libc::O_NONBLOCK) })?;
        // SAFETY: the descriptor is new, and nothing else holds it.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mask = MOVED_TO | DELETE | ONLY_DIR;
        // SAFETY: the descriptor is open, and the path is a C string that
        // outlives the call.
        checked(unsafe { inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) })?;
        Ok(Watch { file: File::from(fd) })
    }

    /// Takes note of the changes so far: the descriptor is readable for
    /// those made from here on. Whether there were any.
    ///
    /// # Errors
    ///
    /// If the descriptor cannot be read, which a program must not wait on
    /// again: it would stay readable.
    pub fn note(&mut self) -> io::Result<bool> {
        let mut any = false;
        let mut events = [0u8; 1024];
        loop {
            match self.file.read(&mut events) {
                Ok(0) => return Ok(any),
                Ok(_) => any = true,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(any),
                Err(err) => return Err(err),
            }
        }
    }
}

impl AsFd for Watch {
    /// Readable once the folder has changed.
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::*;
    use crate::poll::{PollFd, poll};

    #[test]
    fn a_file_renamed_into_place_is_told_and_one_being_written_is_not() {
        let folder = std::env::temp_dir().join(format!("sysapi-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let mut watch = Watch::folder(&folder).unwrap();
        let readable = |watch: &Watch| {
            let mut fds = [PollFd::new(watch.as_fd(), libc::POLLIN)];
            poll(&mut fds, Some(Duration::ZERO)).unwrap() > 0
        };
        assert!(!watch.note().unwrap() && !readable(&watch));
        fs::write(folder.join("part"), "1").unwrap();
        assert!(!readable(&watch));
        fs::rename(folder.join("part"), folder.join("now")).unwrap();
        assert!(readable(&watch));
        assert!(watch.note().unwrap() && !readable(&watch));
        fs::remove_file(folder.join("now")).unwrap();
        assert!(watch.note().unwrap());
        fs::remove_dir(&folder).unwrap();
        let gone = Watch::folder(&folder).unwrap_err();
        assert_eq!(gone.kind(), io::ErrorKind::NotFound);
    }
}
