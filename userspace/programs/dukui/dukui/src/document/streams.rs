// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a large document is read from and written to in parts: the
//! standard library's [`Read`], [`Write`] and [`Seek`], which decoders and
//! encoders take.

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::sync::Arc;

use crate::file::read_at;

/// A document's file to read, from its start.
pub struct DocumentReader(Source);

enum Source {
    File(BufReader<Placed>),
    /// What a recording holds of a file.
    Memory(Cursor<Vec<u8>>),
}

/// An open file with a place of its own in it. A copy of a descriptor shares
/// the one the system keeps, and two tasks may read one file at a time.
struct Placed {
    file: Arc<File>,
    at: u64,
}

impl Read for Placed {
    fn read(&mut self, part: &mut [u8]) -> io::Result<usize> {
        let read = read_at(&self.file, part, self.at)?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for Placed {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.file.metadata()?.len().checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl DocumentReader {
    pub(super) fn new(file: impl Into<Arc<File>>) -> DocumentReader {
        DocumentReader(Source::File(BufReader::new(Placed { file: file.into(), at: 0 })))
    }

    pub(super) fn of_memory(bytes: Vec<u8>) -> DocumentReader {
        DocumentReader(Source::Memory(Cursor::new(bytes)))
    }

    /// How many bytes the file has.
    ///
    /// # Errors
    ///
    /// The system's.
    pub fn size(&self) -> io::Result<u64> {
        match &self.0 {
            Source::File(file) => Ok(file.get_ref().file.metadata()?.len()),
            Source::Memory(bytes) => Ok(bytes.get_ref().len() as u64),
        }
    }
}

impl fmt::Debug for DocumentReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentReader").finish_non_exhaustive()
    }
}

impl Read for DocumentReader {
    fn read(&mut self, part: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            Source::File(file) => file.read(part),
            Source::Memory(bytes) => bytes.read(part),
        }
    }

    fn read_to_end(&mut self, bytes: &mut Vec<u8>) -> io::Result<usize> {
        match &mut self.0 {
            Source::File(file) => file.read_to_end(bytes),
            Source::Memory(memory) => memory.read_to_end(bytes),
        }
    }
}

impl Seek for DocumentReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match &mut self.0 {
            Source::File(file) => file.seek(to),
            Source::Memory(bytes) => bytes.seek(to),
        }
    }
}

/// The new file of a document, which takes the old one's place once all of
/// it is written.
pub struct DocumentWriter<'a>(To<'a>);

enum To<'a> {
    File(BufWriter<&'a mut File>),
    /// For what is to be looked at before it is written.
    Memory(Cursor<Vec<u8>>),
}

impl<'a> DocumentWriter<'a> {
    pub(super) fn to(file: &'a mut File) -> DocumentWriter<'a> {
        DocumentWriter(To::File(BufWriter::new(file)))
    }

    pub(super) fn to_memory() -> DocumentWriter<'static> {
        DocumentWriter(To::Memory(Cursor::new(Vec::new())))
    }

    /// Hands the system what is still on its way to the file.
    pub(super) fn finish(mut self) -> io::Result<()> {
        self.flush()
    }

    /// What was written to memory.
    pub(super) fn into_bytes(self) -> Vec<u8> {
        match self.0 {
            To::File(_) => Vec::new(),
            To::Memory(bytes) => bytes.into_inner(),
        }
    }
}

impl fmt::Debug for DocumentWriter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentWriter").finish_non_exhaustive()
    }
}

impl Write for DocumentWriter<'_> {
    fn write(&mut self, part: &[u8]) -> io::Result<usize> {
        match &mut self.0 {
            To::File(file) => file.write(part),
            To::Memory(bytes) => bytes.write(part),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.0 {
            To::File(file) => file.flush(),
            To::Memory(bytes) => bytes.flush(),
        }
    }
}

impl Seek for DocumentWriter<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match &mut self.0 {
            To::File(file) => file.seek(to),
            To::Memory(bytes) => bytes.seek(to),
        }
    }
}
