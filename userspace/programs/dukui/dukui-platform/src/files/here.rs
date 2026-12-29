// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a file call asks of Dukovo, or of Linux, by its own names: the
//! codes of its errors, extended attributes and permission bits.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::Path;

use super::FileErrorKind;

/// What the kernel's error `code` means to a person.
#[expect(clippy::unnecessary_wraps, reason = "another system's codes mean nothing here")]
pub(super) fn kind_of(code: i32) -> Option<FileErrorKind> {
    Some(match code {
        libc::ENOENT | libc::ENOTDIR => FileErrorKind::NotFound,
        libc::EACCES | libc::EPERM | libc::EROFS => FileErrorKind::Denied,
        libc::EEXIST | libc::ENOTEMPTY => FileErrorKind::Exists,
        libc::ENOSPC | libc::EDQUOT => FileErrorKind::Full,
        libc::ENODEV | libc::ENXIO | libc::ESTALE | libc::ENOTCONN => FileErrorKind::Gone,
        libc::EFBIG => FileErrorKind::TooLarge,
        libc::EIO => FileErrorKind::Damaged,
        _ => FileErrorKind::Other,
    })
}

/// Sets the extended attribute `name` of the file at `path`: an error of
/// the kind `Unsupported` when its filesystem keeps none.
pub(super) fn set_attribute(path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
    sysapi::fs::set_xattr(path, name, value).map_err(unsupported)
}

/// The extended attribute `name` of the file at `path`, or of the one it
/// links to, if it has it: an error of the kind `Unsupported` when its
/// filesystem keeps none.
pub(super) fn attribute(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    match sysapi::fs::xattr(path, name, sysapi::fs::Link::Follow) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.raw_os_error() == Some(libc::ENODATA) => Ok(None),
        Err(error) => Err(unsupported(error)),
    }
}

/// `error`, by its kind when it says that a filesystem keeps no attributes.
fn unsupported(error: io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(libc::EOPNOTSUPP | libc::ENOSYS) => io::ErrorKind::Unsupported.into(),
        _ => error,
    }
}

/// The extended attribute that has a file's access list, which says what
/// people and groups that are not the file's own may do.
const LIST: &str = "system.posix_acl_access";

/// What of a file's permissions a new one in its place keeps.
pub(super) struct Mode {
    bits: u32,
    owner: u32,
    group: u32,
    list: Option<Vec<u8>>,
}

#[cfg(test)]
impl Mode {
    /// Makes the list one that no filesystem takes.
    pub(super) fn garble_list(&mut self) {
        self.list = Some(vec![0]);
    }
}

/// The mode of the file at `path`, of which the system says `metadata`,
/// without set-user-ID and set-group-ID, and its access list.
pub(super) fn mode_of(path: &Path, metadata: &Metadata) -> io::Result<Mode> {
    let list = match attribute(path, LIST) {
        Err(error) if error.kind() == io::ErrorKind::Unsupported => None,
        list => list?,
    };
    let bits = metadata.permissions().mode() & 0o1777;
    Ok(Mode { bits, owner: metadata.uid(), group: metadata.gid(), list })
}

pub(super) fn set_mode(file: &File, mode: &Mode) -> io::Result<()> {
    let own = file.metadata()?;
    if own.uid() != mode.owner {
        // The administrator alone may give a file away. Another person's
        // copy stays theirs.
        let _ = fchown(file, Some(mode.owner), None);
    }
    let has_group = own.gid() == mode.group || fchown(file, None, Some(mode.group)).is_ok();
    let set = |bits| file.set_permissions(Permissions::from_mode(bits));
    if has_group && mode.list.is_none() {
        return set(mode.bits);
    }
    // What the old group may do is not for the writer's, and beside a list
    // the group's bits are the most that anyone in the list may do: the group
    // may do what everyone may.
    set((mode.bits & !0o070) | ((mode.bits & 0o007) << 3))?;
    if let Some(list) = mode.list.as_ref().filter(|_| has_group) {
        // A file whose list cannot be kept is for fewer people, not for more.
        let _ = sysapi::fs::set_xattr_of(file, LIST, Some(list));
    }
    Ok(())
}

/// Has a file that was written keep the time of that as it is closed, which
/// it does here by itself.
pub(super) fn keep_time(_written: &File) {}

/// Whether what the system says of `one` and `other` is of the same file.
pub(super) fn has_same_number(one: &Metadata, other: &Metadata) -> bool {
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

/// Makes the file `path`, which must not be there, for its writer alone if
/// it is `private`.
pub(super) fn create_new(path: &Path, private: bool) -> io::Result<File> {
    let mode = if private { 0o600 } else { 0o666 };
    OpenOptions::new().read(true).write(true).create_new(true).mode(mode).open(path)
}

pub(super) fn sync_folder(folder: &Path) -> io::Result<()> {
    match File::open(folder)?.sync_all() {
        // A disk that syncs no folder, as a network drive, has no way to.
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(()),
        done => done,
    }
}

/// The error of a path whose links lead to no end.
pub(super) fn too_many_links() -> io::Error {
    io::Error::from_raw_os_error(libc::ELOOP)
}

/// The first `most` bytes of `name`.
pub(super) fn cut(name: &OsStr, most: usize) -> OsString {
    let name = name.as_bytes();
    OsString::from_vec(name[..name.len().min(most)].to_vec())
}
