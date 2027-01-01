// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a store of versions does to the disk, and who saves a file, one thing
//! at a time, so that a test can stop it after any of them as a power cut
//! does.

use std::fs::File;
use std::io;

use file_job::files::Files;
use file_job::system::System;
use sysapi::dir::Dir;

use crate::documents::write_over;

/// The room on a drive, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// What the person can still write.
    pub free: u64,
    /// All of it.
    pub all: u64,
}

/// What can be done.
pub trait Disk: Send + Sync {
    /// Makes the folder `name` in `at`, which only the person can look into.
    ///
    /// # Errors
    ///
    /// EEXIST when something has the name, and what making it fails with.
    fn make_folder(&self, at: &Dir, name: &str) -> io::Result<()>;

    /// Makes the file `name` in `at`, open to be written this once: whoever
    /// opens it again can only read.
    ///
    /// # Errors
    ///
    /// As [`Disk::make_folder`]'s.
    fn create(&self, at: &Dir, name: &str) -> io::Result<File>;

    /// Has the empty file `to` share the content of `from`. False where the
    /// drive cannot do that.
    ///
    /// # Errors
    ///
    /// ENOSPC, and what the drive fails with.
    fn share(&self, from: &File, to: &File) -> io::Result<bool>;

    /// Writes the first `size` bytes of `from` to the empty file `to`.
    ///
    /// # Errors
    ///
    /// ENOSPC, and what the drive fails with.
    fn copy(&self, from: &File, to: &File, size: u64) -> io::Result<()>;

    /// Writes `bytes` to the empty file `to`.
    ///
    /// # Errors
    ///
    /// ENOSPC, and what the drive fails with.
    fn write(&self, to: &File, bytes: &[u8]) -> io::Result<()>;

    /// Has all of `file` on the disk.
    ///
    /// # Errors
    ///
    /// EIO when the drive does not take it.
    fn sync(&self, file: &File) -> io::Result<()>;

    /// Gives the file `name` in `at` the name `new`, which is free.
    ///
    /// # Errors
    ///
    /// EEXIST when it is not.
    fn rename(&self, at: &Dir, name: &str, new: &str) -> io::Result<()>;

    /// Has the file `new` in `at` be `name` in one step, whatever was there.
    ///
    /// # Errors
    ///
    /// What renaming it fails with. Then the old one is as it was.
    fn replace(&self, at: &Dir, new: &str, name: &str) -> io::Result<()>;

    /// Has the names in `at` on the disk.
    ///
    /// # Errors
    ///
    /// EIO when the drive does not take them.
    fn sync_folder(&self, at: &Dir) -> io::Result<()>;

    /// Removes the file `name` from `at`.
    ///
    /// # Errors
    ///
    /// ENOENT when it is not there.
    fn remove(&self, at: &Dir, name: &str) -> io::Result<()>;

    /// Removes the empty folder `name` from `at`.
    ///
    /// # Errors
    ///
    /// ENOTEMPTY when it is not empty.
    fn remove_folder(&self, at: &Dir, name: &str) -> io::Result<()>;

    /// The room on the drive `at` is on; none if it does not say.
    fn room(&self, at: &Dir) -> Option<Room>;
}

/// The computer's own drives.
#[derive(Clone, Copy, Debug)]
pub struct Direct;

impl Disk for Direct {
    fn make_folder(&self, at: &Dir, name: &str) -> io::Result<()> {
        at.make(name, 0o700)
    }

    fn create(&self, at: &Dir, name: &str) -> io::Result<File> {
        System.create(at, name, 0o400)
    }

    fn share(&self, from: &File, to: &File) -> io::Result<bool> {
        match System.share_data(from, to) {
            Ok(()) => Ok(true),
            Err(why) if why.raw_os_error() == Some(libc::ENOSPC) => Err(why),
            // Some drives say it in their own way.
            Err(_) => to.set_len(0).map(|()| false),
        }
    }

    fn copy(&self, from: &File, to: &File, size: u64) -> io::Result<()> {
        write_over(from, to, size)
    }

    fn write(&self, to: &File, bytes: &[u8]) -> io::Result<()> {
        System.write(to, 0, bytes)
    }

    fn sync(&self, file: &File) -> io::Result<()> {
        file.sync_all()
    }

    fn rename(&self, at: &Dir, name: &str, new: &str) -> io::Result<()> {
        match at.move_new(name, at, new) {
            // A drive that cannot promise to replace nothing. No other
            // program makes files here.
            Err(why) if file_job::why::is_unsupported(&why) => {
                if at.stat_at(new)?.is_some() {
                    return Err(file_job::why::error(libc::EEXIST));
                }
                at.move_to(name, at, new)
            }
            renamed => renamed,
        }
    }

    fn replace(&self, at: &Dir, new: &str, name: &str) -> io::Result<()> {
        at.move_to(new, at, name)
    }

    fn sync_folder(&self, at: &Dir) -> io::Result<()> {
        match at.sync() {
            // Some drives have nothing to write out for a folder.
            Err(why) if file_job::why::is_unsupported(&why) => Ok(()),
            synced => synced,
        }
    }

    fn remove(&self, at: &Dir, name: &str) -> io::Result<()> {
        at.unlink(name)
    }

    fn remove_folder(&self, at: &Dir, name: &str) -> io::Result<()> {
        at.remove_dir(name)
    }

    fn room(&self, at: &Dir) -> Option<Room> {
        let stats = at.statvfs().ok()?;
        let bytes = |blocks: u64| blocks.saturating_mul(stats.f_frsize);
        (stats.f_blocks > 0)
            .then(|| Room { free: bytes(stats.f_bavail), all: bytes(stats.f_blocks) })
    }
}
