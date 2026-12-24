// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cabinet files of Windows, by the `cab` crate. It finds a member by its
//! name and unpacks its folder from the start to reach it, and hands it out
//! while the archive is borrowed, so a member is held in memory, up to
//! [`HELD_MOST`].

use std::io::Read;
use std::panic::{self, AssertUnwindSafe};

use super::{Failed, HELD_MOST, Reader, Section, Thing};

/// A cabinet file.
pub struct Cabinet {
    cabinet: cab::Cabinet<Section>,
    /// Its members, as the table has them.
    things: Vec<Thing>,
    next: usize,
    held: Option<Vec<u8>>,
    read: usize,
}

impl Cabinet {
    pub fn open(source: Section) -> Result<Cabinet, Failed> {
        let cabinet = cab::Cabinet::new(source)?;
        let mut things = Vec::new();
        for folder in cabinet.folder_entries() {
            for file in folder.file_entries() {
                things.push(Thing {
                    path: file.name().replace('\\', "/").into_bytes(),
                    unicode: file.is_name_utf(),
                    size: Some(file.uncompressed_size().into()),
                    // The file says no place in the world for its clock.
                    changed: file.datetime().map(|time| time.assume_utc().unix_timestamp()),
                    runs: file.is_exec(),
                    ..Thing::default()
                });
            }
        }
        Ok(Cabinet { cabinet, things, next: 0, held: None, read: 0 })
    }

    fn unpack(&mut self, index: usize) -> Result<Vec<u8>, Failed> {
        let names = self.cabinet.folder_entries().flat_map(|folder| {
            folder.file_entries().map(|file| (file.name().to_owned(), file.uncompressed_size()))
        });
        let (name, size) = names.into_iter().nth(index).ok_or(Failed::Damaged)?;
        if u64::from(size) > HELD_MOST {
            return Err(Failed::TooLarge);
        }
        // The crate indexes past its blocks on some broken files, which is
        // damage like any other.
        let cabinet = &mut self.cabinet;
        let bytes = panic::catch_unwind(AssertUnwindSafe(|| {
            let mut bytes = Vec::new();
            cabinet.read_file(&name)?.read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        }));
        let bytes = bytes.map_err(|_| Failed::Damaged)??;
        if bytes.len() as u64 != u64::from(size) {
            return Err(Failed::Damaged);
        }
        Ok(bytes)
    }
}

impl Reader for Cabinet {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        (self.held, self.read) = (None, 0);
        let thing = self.things.get(self.next).cloned();
        self.next += usize::from(thing.is_some());
        Ok(thing)
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let Some(index) = self.next.checked_sub(1) else { return Ok(0) };
        if self.held.is_none() {
            self.held = Some(self.unpack(index)?);
        }
        let rest = self.held.as_deref().and_then(|held| held.get(self.read..)).unwrap_or_default();
        let count = rest.len().min(into.len());
        if let (Some(rest), Some(into)) = (rest.get(..count), into.get_mut(..count)) {
            into.copy_from_slice(rest);
        }
        self.read += count;
        Ok(count)
    }
}
