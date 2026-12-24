// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! 7Z files, by `sevenz-rust2`. Its table lists them without unpacking.
//!
//! The crate hands out members to a closure, one block of them packed
//! together after the other, so a member is unpacked into memory: with it,
//! those after it in its block, as far as [`HELD_MOST`] goes, so that a
//! pass over the archive unpacks each block once where it is small.

use std::collections::HashMap;
use std::io::Read;

use sevenz_rust2::{Archive, BlockDecoder, Error, Password};

use super::{Failed, HELD_MOST, Reader, Section, Thing, WINDOW_MOST, What};

/// The bits of Windows' attributes that say a mode of Unix follows.
const UNIX: u32 = 0x8000;

/// The seconds between 1601, from which Windows counts, and 1970.
const BEFORE_1970: i64 = 11_644_473_600;

/// A 7Z file.
pub struct SevenZ {
    source: Section,
    archive: Archive,
    password: Password,
    has_password: bool,
    next: usize,
    /// Members unpacked and not yet read, by their index.
    held: HashMap<usize, Vec<u8>>,
    /// How much of the member given last was read.
    read: usize,
}

// A section is read by its place, and the crate moves about in it.
impl std::io::Seek for Section {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom;
        let end = self.at.saturating_add(self.left);
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => end.checked_add_signed(by),
        };
        let at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
        (self.at, self.left) = (at, end.saturating_sub(at));
        Ok(at)
    }
}

fn why(error: Error, has_password: bool) -> Failed {
    match error {
        Error::PasswordRequired => Failed::Locked,
        Error::MaybeBadPassword(_) if has_password => Failed::WrongPassword,
        Error::UnsupportedCompressionMethod(_) | Error::Unsupported(_) => Failed::Unknown,
        Error::UnsupportedVersion { .. } | Error::ExternalUnsupported => Failed::Unknown,
        Error::MaxMemLimited { .. } | Error::EntryLimitExceeded { .. } => Failed::TooLarge,
        Error::Io(error, _) => error.into(),
        _ => Failed::Damaged,
    }
}

impl SevenZ {
    pub fn open(mut source: Section, password: Option<&str>) -> Result<SevenZ, Failed> {
        let has_password = password.is_some();
        let password = password.map_or_else(Password::empty, Password::from);
        let limit = (WINDOW_MOST >> 10) as usize;
        let archive = Archive::read_with_memory_limit(&mut source, &password, limit)
            .map_err(|error| why(error, has_password))?;
        let held = HashMap::new();
        Ok(SevenZ { source, archive, password, has_password, next: 0, held, read: 0 })
    }

    /// Unpacks the member at `index`, and those after it in its block that
    /// there is room for.
    fn unpack(&mut self, index: usize) -> Result<(), Failed> {
        let blocks = &self.archive.stream_map.file_block_index;
        let Some(&Some(block)) = blocks.get(index) else {
            self.held.insert(index, Vec::new());
            return Ok(());
        };
        let first = blocks.iter().position(|&its| its == Some(block)).ok_or(Failed::Damaged)?;
        let size = self.archive.files.get(index).map_or(0, |file| file.size);
        if size > HELD_MOST {
            return Err(Failed::TooLarge);
        }
        let mut at = first;
        let mut room = HELD_MOST;
        let held = &mut self.held;
        held.clear();
        let limit = (WINDOW_MOST >> 10) as usize;
        let source = &mut self.source;
        let decoder = BlockDecoder::new_with_memory_limit(
            1,
            limit,
            block,
            &self.archive,
            &self.password,
            source,
        );
        let mut too_large = false;
        let done = decoder.for_each_entries(&mut |file, from| {
            let this = at;
            at += 1;
            if this < index {
                std::io::copy(from, &mut std::io::sink())?;
                return Ok(true);
            }
            if file.size > room {
                too_large = this == index;
                return Ok(false);
            }
            let mut bytes = Vec::new();
            from.take(room).read_to_end(&mut bytes)?;
            room = room.saturating_sub(bytes.len() as u64);
            held.insert(this, bytes);
            Ok(true)
        });
        let done = done.map_err(|error| why(error, self.has_password));
        if too_large {
            Err(Failed::TooLarge)
        } else if self.held.contains_key(&index) {
            // What broke after it is the next one's concern.
            Ok(())
        } else {
            done.and(Err(Failed::Damaged))
        }
    }
}

impl Reader for SevenZ {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        if let Some(last) = self.next.checked_sub(1) {
            self.held.remove(&last);
        }
        self.read = 0;
        let Some(file) = self.archive.files.get(self.next) else { return Ok(None) };
        let block = self.archive.stream_map.file_block_index.get(self.next).copied().flatten();
        self.next += 1;
        // A block's coder 06 F1 07 01 is AES with a key from SHA-256.
        let block = block.and_then(|block| self.archive.blocks.get(block));
        let locked = block.is_some_and(|block| {
            block.coders.iter().any(|coder| coder.encoder_method_id() == [6, 0xf1, 7, 1])
        });
        let mode = (file.has_windows_attributes && file.windows_attributes & UNIX != 0)
            .then_some(file.windows_attributes >> 16);
        let what = if file.is_directory {
            What::Folder
        } else {
            match mode.map(|mode| mode & 0o170_000) {
                Some(0o120_000) => What::Link(Vec::new()),
                Some(0o100_000 | 0) | None => What::File,
                Some(_) => What::Special,
            }
        };
        let changed = file.has_last_modified_date.then(|| {
            let ticks = u64::from(file.last_modified_date);
            i64::try_from(ticks / 10_000_000).unwrap_or(i64::MAX) - BEFORE_1970
        });
        Ok(Some(Thing {
            path: file.name.replace('\\', "/").into_bytes(),
            unicode: true,
            runs: what == What::File && mode.is_some_and(|mode| mode & 0o111 != 0),
            what,
            size: Some(file.size),
            changed,
            locked,
        }))
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let Some(index) = self.next.checked_sub(1) else { return Ok(0) };
        if !self.held.contains_key(&index) {
            self.unpack(index)?;
        }
        let rest = self.held.get(&index).and_then(|bytes| bytes.get(self.read..));
        let count = rest.unwrap_or_default().len().min(into.len());
        if let (Some(rest), Some(into)) = (rest.and_then(|r| r.get(..count)), into.get_mut(..count))
        {
            into.copy_from_slice(rest);
        }
        self.read += count;
        Ok(count)
    }
}
