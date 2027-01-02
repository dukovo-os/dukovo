// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's own interface (radix-ipc(7)), for what the C library does
//! not wrap: CPU affinity, I/O priority and tracing (radix-process(2)),
//! and clearing the kernel log (radix-kernel-log(2)). The calls go
//! through `radix_abi`'s wrappers, generated from `abi/*.ridl`, with
//! sysapi's `SYS`.
//!
//! Built for another system (the unit tests run on the build machine),
//! every call fails with no_such_syscall.

use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, MountFlags, OpenFlags};
use radix_abi::errors::{File, Kernel};
use radix_abi::{Status, startup};

pub use sysapi::kernel::SYS;

/// The slot of the program's own process.
pub const SLOT_PROCESS: u32 = startup::SLOT_PROCESS;

/// The slot of file descriptor `fd` (radix-posix(7)).
pub fn slot_of(fd: i32) -> u32 {
    startup::SLOT_FD_BASE + fd as u32
}

/// Mounts the filesystem of `kind` on the block device in slot `source` at
/// `path` beneath the directory in slot `base`. With an `owner`, a user's
/// number, all that is on it is theirs alone, which only a filesystem that
/// keeps no owners takes (ADR 1223).
///
/// # Errors
///
/// What radix-directory(2)'s `mount` and `mount_owned` fail with.
pub fn mount_disk(
    base: u32,
    path: &[u8],
    kind: &[u8],
    source: u32,
    flags: MountFlags,
    owner: Option<u32>,
) -> Result<(), Status> {
    match owner {
        Some(owner) => directory::mount_owned(&SYS, base, path, kind, source, flags, owner),
        None => directory::mount(&SYS, base, path, kind, source, flags),
    }
}

/// Has the folder in slot `folder` lead to none of the sockets in it, by
/// way of the empty slot `spare` (ADR 1482): a program that is given a
/// folder has its files, and not whoever listens there. A file is as it
/// was.
///
/// # Errors
///
/// What radix-directory(2)'s `without_sockets` fails with.
pub fn bar_sockets(folder: u32, spare: u32) -> Result<(), Status> {
    if capability::info(&SYS, folder)?.kind != ObjectKind::Directory {
        return Ok(());
    }
    without_sockets(folder, spare)?;
    capability::delete(&SYS, folder)?;
    capability::move_to(&SYS, spare, folder)
}

/// Puts the folder in slot `folder` into the empty slot `to`, from where it
/// leads to none of the sockets in it: [`bar_sockets`] for who keeps the folder
/// as it is.
///
/// # Errors
///
/// As [`bar_sockets`]'s.
pub fn without_sockets(folder: u32, to: u32) -> Result<(), Status> {
    directory::without_sockets(&SYS, folder, to).map(drop)
}

/// The name of slot `slot` of a program's capability space: `fd N` for a
/// descriptor's, the startup slots by what they hold (radix-startup(2)).
pub fn slot_name(slot: u32) -> String {
    if slot >= startup::SLOT_FD_BASE {
        return format!("fd {}", slot - startup::SLOT_FD_BASE);
    }
    let name = match slot {
        startup::SLOT_THREAD => "thread",
        startup::SLOT_SPACE => "space",
        startup::SLOT_RANDOM => "random",
        startup::SLOT_LOG => "log",
        startup::SLOT_PROCESS => "process",
        startup::SLOT_ROOT => "root",
        _ => return format!("slot {slot}"),
    };
    name.to_string()
}

/// A status's error by name, `no_such_file` or `file.not_found`, and
/// its detail if it has one.
pub fn status_name(status: u64) -> String {
    let status = Status(status);
    let name = if let Some(error) = Kernel::from_status(status) {
        error.name().to_string()
    } else if let Some(error) = File::from_status(status) {
        format!("file.{}", error.name())
    } else {
        format!("error {:#x}", status.0)
    };
    match status.detail() {
        0 => name,
        detail => format!("{name} ({detail})"),
    }
}

/// The errno a status maps to, as the C library maps it.
pub fn errno_of(status: Status) -> i32 {
    if let Some(error) = Kernel::from_status(status) {
        error.errno()
    } else if let Some(error) = File::from_status(status) {
        error.errno()
    } else {
        libc::EIO
    }
}

/// A status as an I/O error.
pub fn io_error(status: Status) -> std::io::Error {
    std::io::Error::from_raw_os_error(errno_of(status))
}

/// Opens the directory `path` with the control right, which the C
/// library's `open` never asks for and trimming a filesystem or replacing
/// one of its disks needs (radix-directory(2)). Fails with permission
/// denied when the root has no such right to hand on.
pub fn open_control(path: &Path) -> std::io::Result<std::fs::File> {
    open_with_rights(path, Rights::READ.union(Rights::CONTROL))
}

/// Opens the directory `path` with `rights`, which the C library's `open`
/// never widens beyond reading: it opens `path` again from the root, into
/// the slot of a descriptor the C library opened, which then closes it.
/// Fails with permission denied when the root has no such rights to hand
/// on.
pub fn open_with_rights(path: &Path, rights: Rights) -> std::io::Result<std::fs::File> {
    let absolute = std::fs::canonicalize(path)?;
    let dir = std::fs::File::open(&absolute)?;
    let slot = slot_of(dir.as_raw_fd());
    let text = match absolute.as_os_str().as_bytes().strip_prefix(b"/") {
        Some([]) | None => b".".as_slice(),
        Some(rest) => rest,
    };
    let _ = capability::delete(&SYS, slot);
    directory::open(&SYS, startup::SLOT_ROOT, text, OpenFlags::DIRECTORY, rights, slot, 0)
        .map_err(io_error)?;
    Ok(dir)
}
