// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! 7Z files, by `sevenz-rust2`. Its table lists them without unpacking.
//! Members are packed together in blocks, each of which is unpacked once.

use std::io::{self, Read, Seek, SeekFrom};

use sevenz_rust2::{Archive, ArchiveEntry, Block, BlockDecoder, Error, Password};

use super::{Failed, PIECE, Reader, Section, Sink, Thing, WINDOW_MOST, What, give, target};

/// The bit of Windows' attributes that says a mode of Unix follows.
const UNIX: u32 = 0x8000;

/// The seconds between 1601, from which Windows counts, and 1970.
const BEFORE_1970: i64 = 11_644_473_600;

/// AES with a key from SHA-256, among the coders of a block.
const LOCK: [u8; 4] = [6, 0xf1, 7, 1];

/// The crate's limit for one dictionary, in KiB.
const LIMIT: usize = (WINDOW_MOST >> 10) as usize;

/// A 7Z file.
pub struct SevenZ {
    source: Section,
    archive: Archive,
    password: Option<Password>,
    next: usize,
}

// A section is read by its place, and the crate moves about in it.
impl Seek for Section {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let end = self.at.saturating_add(self.left);
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => end.checked_add_signed(by),
        };
        let at = at.ok_or(io::ErrorKind::InvalidInput)?;
        (self.at, self.left) = (at, end.saturating_sub(at));
        Ok(at)
    }
}

fn why(error: Error, has_password: bool) -> Failed {
    match error {
        Error::PasswordRequired => Failed::Locked,
        Error::MaybeBadPassword(_) if has_password => Failed::Garbled,
        Error::UnsupportedCompressionMethod(_)
        | Error::Unsupported(_)
        | Error::UnsupportedVersion { .. }
        | Error::ExternalUnsupported => Failed::Unknown,
        Error::MaxMemLimited { .. } | Error::EntryLimitExceeded { .. } => Failed::TooLarge,
        Error::Io(error, _) => error.into(),
        _ => Failed::Damaged,
    }
}

/// `entry`, which is in `block`. A link has no target yet: its bytes are.
fn thing(entry: &ArchiveEntry, block: Option<&Block>) -> Thing {
    let mode = (entry.has_windows_attributes && entry.windows_attributes & UNIX != 0)
        .then_some(entry.windows_attributes >> 16);
    let what = match mode.map(|mode| mode & 0o170_000) {
        _ if entry.is_directory => What::Folder,
        Some(0o120_000) => What::Link(Vec::new()),
        Some(0o100_000 | 0) | None => What::File,
        Some(_) => What::Special,
    };
    // Some programs for Windows write their own separators. On a Unix a
    // backslash is a letter like any other, and so it stays in a name that
    // has a Unix's mode or the other kind of separator.
    let path = if mode.is_none() && !entry.name.contains('/') {
        entry.name.replace('\\', "/")
    } else {
        entry.name.clone()
    };
    let changed = entry.has_last_modified_date.then(|| {
        let ticks = u64::from(entry.last_modified_date);
        i64::try_from(ticks / 10_000_000).unwrap_or(i64::MAX) - BEFORE_1970
    });
    Thing {
        path: path.into_bytes(),
        unicode: true,
        mode,
        what,
        size: Some(entry.size),
        changed,
        locked: block.is_some_and(|block| {
            block.coders.iter().any(|coder| coder.encoder_method_id() == LOCK)
        }),
    }
}

/// Gives a thing whose bytes are `from`.
fn give_one(
    sink: &mut dyn Sink,
    piece: &mut [u8],
    mut thing: Thing,
    from: &mut dyn Read,
    has_password: bool,
) -> Result<(), Failed> {
    let is_guessed = thing.locked && has_password;
    let why = |error: io::Error| match Failed::from(error) {
        Failed::Damaged if is_guessed => Failed::Garbled,
        why => why,
    };
    if let What::Link(to) = &mut thing.what {
        match target(from) {
            Ok(target) => *to = target,
            Err(error) => return give_none(sink, thing, why(error.into())),
        }
    }
    let is_file = thing.what == What::File;
    if sink.thing(thing)? && is_file {
        give(sink, piece, |into| from.read(into).map_err(why))?;
    }
    Ok(())
}

/// Gives a thing of which nothing comes out, and `why`.
fn give_none(sink: &mut dyn Sink, thing: Thing, why: Failed) -> Result<(), Failed> {
    let what = match thing.what {
        What::Folder | What::Special => thing.what,
        // Where a link leads is among what does not come out.
        _ => What::File,
    };
    let is_file = what == What::File;
    if sink.thing(Thing { what, ..thing })? && is_file {
        sink.end(Err(why))?;
    }
    Ok(())
}

impl SevenZ {
    pub fn open(mut source: Section, password: Option<&str>) -> Result<SevenZ, Failed> {
        let given = password.map(Password::from);
        let key = given.clone().unwrap_or_else(Password::empty);
        let archive = Archive::read_with_memory_limit(&mut source, &key, LIMIT)
            .map_err(|error| why(error, given.is_some()))?;
        Ok(SevenZ { source, archive, password: given, next: 0 })
    }

    /// The block that the member at `index` is in; none for a folder and
    /// an empty file.
    fn block(&self, index: usize) -> Option<usize> {
        self.archive.stream_map.file_block_index.get(index).copied().flatten()
    }
}

impl Reader for SevenZ {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        let Some(entry) = self.archive.files.get(self.next) else { return Ok(None) };
        let block = self.block(self.next).and_then(|block| self.archive.blocks.get(block));
        self.next += 1;
        Ok(Some(thing(entry, block)))
    }

    fn unpack(&mut self, sink: &mut dyn Sink) -> Result<(), Failed> {
        let mut piece = vec![0; PIECE];
        let has_password = self.password.is_some();
        for (index, entry) in self.archive.files.iter().enumerate() {
            if self.block(index).is_none() {
                give_one(sink, &mut piece, thing(entry, None), &mut io::empty(), has_password)?;
            }
        }
        let empty = Password::empty();
        let password = self.password.as_ref().unwrap_or(&empty);
        for (index, block) in self.archive.blocks.iter().enumerate() {
            let source = &mut self.source;
            let decoder = BlockDecoder::new_with_memory_limit(
                1,
                LIMIT,
                index,
                &self.archive,
                password,
                source,
            );
            // What ended it here, which the crate's errors have no place for.
            let mut ended = Ok(());
            let mut given = 0;
            let done = decoder.for_each_entries(&mut |entry, from| {
                let thing = thing(entry, Some(block));
                given += 1;
                ended = give_one(sink, &mut piece, thing, from, has_password);
                Ok(ended.is_ok())
            });
            ended?;
            // The members of a block are packed as one, so what comes after
            // a broken one is lost. The other blocks are not.
            let Err(error) = done else { continue };
            let why = why(error, has_password);
            let members = self.archive.files.iter().enumerate();
            for (_, entry) in members.filter(|(at, _)| self.block(*at) == Some(index)).skip(given) {
                give_none(sink, thing(entry, Some(block)), why)?;
            }
        }
        Ok(())
    }
}
