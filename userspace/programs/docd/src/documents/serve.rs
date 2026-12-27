// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's side of `/documents`: a [`Tree`] as the files of a
//! filesystem that a program serves.

use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsFd, OwnedFd};

use folder_server::{Begins, Changes, Errno, FileAttr, Files, Listed, Made, ROOT, Space, Who};

use super::Tree;
use super::nodes;

/// The notification by which a server that takes a connection over gets what
/// the one before it read and did not answer (`FUSE_NOTIFY_RESEND`).
const RESEND: i32 = 7;

/// Serves `tree` on `connection` until the app is gone. `begins` says whether
/// an earlier docd served there.
///
/// # Errors
///
/// What the connection fails with.
pub fn serve(tree: Tree, connection: OwnedFd, begins: Begins) -> io::Result<()> {
    if begins == Begins::Going {
        resend(&connection)?;
    }
    folder_server::serve(&folder_server::Tree::alone(Box::new(tree)), connection, begins)
}

fn resend(connection: impl AsFd) -> io::Result<()> {
    // An answer to no request: its length, the notification, no number.
    let mut said = [0; 16];
    said[..4].copy_from_slice(&16_u32.to_le_bytes());
    said[4..8].copy_from_slice(&RESEND.to_le_bytes());
    sysapi::fd::write(connection, &said).map(drop)
}

/// The number of `error` for the kernel.
fn number(error: &io::Error) -> Errno {
    let of_kind = match error.kind() {
        io::ErrorKind::InvalidInput => libc::EINVAL,
        _ => libc::EIO,
    };
    match error.raw_os_error().unwrap_or(of_kind) {
        // These would say that the whole folder is gone, and not one drive or
        // file in it.
        lost if folder_server::is_lost(lost) => libc::EIO,
        other => other,
    }
}

/// A name as this system's programs have it. Others are not shown, as in no
/// list of files here.
fn text(name: &OsStr) -> Result<&str, Errno> {
    name.to_str().ok_or(libc::EILSEQ)
}

impl Files for Tree {
    fn keeps(&self) -> std::time::Duration {
        // What is taken back is gone at the next look.
        std::time::Duration::ZERO
    }

    fn reads_ahead(&self) -> bool {
        // The files are here, and what another program writes to one is seen
        // by the app at its next read.
        false
    }

    fn look_up(&mut self, _: Who, folder: u64, name: &OsStr) -> Result<FileAttr, Errno> {
        let name = name.to_str().ok_or(libc::ENOENT)?;
        self.look(folder, name).map_err(|error| number(&error))
    }

    fn forget(&mut self, node: u64, count: u64) {
        Tree::forget(self, node, count);
    }

    fn attributes(&mut self, _: Who, node: u64) -> Result<FileAttr, Errno> {
        self.attr(node).map_err(|error| number(&error))
    }

    fn set(&mut self, _: Who, node: u64, changes: &Changes) -> Result<FileAttr, Errno> {
        self.change(node, changes).map_err(|error| number(&error))
    }

    fn read_link(&mut self, _: Who, node: u64) -> Result<Vec<u8>, Errno> {
        self.target(node).map(String::into_bytes).map_err(|error| number(&error))
    }

    fn make(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        made: Made<'_>,
        mode: u32,
    ) -> Result<FileAttr, Errno> {
        match made {
            Made::Folder => {
                self.make_folder(folder, text(name)?, mode).map_err(|error| number(&error))
            }
            Made::Link(_) | Made::Fifo | Made::Socket => Err(libc::EPERM),
        }
    }

    fn remove(&mut self, _: Who, folder: u64, name: &OsStr, is_folder: bool) -> Result<(), Errno> {
        Tree::remove(self, folder, text(name)?, is_folder).map_err(|error| number(&error))
    }

    fn rename(
        &mut self,
        _: Who,
        from: (u64, &OsStr),
        to: (u64, &OsStr),
        replace: bool,
    ) -> Result<(), Errno> {
        let (from, to) = ((from.0, text(from.1)?), (to.0, text(to.1)?));
        Tree::rename(self, from, to, replace).map_err(|error| number(&error))
    }

    fn open(&mut self, _: Who, node: u64, flags: i32) -> Result<u64, Errno> {
        let write = flags & libc::O_ACCMODE != libc::O_RDONLY;
        Tree::open(self, node, write).map_err(|error| number(&error))
    }

    fn create(
        &mut self,
        _: Who,
        folder: u64,
        name: &OsStr,
        mode: u32,
        flags: i32,
    ) -> Result<(FileAttr, u64), Errno> {
        let name = text(name)?;
        match Tree::create(self, folder, name, mode).map_err(|error| number(&error)) {
            // It came there since the kernel looked, and any will do.
            Err(libc::EEXIST) if flags & libc::O_EXCL == 0 => {
                let attr = self.look(folder, name).map_err(|error| number(&error))?;
                let opened = Tree::open(self, attr.ino, true).map_err(|error| number(&error));
                let opened = opened.inspect_err(|_| Tree::forget(self, attr.ino, 1))?;
                Ok((attr, opened))
            }
            made => made,
        }
    }

    fn read(&mut self, handle: u64, offset: u64, size: u32) -> Result<Vec<u8>, Errno> {
        Tree::read(self, handle, offset, size as usize).map_err(|error| number(&error))
    }

    fn write(&mut self, handle: u64, offset: u64, data: &[u8]) -> Result<u32, Errno> {
        Tree::write(self, handle, offset, data).map_err(|error| number(&error))?;
        u32::try_from(data.len()).map_err(|_| libc::EINVAL)
    }

    fn sync(&mut self, handle: u64) -> Result<(), Errno> {
        Tree::sync(self, handle).map_err(|error| number(&error))
    }

    fn close(&mut self, handle: u64) -> Result<(), Errno> {
        Tree::close(self, handle);
        Ok(())
    }

    fn list(&mut self, _: Who, node: u64) -> Result<Vec<Listed>, Errno> {
        Tree::list(self, node).map_err(|error| number(&error))
    }

    fn space(&mut self, _: Who, _: u64) -> Result<Space, Errno> {
        let room = self.room().map_err(|error| number(&error))?;
        Ok(Space {
            block: u32::try_from(room.f_frsize).unwrap_or(4096),
            blocks: room.f_blocks,
            free: room.f_bfree,
            available: room.f_bavail,
            files: room.f_files,
            files_free: room.f_ffree,
            name_max: u32::try_from(room.f_namemax).unwrap_or(255),
        })
    }

    fn end(&mut self) {}
}

const _: () = assert!(ROOT == nodes::ROOT, "one number for the top of both");
