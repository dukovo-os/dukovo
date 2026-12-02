// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What unpacking needs of the filesystem that the standard library does
//! not give: Btrfs subvolumes and snapshots, and extended attributes. On
//! Dukovo they are radix-directory(2)'s calls; the tests use a folder of
//! the build machine that keeps the attributes in a map. Files, folders
//! and links are made through `std::fs` on both.

use std::io;
use std::path::Path;
use std::time::Duration;

/// Subvolumes and attributes.
pub(crate) trait Store {
    /// Whether `dir` is on a Btrfs filesystem.
    fn is_btrfs(&self, dir: &Path) -> io::Result<bool>;

    /// Makes an empty subvolume at `path`, a name not in use.
    fn make_subvolume(&self, path: &Path) -> io::Result<()>;

    /// Makes `to`, a name not in use, a snapshot of the subvolume `from`.
    fn snapshot(&self, from: &Path, to: &Path, read_only: bool) -> io::Result<()>;

    /// Removes the subvolume at `path` with all it holds. Fails with
    /// EBUSY while a program has something in it open.
    fn remove_subvolume(&self, path: &Path) -> io::Result<()>;

    /// Sets the extended attribute `name` of the file at `path`, itself
    /// and not what a symbolic link points to.
    fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()>;

    /// Sets the modification time of the file at `path` to `modified`, a
    /// time since 1970, itself and not what a symbolic link points to.
    fn set_modified(&self, path: &Path, modified: Duration) -> io::Result<()>;
}

#[cfg(target_os = "radix")]
pub(crate) use radix::Radix;

#[cfg(target_os = "radix")]
mod radix {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::time::Duration;

    use radix_abi::capability::Rights;
    use radix_abi::directory::{self, AttributeFlags, PathFlags};

    use super::Store;
    use crate::subvolume;
    use crate::sys::{self, SYS};

    /// The folder that holds `path`, open with the right to write, which
    /// making a subvolume, setting an attribute and setting a time need and
    /// the C library's `open` does not give, and the last name of `path`.
    fn place(path: &Path) -> io::Result<(File, &[u8])> {
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a name"))?;
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let rights = Rights::READ.union(Rights::WRITE);
        Ok((sys::open_with_rights(parent, rights)?, name.as_bytes()))
    }

    /// The directory calls of radix-directory(2) on the system's own Btrfs.
    pub(crate) struct Radix;

    impl Store for Radix {
        fn is_btrfs(&self, dir: &Path) -> io::Result<bool> {
            let info = subvolume::info(dir).map_err(|fail| io::Error::other(fail.message))?;
            Ok(info.is_some())
        }

        fn make_subvolume(&self, path: &Path) -> io::Result<()> {
            let (dir, name) = place(path)?;
            directory::make_subvolume(&SYS, sys::slot_of(dir.as_raw_fd()), name)
                .map_err(sys::io_error)
        }

        fn snapshot(&self, from: &Path, to: &Path, read_only: bool) -> io::Result<()> {
            let source = File::open(from)?;
            let (dir, name) = place(to)?;
            let (source, dir) = (sys::slot_of(source.as_raw_fd()), sys::slot_of(dir.as_raw_fd()));
            directory::snapshot(&SYS, source, b".", dir, name, read_only).map_err(sys::io_error)
        }

        fn remove_subvolume(&self, path: &Path) -> io::Result<()> {
            let (dir, name) = place(path)?;
            directory::remove_subvolume(&SYS, sys::slot_of(dir.as_raw_fd()), name)
                .map_err(sys::io_error)
        }

        fn set_attribute(&self, path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
            let (dir, last) = place(path)?;
            let slot = sys::slot_of(dir.as_raw_fd());
            let flags = AttributeFlags::NO_FOLLOW;
            directory::set_attribute(&SYS, slot, last, flags, name.as_bytes(), value)
                .map_err(sys::io_error)
        }

        fn set_modified(&self, path: &Path, modified: Duration) -> io::Result<()> {
            let (dir, last) = place(path)?;
            let slot = sys::slot_of(dir.as_raw_fd());
            // A time past what 64 bits of nanoseconds hold is the latest
            // one the kernel takes.
            let nanos = u64::try_from(modified.as_nanos()).unwrap_or(u64::MAX);
            directory::set_times(&SYS, slot, last, nanos, nanos, PathFlags::NO_FOLLOW)
                .map_err(sys::io_error)
        }
    }
}
