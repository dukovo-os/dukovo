// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who connected to a local socket, and who started it: the connecting
//! process and each of its parents, as the kernel noted them when the
//! connection was made (radix-file(2)'s `keep_lineage` and
//! `socket_lineage`, ADR 1097).
//!
//! A service that tells its clients apart asks for lineages on its
//! listener with [`keep`], and reads each connection's with [`of`]. The
//! kernel says what was so and judges nothing: a [`Process`]'s file says
//! something of it only as far as whoever started it is trusted, since a
//! process's maker may hold every right to it and may have it run any
//! file.

use std::ffi::OsString;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixListener;

use radix_abi::file::{self, LINEAGE_MAX, LineageEntry};
pub use radix_abi::process::LoginKind;

use crate::kernel::{SYS, io_error, slot_of};

/// A process that connected, then its parent, and so on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lineage {
    /// The processes, the one that connected first.
    pub processes: Vec<Process>,
    /// Whether there were more than the kernel keeps: the last is then no
    /// first ancestor.
    pub cut: bool,
}

/// One process of a [`Lineage`], as it was when the connection was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    /// Its number, which no other process has while the machine runs.
    pub number: u64,
    /// The user it acted for.
    pub user: u32,
    /// Its login session, 0 for none.
    pub login: u64,
    /// That session's kind, if it is one this program knows.
    pub login_kind: Option<LoginKind>,
    /// Its controlling terminal, by its file number (stat(2)'s st_ino),
    /// the same on both sides of the terminal.
    pub terminal: Option<u64>,
    /// Whether it was in that terminal's foreground.
    pub foreground: bool,
    /// The file whose code it ran: a script's interpreter. None for a
    /// process the kernel started, or that a restore made.
    pub file: Option<FileId>,
    /// How many programs it had run since it was made: 0 for a child that
    /// still ran its parent's, 1 for one that ran what its maker chose.
    pub programs: u32,
    /// The path that file was opened by, as whoever ran it named it: words
    /// to show, never to decide by.
    pub path: OsString,
    /// Whether the path's end was cut off.
    pub path_cut: bool,
}

/// Which file a program is: the numbers of its mount and of the file on
/// it, as stat(2) gives them. A file attached in a view keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId {
    /// The mount's (st_dev).
    pub mount: u64,
    /// The file's on it (st_ino).
    pub file: u64,
}

impl FileId {
    /// The file `metadata` is of.
    #[must_use]
    pub fn of(metadata: &std::fs::Metadata) -> FileId {
        FileId { mount: metadata.dev(), file: metadata.ino() }
    }
}

/// Has the kernel keep the lineage of each process that connects to
/// `listener` from now on, at the cost of this process: whoever asked last
/// pays for the lineages of the connections made after that. A service that
/// was handed its listener asks again before it accepts, so that its
/// clients are no cost of the one that made the socket.
///
/// # Errors
///
/// What the kernel refuses it with, as [`io_error`] gives it.
pub fn keep(listener: &UnixListener) -> io::Result<()> {
    file::keep_lineage(&SYS, slot_of(listener)).map_err(io_error)
}

/// The lineage of the process at the other end of `stream`, a connection
/// that a listener [`keep`] was called on accepted.
///
/// # Errors
///
/// `ErrorKind::InvalidInput` for a connection the kernel kept none for;
/// what else it refuses with, as [`io_error`] gives it.
pub fn of(stream: impl AsFd) -> io::Result<Lineage> {
    let mut buffer = [0u8; LineageEntry::SIZE * LINEAGE_MAX as usize];
    let read = file::socket_lineage(&SYS, slot_of(&stream), 0, &mut buffer).map_err(io_error)?;
    let written = (read.written as usize).min(LINEAGE_MAX as usize);
    let entries = buffer.as_chunks::<{ LineageEntry::SIZE }>().0;
    Ok(Lineage { processes: entries[..written].iter().map(process).collect(), cut: read.cut })
}

/// The process at the other end of `stream`, a connected local socket: the
/// one that connected, or that listened as this process did. Its number is
/// no other process's while the machine runs.
///
/// # Errors
///
/// `ErrorKind::InvalidInput` for what is no connected local socket.
pub fn peer(stream: impl AsFd) -> io::Result<u64> {
    let peer = file::socket_peer(&SYS, slot_of(&stream)).map_err(io_error)?;
    Ok(peer.process)
}

/// The process `entry` tells of, as the kernel wrote it.
fn process(entry: &[u8; LineageEntry::SIZE]) -> Process {
    let long = |at: usize| u64::from_le_bytes(std::array::from_fn(|n| entry[at + n]));
    let word = |at: usize| u32::from_le_bytes(std::array::from_fn(|n| entry[at + n]));
    let file =
        FileId { mount: long(LineageEntry::OFFSET_MOUNT), file: long(LineageEntry::OFFSET_FILE) };
    let terminal = long(LineageEntry::OFFSET_TERMINAL);
    let path = &entry[LineageEntry::OFFSET_PATH..];
    let len = usize::from(entry[LineageEntry::OFFSET_PATH_LEN]).min(path.len());
    Process {
        number: long(LineageEntry::OFFSET_PROCESS),
        user: word(LineageEntry::OFFSET_USER),
        login: long(LineageEntry::OFFSET_LOGIN),
        login_kind: LoginKind::from_raw(entry[LineageEntry::OFFSET_LOGIN_KIND]),
        terminal: (terminal != 0).then_some(terminal),
        foreground: entry[LineageEntry::OFFSET_FOREGROUND] != 0,
        file: (file != FileId { mount: 0, file: 0 }).then_some(file),
        programs: word(LineageEntry::OFFSET_PROGRAMS),
        path: OsString::from_vec(path[..len].to_vec()),
        path_cut: entry[LineageEntry::OFFSET_PATH_CUT] != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry with `fields` written at their offsets.
    fn entry(fields: &[(usize, &[u8])]) -> [u8; LineageEntry::SIZE] {
        let mut entry = [0; LineageEntry::SIZE];
        for (at, bytes) in fields {
            entry[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        entry
    }

    #[test]
    fn an_entry_is_read_field_by_field() {
        let read = process(&entry(&[
            (LineageEntry::OFFSET_PROCESS, &712u64.to_le_bytes()),
            (LineageEntry::OFFSET_LOGIN, &640u64.to_le_bytes()),
            (LineageEntry::OFFSET_TERMINAL, &90_001u64.to_le_bytes()),
            (LineageEntry::OFFSET_MOUNT, &2u64.to_le_bytes()),
            (LineageEntry::OFFSET_FILE, &(5u64 << 48 | 0x12c).to_le_bytes()),
            (LineageEntry::OFFSET_USER, &1000u32.to_le_bytes()),
            (LineageEntry::OFFSET_PROGRAMS, &1u32.to_le_bytes()),
            (LineageEntry::OFFSET_LOGIN_KIND, &[LoginKind::Screen.raw()]),
            (LineageEntry::OFFSET_FOREGROUND, &[1]),
            (LineageEntry::OFFSET_PATH_LEN, &[8]),
            (LineageEntry::OFFSET_PATH, b"/usr/bin/of the rest"),
        ]));
        assert_eq!(
            read,
            Process {
                number: 712,
                user: 1000,
                login: 640,
                login_kind: Some(LoginKind::Screen),
                terminal: Some(90_001),
                foreground: true,
                file: Some(FileId { mount: 2, file: 5 << 48 | 0x12c }),
                programs: 1,
                path: OsString::from("/usr/bin"),
                path_cut: false,
            }
        );
    }

    #[test]
    fn what_the_kernel_does_not_know_is_none() {
        let read = process(&entry(&[
            (LineageEntry::OFFSET_LOGIN_KIND, &[250]),
            (LineageEntry::OFFSET_PATH_LEN, &[255]),
            (LineageEntry::OFFSET_PATH_CUT, &[1]),
        ]));
        assert_eq!((read.login_kind, read.terminal, read.file), (None, None, None));
        // A length past the field's end reads no further than the field.
        assert_eq!(read.path.len(), LineageEntry::SIZE - LineageEntry::OFFSET_PATH);
        assert!(read.path_cut);
    }

    #[test]
    fn a_file_is_known_by_what_stat_says_of_it() {
        let me = std::env::current_exe().and_then(std::fs::metadata).expect("the test's file");
        assert_eq!(FileId::of(&me), FileId { mount: me.dev(), file: me.ino() });
    }
}
