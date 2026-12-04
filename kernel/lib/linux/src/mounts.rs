// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The flags of `mount` and `umount2`, and which call Linux's `path_mount`
//! makes of a set of them (ADR 0639), in the order its checks run:
//! the host-testable half of the Linux table's `mounts` module, which asks
//! the views to do what it says.
//!
//! - [`classify_mount`] strips the magic number old callers give, refuses
//!   `MS_NOUSER`, and picks the operation: a bind (`MS_BIND`, with
//!   `MS_REC` for the tree), a change of a bind's flags (`MS_REMOUNT` with
//!   `MS_BIND`), a remount of a filesystem (`MS_REMOUNT` alone), a change
//!   of propagation (`MS_SHARED`, `MS_PRIVATE`, `MS_SLAVE` or
//!   `MS_UNBINDABLE`, one of them, and nothing but `MS_REC` and
//!   `MS_SILENT` beside it), a move (`MS_MOVE`), or a new mount of a
//!   filesystem type.
//! - [`fs_type`] says which of the types Dukovo mounts a name is.
//! - [`classify_umount`] checks `umount2`'s flags.
//! - [`check_flags`] is what `path_mount` refuses before it asks for
//!   privilege, which [`classify_mount`]'s rest follows.
//! - [`directory_after`] says what a working directory's text is once the
//!   root has moved, as `chroot` and `pivot_root` move it.

use crate::errno::{EINVAL, ENAMETOOLONG};

/// Mount read-only.
pub const MS_RDONLY: u64 = 1;
/// Ignore set-user-ID and set-group-ID bits.
pub const MS_NOSUID: u64 = 2;
/// Do not allow access to device files.
pub const MS_NODEV: u64 = 4;
/// Do not allow programs to be run.
pub const MS_NOEXEC: u64 = 8;
/// Writes are synchronous.
pub const MS_SYNCHRONOUS: u64 = 16;
/// Change the flags of a mount.
pub const MS_REMOUNT: u64 = 32;
/// Mandatory locking.
pub const MS_MANDLOCK: u64 = 64;
/// Directory changes are synchronous.
pub const MS_DIRSYNC: u64 = 128;
/// Do not follow symbolic links.
pub const MS_NOSYMFOLLOW: u64 = 256;
/// Do not update access times.
pub const MS_NOATIME: u64 = 1024;
/// Do not update directory access times.
pub const MS_NODIRATIME: u64 = 2048;
/// Make the place appear at another path as well.
pub const MS_BIND: u64 = 4096;
/// Move a mount to another path.
pub const MS_MOVE: u64 = 8192;
/// With `MS_BIND` or a propagation flag: the mounts beneath too.
pub const MS_REC: u64 = 16384;
/// Say nothing of errors.
pub const MS_SILENT: u64 = 32768;
/// Make the mount unbindable.
pub const MS_UNBINDABLE: u64 = 1 << 17;
/// Make the mount private.
pub const MS_PRIVATE: u64 = 1 << 18;
/// Make the mount a slave.
pub const MS_SLAVE: u64 = 1 << 19;
/// Make the mount shared.
pub const MS_SHARED: u64 = 1 << 20;
/// Not for a program: Linux's internal flag for what no program mounts.
pub const MS_NOUSER: u64 = 1 << 31;
/// The magic number old programs put in the high half of the flags.
pub const MS_MGC_VAL: u64 = 0xc0ed_0000;
/// The high half of the flags, where the magic number is.
pub const MS_MGC_MSK: u64 = 0xffff_0000;

/// `umount2`: take it away even if busy.
pub const MNT_FORCE: u64 = 1;
/// `umount2`: take it away now, and clean up when it is not busy.
pub const MNT_DETACH: u64 = 2;
/// `umount2`: mark it as expired.
pub const MNT_EXPIRE: u64 = 4;
/// `umount2`: do not follow a symbolic link at the path.
pub const UMOUNT_NOFOLLOW: u64 = 8;

/// What a call to `mount` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Make a place appear at the target: the tree under it too if
    /// `recursive`.
    Bind {
        /// `MS_REC`.
        recursive: bool,
    },
    /// Change the flags of the mount at the target (`MS_REMOUNT |
    /// MS_BIND`): read-only if `read_only`.
    Reconfigure {
        /// `MS_RDONLY`.
        read_only: bool,
    },
    /// Remount the filesystem at the target (`MS_REMOUNT` alone), which
    /// changes its superblock.
    Remount,
    /// Change how the mount at the target propagates.
    Propagation,
    /// Move the mount at the source to the target.
    Move,
    /// Mount a new filesystem of the type given.
    New {
        /// `MS_RDONLY`.
        read_only: bool,
    },
}

/// What `path_mount` refuses before it asks the caller's privilege: a call
/// with `MS_NOUSER`, which no program mounts. The rest of the flags are
/// read after the privilege is, by [`classify_mount`].
///
/// # Errors
///
/// EINVAL.
pub fn check_flags(flags: u64) -> Result<(), i32> {
    let flags = if flags & MS_MGC_MSK == MS_MGC_VAL { flags & !MS_MGC_MSK } else { flags };
    if flags & MS_NOUSER != 0 { Err(EINVAL) } else { Ok(()) }
}

/// The operation `flags` ask `mount` for, by `path_mount`'s order.
///
/// # Errors
///
/// EINVAL for `MS_NOUSER`, and for a propagation flag with any flag beside
/// it but `MS_REC` and `MS_SILENT`, or with more than one propagation flag.
pub fn classify_mount(flags: u64) -> Result<Op, i32> {
    let flags = if flags & MS_MGC_MSK == MS_MGC_VAL { flags & !MS_MGC_MSK } else { flags };
    if flags & MS_NOUSER != 0 {
        return Err(EINVAL);
    }
    let read_only = flags & MS_RDONLY != 0;
    if flags & (MS_REMOUNT | MS_BIND) == MS_REMOUNT | MS_BIND {
        return Ok(Op::Reconfigure { read_only });
    }
    if flags & MS_REMOUNT != 0 {
        return Ok(Op::Remount);
    }
    if flags & MS_BIND != 0 {
        return Ok(Op::Bind { recursive: flags & MS_REC != 0 });
    }
    let propagation = MS_SHARED | MS_PRIVATE | MS_SLAVE | MS_UNBINDABLE;
    if flags & propagation != 0 {
        let kind = flags & !(MS_REC | MS_SILENT);
        if kind & !propagation != 0 || !kind.is_power_of_two() {
            return Err(EINVAL);
        }
        return Ok(Op::Propagation);
    }
    if flags & MS_MOVE != 0 {
        return Ok(Op::Move);
    }
    Ok(Op::New { read_only })
}

/// A filesystem type a program names to `mount`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsType {
    /// `tmpfs`: a memory filesystem of its own.
    Tmpfs,
    /// `proc`: the process's Linux `/proc`.
    Proc,
    /// `sysfs`: its `/sys`.
    Sysfs,
    /// `cgroup2`: its `/sys/fs/cgroup`.
    Cgroup2,
    /// `mqueue`: refused until message queues exist.
    Mqueue,
    /// Any other: refused.
    Other,
}

/// Which type `name` is.
pub fn fs_type(name: &[u8]) -> FsType {
    match name {
        b"tmpfs" => FsType::Tmpfs,
        b"proc" => FsType::Proc,
        b"sysfs" => FsType::Sysfs,
        b"cgroup2" => FsType::Cgroup2,
        b"mqueue" => FsType::Mqueue,
        _ => FsType::Other,
    }
}

/// What `umount2`'s flags ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Umount {
    /// `MNT_DETACH`: take what lies on top of it too.
    pub detach: bool,
    /// `MNT_FORCE`.
    pub force: bool,
    /// `UMOUNT_NOFOLLOW`: a link at the path is not followed.
    pub no_follow: bool,
}

/// The meaning of `umount2`'s `flags`.
///
/// # Errors
///
/// EINVAL for a flag it does not take, and for `MNT_EXPIRE`, which Dukovo
/// keeps no list of expired mounts for.
pub fn classify_umount(flags: u64) -> Result<Umount, i32> {
    let known = MNT_FORCE | MNT_DETACH | MNT_EXPIRE | UMOUNT_NOFOLLOW;
    if flags & !known != 0 || flags & MNT_EXPIRE != 0 {
        return Err(EINVAL);
    }
    Ok(Umount {
        detach: flags & MNT_DETACH != 0,
        force: flags & MNT_FORCE != 0,
        no_follow: flags & UMOUNT_NOFOLLOW != 0,
    })
}

/// The part of `path`, a path from a root (names joined by `/`, with or
/// without a leading one), that is names: no slash at its start or end.
fn names(path: &[u8]) -> &[u8] {
    let start = path.iter().position(|&b| b != b'/').unwrap_or(path.len());
    let path = &path[start..];
    let end = path.iter().rposition(|&b| b != b'/').map_or(0, |at| at + 1);
    &path[..end]
}

/// Whether `path` is `at` or lies beneath it, both as [`names`] has them.
fn beneath(path: &[u8], at: &[u8]) -> bool {
    path.starts_with(at) && (path.len() == at.len() || at.is_empty() || path[at.len()] == b'/')
}

/// The text of a working directory once the root has moved to `new`: both
/// are paths from the old root (names joined by `/`, with or without a
/// leading one), and the text it writes to `out` is a path from the new
/// root that starts with `/`, `/` for the root itself. Returns its length.
///
/// - At or beneath `new`: the old text without the prefix `new` makes.
/// - Elsewhere, if the old root is attached at `put_old` (a path from the
///   new root) as `pivot_root` does: the old tree is there, so the old
///   text follows `put_old`'s.
/// - Otherwise, `/`: no path leads to it.
///
/// # Errors
///
/// ENAMETOOLONG if the text does not fit `out`.
pub fn directory_after(
    cwd: &[u8],
    new: &[u8],
    put_old: Option<&[u8]>,
    out: &mut [u8],
) -> Result<usize, i32> {
    let (cwd, new) = (names(cwd), names(new));
    let mut len = 0;
    let mut put = |bytes: &[u8]| -> Result<(), i32> {
        let to = out.get_mut(len..len + bytes.len()).ok_or(ENAMETOOLONG)?;
        to.copy_from_slice(bytes);
        len += bytes.len();
        Ok(())
    };
    if beneath(cwd, new) {
        let rest = &cwd[new.len()..];
        if rest.is_empty() {
            put(b"/")?;
        } else if rest[0] == b'/' {
            put(rest)?;
        } else {
            put(b"/")?;
            put(rest)?;
        }
    } else if let Some(old) = put_old {
        let old = names(old);
        put(b"/")?;
        put(old)?;
        if !old.is_empty() && !cwd.is_empty() {
            put(b"/")?;
        }
        put(cwd)?;
    } else {
        put(b"/")?;
    }
    Ok(len)
}
