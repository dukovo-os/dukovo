// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Btrfs keeps of a subvolume (ADR 0461), as radix-directory(2) gives
//! it. Built for another system, where the unit tests run, no file is in a
//! subvolume.

use std::fs;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use radix_abi::directory::{self, SubvolumeInfo as S};
use radix_abi::errors::Kernel;

use crate::kernel::{SYS, io_error, slot_of};

/// The bits of `st_ino` that are the inode's own number on Radix: the
/// subvolume's number is above them, so that a file and its copy in a
/// snapshot differ in those alone.
pub const INODE_BITS: u64 = (1 << 40) - 1;

/// The inode's own number of a subvolume's top folder.
pub const TOP_INODE: u64 = 256;

/// The most bytes of a subvolume's name.
const NAME_MOST: usize = 255;

/// What Btrfs keeps of a subvolume. Times are nanoseconds since 1970, 0 for
/// never.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subvolume {
    /// Its ID: 5 for the top of the filesystem.
    pub id: u64,
    /// The ID of the subvolume that holds it; 0 for the top.
    pub parent: u64,
    /// The transaction that last wrote its tree.
    pub generation: u64,
    /// Whether nothing in it may change.
    pub read_only: bool,
    /// The transaction that last changed a file in it.
    pub changed_transaction: u64,
    /// The transaction that made it.
    pub made_transaction: u64,
    /// The transaction it was sent in, for one received.
    pub sent_transaction: u64,
    /// When it was made.
    pub made: u64,
    /// Its own UUID.
    pub uuid: [u8; 16],
    /// The UUID of the subvolume it is a snapshot of; zeros if none.
    pub parent_uuid: [u8; 16],
    /// The UUID of the one it was received as; zeros if none.
    pub received_uuid: [u8; 16],
    /// Its name in the folder that holds it; empty for the top.
    pub name: String,
}

/// Whether the folder `path` is the top of a Btrfs subvolume.
#[must_use]
pub fn is_top(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_dir() && m.ino() & INODE_BITS == TOP_INODE)
}

/// What Btrfs keeps of the subvolume that holds the open `file`; `None` if
/// it is on another filesystem.
///
/// # Errors
///
/// What the kernel fails with, as an errno.
pub fn holding(file: impl AsFd) -> io::Result<Option<Subvolume>> {
    let mut buffer = [0u8; S::SIZE + NAME_MOST];
    match directory::subvolume(&SYS, slot_of(&file), b".", &mut buffer) {
        Ok(()) => Ok(Some(decode(&buffer))),
        Err(status)
            if matches!(
                Kernel::from_status(status),
                Some(Kernel::NotSupported | Kernel::WrongKind | Kernel::NoSuchSyscall)
            ) =>
        {
            Ok(None)
        }
        Err(status) => Err(io_error(status)),
    }
}

/// The subvolume in `buffer`, as the kernel wrote it.
fn decode(buffer: &[u8; S::SIZE + NAME_MOST]) -> Subvolume {
    let word = |at: usize| u64::from_le_bytes(buffer[at..at + 8].try_into().unwrap_or([0; 8]));
    let uuid = |at: usize| buffer[at..at + 16].try_into().unwrap_or([0; 16]);
    let len = (word(S::OFFSET_NAME_LENGTH) as usize).min(NAME_MOST);
    Subvolume {
        id: word(S::OFFSET_ID),
        parent: word(S::OFFSET_PARENT),
        generation: word(S::OFFSET_GENERATION),
        read_only: word(S::OFFSET_FLAGS) & directory::SUBVOLUME_READ_ONLY != 0,
        changed_transaction: word(S::OFFSET_CHANGED_TRANSACTION),
        made_transaction: word(S::OFFSET_MADE_TRANSACTION),
        sent_transaction: word(S::OFFSET_SENT_TRANSACTION),
        made: word(S::OFFSET_MADE),
        uuid: uuid(S::OFFSET_UUID),
        parent_uuid: uuid(S::OFFSET_PARENT_UUID),
        received_uuid: uuid(S::OFFSET_RECEIVED_UUID),
        name: String::from_utf8_lossy(&buffer[S::SIZE..S::SIZE + len]).into_owned(),
    }
}
