// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RAR files of versions 1.5 to 5, by `rar-reader`, which checks each
//! member's checksum. Locked ones are not unpacked: the crate has no
//! decryption.

use std::io::{self, Write};

use rar_reader::{Archive, Entry, EntryKind, Error, LimitKind, Limits, NameEncoding, Unsupported};

use super::{Failed, Reader, Section, Sink, Thing, WINDOW_MOST, What};

/// A RAR file.
pub struct Rar {
    archive: Archive<Section>,
    has_password: bool,
    next: usize,
}

/// What an error means. The crate reads no locked file, so to who has the
/// password one is of an unknown kind.
fn why(error: Error, has_password: bool) -> Failed {
    match error {
        Error::Unsupported(Unsupported::EncryptedData | Unsupported::EncryptedHeaders)
            if !has_password =>
        {
            Failed::Locked
        }
        Error::Unsupported(_)
        | Error::Limit(LimitKind::Volumes)
        | Error::MissingVolume(_)
        | Error::NotFirstVolume => Failed::Unknown,
        Error::Limit(_) => Failed::TooLarge,
        Error::Io(error) | Error::Output(error) => error.into(),
        _ => Failed::Damaged,
    }
}

fn thing(entry: &Entry) -> Thing {
    let what = match &entry.kind {
        EntryKind::File => What::File,
        EntryKind::Directory => What::Folder,
        EntryKind::Symlink { target, .. } => What::Link(target.clone()),
        EntryKind::Hardlink { target, .. } => What::Same(target.clone()),
        EntryKind::FileCopy { target, .. } => What::Copy(target.clone()),
        _ => What::Special,
    };
    // The attributes are a mode where they have a mode's kind.
    let kind = match what {
        What::File => Some(0o100_000),
        What::Folder => Some(0o040_000),
        _ => None,
    };
    Thing {
        path: entry.name.clone().into_bytes(),
        unicode: matches!(entry.name_encoding, NameEncoding::Utf8 | NameEncoding::Utf16),
        mode: (Some(entry.attributes & 0o170_000) == kind).then_some(entry.attributes),
        what,
        size: Some(entry.size),
        changed: entry.modified.map(|time| time.unix_seconds()),
        locked: entry.encrypted,
    }
}

/// What the crate writes a member to, and what ended that.
struct Out<'a> {
    sink: &'a mut dyn Sink,
    ended: Result<(), Failed>,
}

impl Write for Out<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.ended = self.sink.bytes(bytes);
        self.ended?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Rar {
    pub fn open(source: Section, password: Option<&str>) -> Result<Rar, Failed> {
        let mut limits = Limits::default();
        limits.max_memory = WINDOW_MOST;
        // Who takes the bytes says when it is too much.
        limits.max_entry_size = u64::MAX;
        limits.max_total_size = u64::MAX;
        limits.max_ratio = u64::MAX;
        let has_password = password.is_some();
        let archive = Archive::with_limits(source, limits);
        let archive = archive.map_err(|error| why(error, has_password))?;
        Ok(Rar { archive, has_password, next: 0 })
    }
}

impl Reader for Rar {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        let next = self.archive.entries().get(self.next).map(thing);
        self.next += 1;
        Ok(next)
    }

    fn unpack(&mut self, sink: &mut dyn Sink) -> Result<(), Failed> {
        for index in 0..self.archive.entries().len() {
            let Some(thing) = self.archive.entries().get(index).map(thing) else { break };
            let is_file = thing.what == What::File;
            if !sink.thing(thing)? || !is_file {
                continue;
            }
            let mut out = Out { sink, ended: Ok(()) };
            let done = self.archive.extract(index, &mut out);
            out.ended?;
            sink.end(done.map(|_| ()).map_err(|error| why(error, self.has_password)))?;
        }
        Ok(())
    }
}
