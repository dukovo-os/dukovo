// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RAR files of versions 1.5 to 5, by `rar-reader`, which checks each
//! member's checksum. Locked ones are not unpacked: the crate has no
//! decryption. It writes a member out in one go, so it is held in memory,
//! up to [`HELD_MOST`].

use rar_reader::{Archive, EntryKind, Error, LimitKind, Limits, NameEncoding, Unsupported};

use super::{Failed, HELD_MOST, Reader, Section, Thing, WINDOW_MOST, What};

/// A RAR file.
pub struct Rar {
    archive: Archive<Section>,
    has_password: bool,
    next: usize,
    /// The member given last, once it was asked for, and how much of it was
    /// read.
    held: Option<Vec<u8>>,
    read: usize,
}

fn why(error: Error, has_password: bool) -> Failed {
    match error {
        Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders)
            if !has_password =>
        {
            Failed::Locked
        }
        Error::Unsupported(_) => Failed::Unknown,
        Error::Limit(LimitKind::Volumes) | Error::MissingVolume(_) | Error::NotFirstVolume => {
            Failed::Unknown
        }
        Error::Limit(_) => Failed::TooLarge,
        Error::Io(error) | Error::Output(error) => error.into(),
        _ => Failed::Damaged,
    }
}

impl Rar {
    pub fn open(source: Section, password: Option<&str>) -> Result<Rar, Failed> {
        let has_password = password.is_some();
        let mut limits = Limits::default();
        limits.max_memory = WINDOW_MOST;
        limits.max_entry_size = HELD_MOST;
        let archive =
            Archive::with_limits(source, limits).map_err(|error| why(error, has_password))?;
        Ok(Rar { archive, has_password, next: 0, held: None, read: 0 })
    }
}

impl Reader for Rar {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        (self.held, self.read) = (None, 0);
        let Some(entry) = self.archive.entries().get(self.next) else { return Ok(None) };
        self.next += 1;
        let what = match &entry.kind {
            EntryKind::File => What::File,
            EntryKind::Directory => What::Folder,
            EntryKind::Symlink { target, .. } => What::Link(target.clone()),
            EntryKind::Hardlink { target, .. } => What::Same(target.clone()),
            _ => What::Special,
        };
        // Unix's modes have their type in the high bits.
        let runs = what == What::File
            && entry.attributes & 0o170_000 == 0o100_000
            && entry.attributes & 0o111 != 0;
        let is_text = matches!(entry.name_encoding, NameEncoding::Utf8 | NameEncoding::Utf16);
        Ok(Some(Thing {
            path: entry.name.clone().into_bytes(),
            unicode: is_text,
            what,
            size: Some(entry.size),
            changed: entry.modified.map(|time| time.unix_seconds()),
            runs,
            locked: entry.encrypted,
        }))
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let Some(index) = self.next.checked_sub(1) else { return Ok(0) };
        if self.held.is_none() {
            let entry = self.archive.entries().get(index).ok_or(Failed::Damaged)?;
            let bytes = if entry.is_file() {
                let bytes = self.archive.extract_to_vec(index);
                bytes.map_err(|error| why(error, self.has_password))?
            } else {
                Vec::new()
            };
            self.held = Some(bytes);
        }
        let held = self.held.as_deref().unwrap_or_default();
        let rest = held.get(self.read..).unwrap_or_default();
        let count = rest.len().min(into.len());
        if let (Some(rest), Some(into)) = (rest.get(..count), into.get_mut(..count)) {
            into.copy_from_slice(rest);
        }
        self.read += count;
        Ok(count)
    }
}
